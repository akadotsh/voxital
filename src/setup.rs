use crate::{audio, keyboard::Shortcut, push_to_talk::HoldKey};
use anyhow::{Context, Result, bail, ensure};
use clack_rs::{Clack, SelectOption, TerminalGuard};
use clap::ValueEnum;
#[cfg(target_os = "macos")]
use std::process::{Child, Command, Stdio};
use std::{
    env, fs,
    io::{self, IsTerminal, Write},
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Sound {
    #[default]
    Classic,
    Soft,
    Silent,
}

impl Sound {
    #[cfg(target_os = "macos")]
    fn cue(self, started: bool) -> Option<&'static str> {
        match (self, started) {
            (Self::Classic, _) => Some("Bottle"),
            (Self::Soft, true) => Some("Purr"),
            (Self::Soft, false) => Some("Frog"),
            (Self::Silent, _) => None,
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn tone(self, started: bool) -> Option<(f32, f32, u64)> {
        match (self, started) {
            (Self::Classic, true) => Some((660.0, 880.0, 90)),
            (Self::Classic, false) => Some((660.0, 520.0, 90)),
            (Self::Soft, true) => Some((440.0, 480.0, 80)),
            (Self::Soft, false) => Some((380.0, 320.0, 80)),
            (Self::Silent, _) => None,
        }
    }

    pub fn play(self, started: bool) {
        #[cfg(target_os = "macos")]
        if let Some(cue) = self.cue(started) {
            crate::play_cue(cue);
        }
        #[cfg(not(target_os = "macos"))]
        if let Some((start_hz, end_hz, ms)) = self.tone(started) {
            crate::audio::play_tone(start_hz, end_hz, ms);
        }
    }

    #[cfg(target_os = "macos")]
    fn preview(self) -> Option<Child> {
        let cue = self.cue(true)?;
        Command::new("/usr/bin/afplay")
            .arg(format!("/System/Library/Sounds/{cue}.aiff"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
    }

    #[cfg(not(target_os = "macos"))]
    fn preview(self) {
        if let Some((start_hz, end_hz, ms)) = self.tone(true) {
            std::thread::spawn(move || {
                crate::audio::play_tone(start_hz, end_hz, ms);
            });
        }
    }
}

#[derive(Default)]
pub struct Settings {
    pub mic: Option<usize>,
    pub hold: Option<HoldKey>,
    pub start: Option<Shortcut>,
    pub stop: Option<Shortcut>,
    pub sound: Sound,
}

fn config_path() -> Option<PathBuf> {
    let directory = env::var_os("XDG_CONFIG_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            #[cfg(target_os = "windows")]
            if let Some(appdata) = env::var_os("APPDATA").filter(|path| !path.is_empty()) {
                return Some(PathBuf::from(appdata));
            }
            env::home_dir().map(|home| home.join(".config"))
        })?;
    Some(directory.join("voxital").join("settings"))
}

impl Settings {
    fn parse(text: &str) -> Result<Self> {
        let mut settings = Self::default();
        for line in text.lines() {
            let (key, value) = line
                .split_once('=')
                .context("Expected a setting in key=value form")?;
            match key {
                "mic" => {
                    let mic = value.parse()?;
                    ensure!(mic > 0, "Microphone numbers start at 1");
                    settings.mic = Some(mic);
                }
                "hold" => settings.hold = Some(choice_value(value)?),
                "start" => settings.start = Some(value.parse()?),
                "stop" => settings.stop = Some(value.parse()?),
                "sound" => settings.sound = choice_value(value)?,
                _ => bail!("Unknown setting {key:?}"),
            }
        }
        Ok(settings)
    }

    fn write(&self, out: &mut impl Write) -> Result<()> {
        if let Some(mic) = self.mic {
            writeln!(out, "mic={mic}")?;
        }
        if let Some(hold) = self.hold {
            writeln!(out, "hold={}", choice_name(&hold))?;
        }
        if let Some(start) = &self.start {
            writeln!(out, "start={start}")?;
        }
        if let Some(stop) = &self.stop {
            writeln!(out, "stop={stop}")?;
        }
        writeln!(out, "sound={}", choice_name(&self.sound))?;
        Ok(())
    }

    pub fn load() -> Result<Option<Self>> {
        let Some(path) = config_path() else {
            return Ok(None);
        };
        match fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).map(Some).with_context(|| {
                format!(
                    "Cannot read settings in {}. Run `voxital setup` to replace them.",
                    path.display()
                )
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("Cannot open {}", path.display())),
        }
    }

    fn save(&self) -> Result<PathBuf> {
        let path = config_path().context("Cannot find a config directory. Set XDG_CONFIG_HOME.")?;
        let directory = path
            .parent()
            .context("Cannot determine settings directory")?;
        fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        self.write(&mut file)?;
        file.persist(&path)
            .with_context(|| format!("Cannot save {}", path.display()))?;
        Ok(path)
    }
}

pub fn interactive() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

pub fn run() -> Result<Option<Settings>> {
    ensure!(interactive(), "Setup requires an interactive terminal");
    let mut microphones =
        vec![SelectOption::new("System default").with_hint("Follow system input device")];
    microphones.extend(audio::mic_names()?.into_iter().map(SelectOption::new));

    let mut ui = Clack::new(io::stderr().lock());
    let guard = TerminalGuard::enter(ui.writer_mut())?;
    let settings = ask(&mut ui, &microphones)?;
    let download = if settings.is_some() && !crate::models::installed()? {
        let choices = [
            SelectOption::new("Download now").with_hint("488 MB, cached locally"),
            SelectOption::new("Skip").with_hint("Run `voxital pull whisper-small` later"),
        ];
        match ui.select("Download Whisper Small?", &choices)? {
            Some(index) => index == 0,
            None => {
                drop(guard);
                ui.outro_cancel("Setup cancelled.")?;
                return Ok(None);
            }
        }
    } else {
        false
    };
    drop(guard);
    if let Some(settings) = &settings {
        let saved = settings.save()?;
        ui.outro(&format!("Saved to \x1b[2m{}\x1b[0m", saved.display()))?;
    } else {
        ui.outro_cancel("Setup cancelled.")?;
    }
    if download {
        crate::models::pull(crate::models::NAME)?;
    }
    Ok(settings)
}

fn ask(ui: &mut Clack<impl Write>, microphones: &[SelectOption]) -> Result<Option<Settings>> {
    ui.intro("Voxital setup")?;
    let ptt_supported = cfg!(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows"
    ));
    let modes: Vec<SelectOption> = if ptt_supported {
        vec![
            SelectOption::new("Push-to-talk")
                .with_hint("Hold a key to record, release to transcribe"),
            SelectOption::new("Manual recording")
                .with_hint("Start and stop with terminal shortcuts"),
        ]
    } else {
        vec![
            SelectOption::new("Manual recording")
                .with_hint("Start and stop with terminal shortcuts"),
        ]
    };
    let Some(mode) = ui.select("Recording mode", &modes)? else {
        return Ok(None);
    };
    let mut settings = Settings::default();
    let is_push_to_talk = ptt_supported && mode == 0;
    if is_push_to_talk {
        let keys = HoldKey::value_variants();
        let options: Vec<SelectOption> = keys
            .iter()
            .map(|key| {
                let hint = match key {
                    HoldKey::RightControl if !cfg!(target_os = "macos") => {
                        Some("Recommended default")
                    }
                    HoldKey::LeftShift if cfg!(target_os = "macos") => {
                        Some("Recommended for most terminals")
                    }
                    HoldKey::OptionSpace => Some("Global chord"),
                    _ => None,
                };
                SelectOption::new(key.display_label()).with_optional_hint(hint)
            })
            .collect();
        let Some(index) = ui.select("Hold key", &options)? else {
            return Ok(None);
        };
        settings.hold = Some(keys[index]);
    } else {
        let start_modes = [
            SelectOption::new("Immediately").with_hint("Begin recording right away"),
            SelectOption::new("With a shortcut").with_hint("Wait for a key press before recording"),
        ];
        let Some(start_mode) = ui.select("Start recording", &start_modes)? else {
            return Ok(None);
        };
        if start_mode == 1 {
            let Some(start) = shortcut(ui, "Press your start shortcut", None)? else {
                return Ok(None);
            };
            settings.start = Some(start);
        }
        let Some(stop) = shortcut(
            ui,
            "Press your stop shortcut (Enter is the default)",
            settings.start.as_ref(),
        )?
        else {
            return Ok(None);
        };
        settings.stop = Some(stop);
    }
    let Some(mic) = ui.select("Microphone", microphones)? else {
        return Ok(None);
    };
    settings.mic = (mic > 0).then_some(mic);

    let sounds = Sound::value_variants();
    let options: Vec<SelectOption> = sounds
        .iter()
        .map(|sound| {
            let hint = if cfg!(target_os = "macos") {
                match sound {
                    Sound::Classic => Some("Bottle sound on start & stop"),
                    Sound::Soft => Some("Purr on start, Frog on stop"),
                    Sound::Silent => Some("No sound cues"),
                }
            } else {
                match sound {
                    Sound::Classic => Some("Chime on start & stop"),
                    Sound::Soft => Some("Gentle tone on start & stop"),
                    Sound::Silent => Some("No sound cues"),
                }
            };
            SelectOption::new(choice_name(sound)).with_optional_hint(hint)
        })
        .collect();
    #[cfg(target_os = "macos")]
    let selected = {
        let mut active_preview: Option<Child> = None;
        let selected = ui.select_with_hook("Recording sounds", &options, |idx| {
            if let Some(mut child) = active_preview.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            active_preview = sounds[idx].preview();
        })?;
        if let Some(mut child) = active_preview.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        selected
    };
    #[cfg(not(target_os = "macos"))]
    let selected = ui.select_with_hook("Recording sounds", &options, |idx| {
        sounds[idx].preview();
    })?;
    let Some(index) = selected else {
        return Ok(None);
    };
    settings.sound = sounds[index];
    Ok(Some(settings))
}

fn shortcut(
    ui: &mut Clack<impl Write>,
    label: &str,
    reserved: Option<&Shortcut>,
) -> Result<Option<Shortcut>> {
    Ok(ui.key_capture(
        label,
        "Use a different letter, digit, Space, Enter, or Ctrl+letter.",
        |key| Shortcut::from_event(key).filter(|choice| Some(choice) != reserved),
        |choice| choice.to_string(),
    )?)
}

fn choice_name<T: ValueEnum>(value: &T) -> String {
    value
        .to_possible_value()
        .expect("selectable value")
        .get_name()
        .to_owned()
}

fn choice_value<T: ValueEnum>(value: &str) -> Result<T> {
    T::from_str(value, true).map_err(anyhow::Error::msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_reject_invalid_keys() {
        let text = "mic=2\nhold=right-option\nstart=Ctrl+r\nstop=Enter\nsound=silent\n";
        let settings = Settings::parse(text).unwrap();
        assert_eq!(settings.sound, Sound::Silent);
        let mut written = Vec::new();
        settings.write(&mut written).unwrap();
        assert_eq!(written, text.as_bytes());
        assert!(Settings::parse("start=ctrl+c").is_err());
        assert!(Settings::parse("mic=0").is_err());
    }
}
