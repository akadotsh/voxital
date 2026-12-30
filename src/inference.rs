use anyhow::{Context, Result};
use std::path::Path;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub struct Transcriber {
    context: WhisperContext,
}

impl Transcriber {
    pub fn load(model: &Path) -> Result<Self> {
        whisper_rs::install_logging_hooks();
        let context = WhisperContext::new_with_params(model, WhisperContextParameters::default())
            .context(
            "Cannot load Whisper model. Check the cache with `voxital pull whisper-small`.",
        )?;
        Ok(Self { context })
    }

    pub fn transcribe(&self, samples: &[f32]) -> Result<String> {
        let mut state = self
            .context
            .create_state()
            .context("Cannot create Whisper state")?;

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(None);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_print_special(false);
        state
            .full(params, samples)
            .context("Whisper inference failed")?;

        let mut transcript = String::new();
        for segment in state.as_iter() {
            let text = segment
                .to_str_lossy()
                .context("Cannot read Whisper segment")?;
            if !blank_segment(&text) {
                transcript.push_str(&text);
            }
        }
        Ok(transcript.trim().to_owned())
    }
}

pub fn transcribe(model: &Path, samples: &[f32]) -> Result<String> {
    Transcriber::load(model)?.transcribe(samples)
}

fn blank_segment(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case("[BLANK_AUDIO]")
}

#[test]
fn suppresses_only_standalone_blank_markers() {
    assert!(blank_segment(" [BLANK_AUDIO] "));
    assert!(!blank_segment("The marker is [BLANK_AUDIO]."));
}
