use anyhow::{Context, Result, bail, ensure};
use cpal::{
    Device, FromSample, SampleFormat, SizedSample, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use crossterm::terminal::{Clear, ClearType};
use std::{
    io::{IsTerminal, Write},
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

const RATE: u32 = 16_000;
const MAX_RECORD_SECONDS: usize = 300;

pub fn list_mics() -> Result<()> {
    for (index, name) in mic_names()?.into_iter().enumerate() {
        println!("{}\t{name}", index + 1);
    }
    Ok(())
}

pub fn mic_names() -> Result<Vec<String>> {
    Ok(cpal::default_host()
        .input_devices()
        .context("Cannot enumerate microphones")?
        .map(|device| device.name().unwrap_or_else(|_| "Unnamed input".into()))
        .collect())
}

pub fn record(
    index: Option<usize>,
    before_capture: impl FnOnce(),
    wait_for_stop: impl FnOnce(&mpsc::Receiver<cpal::StreamError>, &mut dyn FnMut()) -> Result<()>,
) -> Result<Vec<f32>> {
    let host = cpal::default_host();
    let device = match index {
        Some(index) => host
            .input_devices()
            .context("Cannot enumerate microphones")?
            .nth(
                index
                    .checked_sub(1)
                    .context("Microphone numbers start at 1")?,
            )
            .with_context(|| {
                format!("Microphone {index} unavailable. Run `voxital listen --list-mics`.")
            })?,
        None => host
            .default_input_device()
            .context("No default microphone is available")?,
    };
    let supported = device
        .default_input_config()
        .context("Cannot configure microphone")?;
    let config = supported.config();
    let samples = Arc::new(Mutex::new(Vec::new()));
    let (send_error, receive_error) = mpsc::channel();
    let stream = match supported.sample_format() {
        SampleFormat::I8 => input::<i8>(&device, &config, &samples, send_error),
        SampleFormat::I16 => input::<i16>(&device, &config, &samples, send_error),
        SampleFormat::I32 => input::<i32>(&device, &config, &samples, send_error),
        SampleFormat::I64 => input::<i64>(&device, &config, &samples, send_error),
        SampleFormat::U8 => input::<u8>(&device, &config, &samples, send_error),
        SampleFormat::U16 => input::<u16>(&device, &config, &samples, send_error),
        SampleFormat::U32 => input::<u32>(&device, &config, &samples, send_error),
        SampleFormat::U64 => input::<u64>(&device, &config, &samples, send_error),
        SampleFormat::F32 => input::<f32>(&device, &config, &samples, send_error),
        SampleFormat::F64 => input::<f64>(&device, &config, &samples, send_error),
        format => bail!("Unsupported microphone sample format {format:?}"),
    }
    .context("Cannot open microphone")?;
    before_capture();
    stream.play().context("Cannot start microphone")?;
    let visible = std::io::stderr().is_terminal();
    let started = Instant::now();
    let mut last_update = None;
    let mut smoothed = 0.0_f32;
    let result = wait_for_stop(&receive_error, &mut || {
        if !visible
            || last_update.is_some_and(|last: Instant| last.elapsed() < Duration::from_millis(60))
        {
            return;
        }
        let peak = {
            let data = samples.lock().unwrap_or_else(|e| e.into_inner());
            let start = data
                .len()
                .saturating_sub((config.sample_rate.0 / 15) as usize);
            data[start..]
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
        };
        smoothed = (smoothed * 0.45).max(peak);
        let level = ((smoothed.max(0.001).log10() + 3.0) / 3.0).clamp(0.0, 1.0);
        let width = 16_usize;
        let filled = (level * width as f32).round() as usize;
        let mut bar = String::with_capacity(width * 12);
        for i in 0..width {
            if i < filled {
                let color = if i >= 13 {
                    "\x1b[31m"
                } else if i >= 9 {
                    "\x1b[33m"
                } else {
                    "\x1b[32m"
                };
                bar.push_str(color);
                bar.push('█');
            } else {
                bar.push_str("\x1b[90m░");
            }
        }
        bar.push_str("\x1b[0m");
        let elapsed = started.elapsed().as_secs();
        let mins = elapsed / 60;
        let secs = elapsed % 60;
        let dot = if (started.elapsed().as_millis() / 500).is_multiple_of(2) {
            "\x1b[91m●\x1b[0m"
        } else {
            "\x1b[31m●\x1b[0m"
        };
        let mut err = std::io::stderr().lock();
        let _ = write!(
            err,
            "\r{}{dot} \x1b[1mRecording\x1b[0m  \x1b[2m{mins}:{secs:02}\x1b[0m  {bar}",
            Clear(ClearType::CurrentLine)
        );
        let _ = err.flush();
        last_update = Some(Instant::now());
    });
    if last_update.is_some() {
        let mut err = std::io::stderr().lock();
        let _ = write!(err, "\r{}", Clear(ClearType::CurrentLine));
        let _ = err.flush();
    }
    result?;
    drop(stream);
    if let Ok(error) = receive_error.try_recv() {
        return Err(error).context("Microphone stream failed");
    }
    let samples = std::mem::take(&mut *samples.lock().unwrap_or_else(|e| e.into_inner()));
    ensure!(
        samples
            .iter()
            .any(|&sample| sample.is_finite() && sample != 0.0),
        "Microphone captured no signal. Check input mute and microphone permissions."
    );
    prepare(samples, config.sample_rate.0)
}

fn input<T: SizedSample>(
    device: &Device,
    config: &StreamConfig,
    samples: &Arc<Mutex<Vec<f32>>>,
    send_error: mpsc::Sender<cpal::StreamError>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    f32: FromSample<T>,
{
    let samples = Arc::clone(samples);
    let channels = usize::from(config.channels);
    let max_samples = config.sample_rate.0 as usize * MAX_RECORD_SECONDS;
    device.build_input_stream(
        config,
        move |data: &[T], _| {
            let mut samples = samples.lock().unwrap_or_else(|e| e.into_inner());
            let remaining = max_samples.saturating_sub(samples.len());
            if remaining == 0 {
                return;
            }
            samples.extend(data.chunks_exact(channels).take(remaining).map(|frame| {
                frame
                    .iter()
                    .map(|&sample| sample.to_sample::<f32>())
                    .sum::<f32>()
                    / channels as f32
            }));
        },
        move |error| {
            let _ = send_error.send(error);
        },
        Some(Duration::from_secs(2)),
    )
}

pub fn wav(path: &Path) -> Result<Vec<f32>> {
    let mut wav = hound::WavReader::open(path)
        .with_context(|| format!("Cannot open WAV {}", path.display()))?;
    let spec = wav.spec();
    let channels = usize::from(spec.channels);
    ensure!(channels > 0, "WAV has no channels");
    let scale = 2.0_f32.powi(i32::from(spec.bits_per_sample) - 1);
    let samples = match spec.sample_format {
        hound::SampleFormat::Float => wav.samples::<f32>().collect::<Result<Vec<_>, _>>(),
        hound::SampleFormat::Int => wav
            .samples::<i32>()
            .map(|sample| sample.map(|sample| sample as f32 / scale))
            .collect(),
    }
    .context("Cannot decode WAV samples")?;
    ensure!(
        samples.len() % channels == 0,
        "WAV contains an incomplete audio frame"
    );
    let mono = samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();
    prepare(mono, spec.sample_rate)
}

fn prepare(samples: Vec<f32>, rate: u32) -> Result<Vec<f32>> {
    ensure!(
        rate > 0 && !samples.is_empty(),
        "Audio contains no usable samples"
    );
    ensure!(
        samples.iter().all(|sample| sample.is_finite()),
        "Audio contains non-finite samples"
    );
    if rate == RATE {
        return Ok(samples);
    }
    let step = f64::from(rate) / f64::from(RATE);
    let length = (samples.len() as f64 / step).ceil() as usize;
    // shortcut: box averaging when downsampling, upgrade to a band-limited resampler for higher fidelity.
    Ok((0..length)
        .map(|index| {
            let start = (index as f64 * step).min((samples.len() - 1) as f64);
            let left = start as usize;
            if rate > RATE {
                let end = ((index + 1) as f64 * step).min(samples.len() as f64);
                let sum = (left..end.ceil() as usize)
                    .map(|i| {
                        let weight = end.min((i + 1) as f64) - start.max(i as f64);
                        f64::from(samples[i]) * weight
                    })
                    .sum::<f64>();
                (sum / (end - start)) as f32
            } else {
                let fraction = start.fract() as f32;
                samples[left] * (1.0 - fraction)
                    + samples[(left + 1).min(samples.len() - 1)] * fraction
            }
        })
        .collect())
}

#[cfg(not(target_os = "macos"))]
pub fn play_tone(freq_hz: f32, end_freq_hz: f32, duration_ms: u64) {
    let Some(device) = cpal::default_host().default_output_device() else {
        return;
    };
    let Ok(supported) = device.default_output_config() else {
        return;
    };
    let config = supported.config();
    let sample_rate = config.sample_rate.0 as f32;
    let channels = usize::from(config.channels);
    let total_frames = ((sample_rate * duration_ms as f32) / 1000.0) as usize;
    if total_frames == 0 || channels == 0 {
        return;
    }

    let mut phase = 0.0_f32;
    let mut samples = Vec::with_capacity(total_frames);
    for frame in 0..total_frames {
        let t = frame as f32 / total_frames as f32;
        let freq = freq_hz + (end_freq_hz - freq_hz) * t;
        phase += std::f32::consts::TAU * freq / sample_rate;
        let attack = (t / 0.08).min(1.0);
        let decay = (1.0 - t).powf(1.8);
        samples.push(phase.sin() * 0.22 * attack * decay);
    }

    let cursor = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stream = match supported.sample_format() {
        SampleFormat::F32 => output::<f32>(&device, &config, samples, channels, &cursor),
        SampleFormat::I16 => output::<i16>(&device, &config, samples, channels, &cursor),
        SampleFormat::U16 => output::<u16>(&device, &config, samples, channels, &cursor),
        SampleFormat::I32 => output::<i32>(&device, &config, samples, channels, &cursor),
        _ => return,
    };
    if let Ok(stream) = stream
        && stream.play().is_ok()
    {
        std::thread::sleep(Duration::from_millis(duration_ms + 30));
    }
}

#[cfg(not(target_os = "macos"))]
fn output<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: &StreamConfig,
    samples: Vec<f32>,
    channels: usize,
    cursor: &Arc<std::sync::atomic::AtomicUsize>,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    use std::sync::atomic::Ordering;

    let cursor = Arc::clone(cursor);
    device.build_output_stream(
        config,
        move |data: &mut [T], _| {
            for frame in data.chunks_mut(channels) {
                let idx = cursor.fetch_add(1, Ordering::Relaxed);
                let sample = samples.get(idx).copied().unwrap_or(0.0);
                let converted = T::from_sample(sample);
                for slot in frame {
                    *slot = converted;
                }
            }
        },
        |_| {},
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsamples_to_whisper_rate() {
        assert_eq!(
            prepare(vec![0.0, 0.0, 0.75, 0.5], 48_000).unwrap(),
            [0.25, 0.5]
        );
        assert_eq!(
            prepare(vec![0.0, 1.0], 8_000).unwrap(),
            [0.0, 0.5, 1.0, 1.0]
        );
        assert!(prepare(vec![], 16_000).is_err());
    }

    #[test]
    fn decodes_and_downmixes_stereo_pcm() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut writer = hound::WavWriter::create(
            file.path(),
            hound::WavSpec {
                channels: 2,
                sample_rate: RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        writer.write_sample(16_384_i16).unwrap();
        writer.write_sample(0_i16).unwrap();
        writer.finalize().unwrap();
        assert_eq!(wav(file.path()).unwrap(), [0.25]);
    }
}
