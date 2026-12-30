use crate::{
    audio,
    keyboard::{RawMode, Shortcut},
    push_to_talk::HoldKey,
};
use anyhow::{Context, Result, bail, ensure};
use clap::ValueEnum;
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    terminal::{Clear, ClearType},
};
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
    pub fn play(self, started: bool) {
        let cue = match (self, started) {
            (Self::Classic, _) => "Bottle",
            (Self::Soft, true) => "Purr",
            (Self::Soft, false) => "Frog",
            (Self::Silent, _) => return,
        };
        crate::play_cue(cue);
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
        .or_else(|| env::home_dir().map(|home| home.join(".config")))?;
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
    let mut microphones = vec!["System default".to_owned()];
    microphones.extend(audio::mic_names()?);

    let raw = RawMode::enable()?;
    let mut out = io::stderr().lock();
    let settings = ask(&mut out, &microphones)?;
    let download = if settings.is_some() && !crate::models::installed()? {
        match select(
            &mut out,
            "Download Whisper Small (488 MB)?",
            &["Download now", "Skip"],
        )? {
            Some(index) => index == 0,
            None => {
                drop(raw);
                writeln!(out, "Setup cancelled.")?;
                return Ok(None);
            }
        }
    } else {
        false
    };
    drop(raw);
    if let Some(settings) = &settings {
        writeln!(out, "Saved to {}", settings.save()?.display())?;
    } else {
        writeln!(out, "Setup cancelled.")?;
    }
    if download {
        crate::models::pull(crate::models::NAME)?;
    }
    Ok(settings)
}

fn ask(out: &mut impl Write, microphones: &[String]) -> Result<Option<Settings>> {
    write!(out, "Voxital setup\r\nUse ↑/↓ and Enter. Esc cancels.\r\n")?;
    let modes: &[_] = if cfg!(target_os = "macos") {
        &["Manual recording", "Push-to-talk"]
    } else {
        &["Manual recording"]
    };
    let Some(mode) = select(out, "Recording mode", modes)? else {
        return Ok(None);
    };
    let mut settings = Settings::default();
    if mode == 1 {
        let keys = HoldKey::value_variants();
        let labels: Vec<_> = keys.iter().map(choice_name).collect();
        let Some(index) = select(out, "Hold key", &labels)? else {
            return Ok(None);
        };
        settings.hold = Some(keys[index]);
    } else {
        let Some(mode) = select(out, "Start recording", &["Immediately", "With a shortcut"])?
        else {
            return Ok(None);
        };
        if mode == 1 {
            let Some(start) = shortcut(out, "Press your start shortcut", None)? else {
                return Ok(None);
            };
            settings.start = Some(start);
        }
        let Some(stop) = shortcut(
            out,
            "Press your stop shortcut (Enter is the default)",
            settings.start.as_ref(),
        )?
        else {
            return Ok(None);
        };
        settings.stop = Some(stop);
    }
    let Some(mic) = select(out, "Microphone", microphones)? else {
        return Ok(None);
    };
    settings.mic = (mic > 0).then_some(mic);

    if cfg!(target_os = "macos") {
        let sounds = Sound::value_variants();
        let labels: Vec<_> = sounds.iter().map(choice_name).collect();
        let Some(index) = select(out, "Recording sounds", &labels)? else {
            return Ok(None);
        };
        settings.sound = sounds[index];
    }
    Ok(Some(settings))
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

fn select(out: &mut impl Write, label: &str, options: &[impl AsRef<str>]) -> Result<Option<usize>> {
    write!(out, "╭ {label}\r\n")?;
    let mut index = 0;
    loop {
        write!(out, "\r{}", Clear(ClearType::CurrentLine))?;
        let width = crossterm::terminal::size()
            .ok()
            .map(|(width, _)| usize::from(width))
            .filter(|&width| width > 0)
            .unwrap_or(80);
        let value: String = options[index]
            .as_ref()
            .chars()
            .filter(|ch| !ch.is_control())
            .take(width.saturating_sub(20) / 2)
            .collect();
        write!(out, "╰ › {value} ({}/{})", index + 1, options.len())?;
        out.flush()?;
        match read_key()? {
            Some(KeyEvent {
                code: KeyCode::Up, ..
            }) => index = (index + options.len() - 1) % options.len(),
            Some(KeyEvent {
                code: KeyCode::Down,
                ..
            }) => index = (index + 1) % options.len(),
            Some(KeyEvent {
                code: KeyCode::Enter,
                ..
            }) => {
                write!(out, "\r\n")?;
                return Ok(Some(index));
            }
            None => {
                write!(out, "\r\n")?;
                return Ok(None);
            }
            _ => {}
        }
    }
}

fn shortcut(
    out: &mut impl Write,
    label: &str,
    reserved: Option<&Shortcut>,
) -> Result<Option<Shortcut>> {
    write!(out, "╭ {label}\r\n")?;
    while let Some(key) = read_key()? {
        if let Some(choice) = Shortcut::from_event(key)
            && Some(&choice) != reserved
        {
            write!(out, "╰ › {choice}\r\n")?;
            return Ok(Some(choice));
        }
        write!(
            out,
            "\r{}Use a different letter, digit, Space, Enter, or Ctrl+letter.",
            Clear(ClearType::CurrentLine)
        )?;
        out.flush()?;
    }
    write!(out, "\r\n")?;
    Ok(None)
}

fn read_key() -> Result<Option<KeyEvent>> {
    loop {
        if let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            if key.code == KeyCode::Esc
                || (key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL)
            {
                return Ok(None);
            }
            return Ok(Some(key));
        }
    }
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
