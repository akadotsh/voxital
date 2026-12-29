use anyhow::{Context, Result, bail};
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    terminal,
};
use std::{fmt, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut(KeyCode, KeyModifiers);

impl Shortcut {
    pub fn from_event(key: KeyEvent) -> Option<Self> {
        match (key.code, key.modifiers) {
            (KeyCode::Enter, KeyModifiers::NONE) => "Enter".parse().ok(),
            (KeyCode::Char(' '), KeyModifiers::NONE) => "Space".parse().ok(),
            (KeyCode::Char(letter), KeyModifiers::NONE) if letter.is_ascii_alphanumeric() => {
                letter.to_string().parse().ok()
            }
            (KeyCode::Char(letter), KeyModifiers::CONTROL) => format!("ctrl+{letter}").parse().ok(),
            _ => None,
        }
    }
}

impl std::str::FromStr for Shortcut {
    type Err = anyhow::Error;

    fn from_str(input: &str) -> Result<Self> {
        let input = input.to_ascii_lowercase();
        let (key, control) = if let Some(letter) = input.strip_prefix("ctrl+") {
            (letter, true)
        } else {
            (input.as_str(), false)
        };
        let code = match (key.as_bytes(), control) {
            (b"enter", false) => KeyCode::Enter,
            (b"space", false) => KeyCode::Char(' '),
            ([byte @ (b'a'..=b'z' | b'0'..=b'9')], false) => KeyCode::Char(char::from(*byte)),
            ([byte @ b'a'..=b'z'], true) if !matches!(byte, b'c' | b'i' | b'm') => {
                KeyCode::Char(char::from(*byte))
            }
            _ => bail!(
                "Use Enter, Space, a letter or digit, or Ctrl+letter (except Ctrl+C, Ctrl+I and Ctrl+M)"
            ),
        };
        let modifiers = if control {
            KeyModifiers::CONTROL
        } else {
            KeyModifiers::NONE
        };
        Ok(Self(code, modifiers))
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            KeyCode::Enter => out.write_str("Enter"),
            KeyCode::Char(' ') => out.write_str("Space"),
            KeyCode::Char(letter) if self.1 == KeyModifiers::CONTROL => {
                write!(out, "Ctrl+{letter}")
            }
            KeyCode::Char(letter) => write!(out, "{letter}"),
            _ => unreachable!("unsupported shortcut"),
        }
    }
}

pub struct RawMode;

impl RawMode {
    pub fn enable() -> Result<Self> {
        terminal::enable_raw_mode()
            .context("Cannot read terminal keys. Run listen in an interactive terminal.")?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

pub enum Action {
    Match,
    Cancel,
    Continue,
}

pub fn poll(shortcut: &Shortcut) -> Result<Action> {
    if event::poll(Duration::from_millis(50)).context("Cannot poll terminal input")?
        && let Event::Key(key) = event::read().context("Cannot read terminal key")?
        && key.kind == KeyEventKind::Press
    {
        if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
            return Ok(Action::Cancel);
        }
        if key.code == shortcut.0 && key.modifiers == shortcut.1 {
            return Ok(Action::Match);
        }
    }
    Ok(Action::Continue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shortcuts_and_reserves_cancel() {
        assert_eq!(
            "CTRL+R".parse::<Shortcut>().unwrap(),
            Shortcut(KeyCode::Char('r'), KeyModifiers::CONTROL)
        );
        assert_eq!(
            "Enter".parse::<Shortcut>().unwrap(),
            Shortcut(KeyCode::Enter, KeyModifiers::NONE)
        );
        assert!("ctrl+c".parse::<Shortcut>().is_err());
        assert!("ctrl+7".parse::<Shortcut>().is_err());
    }
}
