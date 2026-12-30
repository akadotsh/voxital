use crossterm::{
    cursor::{Hide, MoveToColumn, MoveUp, Show},
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    terminal::{self, Clear, ClearType},
};
use std::io::{self, Write};

/// An item displayed in a [`Clack::select`] prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub label: String,
    pub hint: Option<String>,
}

impl SelectOption {
    /// Creates an option with a primary label and no hint.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            hint: None,
        }
    }

    /// Attaches a dimmed hint displayed next to the label when highlighted.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Attaches an optional hint.
    pub fn with_optional_hint(mut self, hint: Option<impl Into<String>>) -> Self {
        self.hint = hint.map(Into::into);
        self
    }
}

/// Restores terminal raw mode and cursor visibility when dropped.
pub struct TerminalGuard {
    raw_enabled: bool,
    cursor_hidden: bool,
}

impl TerminalGuard {
    /// Enables raw mode and hides the cursor on `out`.
    pub fn enter(out: &mut impl Write) -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let mut guard = Self {
            raw_enabled: true,
            cursor_hidden: false,
        };
        write!(out, "{Hide}")?;
        out.flush()?;
        guard.cursor_hidden = true;
        Ok(guard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if self.cursor_hidden {
            let mut err = io::stderr();
            let _ = write!(err, "{Show}");
            let _ = err.flush();
        }
        if self.raw_enabled {
            let _ = terminal::disable_raw_mode();
        }
    }
}

/// Clack-inspired interactive prompt session writing to `W`.
pub struct Clack<W: Write> {
    out: W,
}

impl<W: Write> Clack<W> {
    /// Wraps a writer (typically `io::stderr().lock()`) for rendering prompts.
    pub fn new(out: W) -> Self {
        Self { out }
    }

    /// Returns a mutable reference to the underlying writer.
    pub fn writer_mut(&mut self) -> &mut W {
        &mut self.out
    }

    /// Prints the Clack session header (`┌  <title>`).
    pub fn intro(&mut self, title: &str) -> io::Result<()> {
        write!(
            self.out,
            "\x1b[36m┌\x1b[0m  \x1b[1m{title}\x1b[0m\r\n\x1b[90m│\x1b[0m\r\n"
        )?;
        self.out.flush()
    }

    /// Prints a successful Clack footer (`└  <message>`).
    pub fn outro(&mut self, message: &str) -> io::Result<()> {
        writeln!(self.out, "\x1b[32m└\x1b[0m  {message}")?;
        self.out.flush()
    }

    /// Prints a cancelled/error Clack footer (`└  <message>`).
    pub fn outro_cancel(&mut self, message: &str) -> io::Result<()> {
        writeln!(self.out, "\x1b[31m└\x1b[0m  {message}")?;
        self.out.flush()
    }

    /// Renders a vertical radio list and returns the chosen index, or `None` if cancelled.
    pub fn select(&mut self, label: &str, options: &[SelectOption]) -> io::Result<Option<usize>> {
        self.select_with_hook(label, options, |_| {})
    }

    /// Renders a vertical radio list, calling `on_highlight(index)` whenever the focused option changes.
    pub fn select_with_hook(
        &mut self,
        label: &str,
        options: &[SelectOption],
        mut on_highlight: impl FnMut(usize),
    ) -> io::Result<Option<usize>> {
        if options.is_empty() {
            return Ok(None);
        }
        let mut index = 0;
        let mut rendered_lines: u16 = 0;
        let mut last_highlighted: Option<usize> = None;
        loop {
            if last_highlighted != Some(index) {
                on_highlight(index);
                last_highlighted = Some(index);
            }
            if rendered_lines > 0 {
                write!(
                    self.out,
                    "{}{}{}",
                    MoveUp(rendered_lines),
                    MoveToColumn(0),
                    Clear(ClearType::FromCursorDown)
                )?;
            }
            let width = terminal_width();
            write!(self.out, "\x1b[36m◆\x1b[0m  \x1b[1m{label}\x1b[0m\r\n")?;
            for (i, option) in options.iter().enumerate() {
                let text = sanitize(&option.label, width.saturating_sub(12));
                if i == index {
                    if let Some(hint) = &option.hint {
                        write!(
                            self.out,
                            "\x1b[36m│\x1b[0m  \x1b[32m●\x1b[0m \x1b[1m{text}\x1b[0m  \x1b[2m{hint}\x1b[0m\r\n"
                        )?;
                    } else {
                        write!(
                            self.out,
                            "\x1b[36m│\x1b[0m  \x1b[32m●\x1b[0m \x1b[1m{text}\x1b[0m\r\n"
                        )?;
                    }
                } else {
                    write!(self.out, "\x1b[36m│\x1b[0m  \x1b[2m○ {text}\x1b[0m\r\n")?;
                }
            }
            write!(
                self.out,
                "\x1b[36m└\x1b[0m  \x1b[2m↑/↓ to move · Enter to select · Esc to cancel\x1b[0m"
            )?;
            self.out.flush()?;
            rendered_lines = (options.len() + 1) as u16;

            match read_key()? {
                Some(KeyEvent {
                    code: KeyCode::Up | KeyCode::Char('k'),
                    ..
                }) => index = (index + options.len() - 1) % options.len(),
                Some(KeyEvent {
                    code: KeyCode::Down | KeyCode::Char('j'),
                    ..
                }) => index = (index + 1) % options.len(),
                Some(KeyEvent {
                    code: KeyCode::Enter,
                    ..
                }) => {
                    let chosen = sanitize(&options[index].label, width.saturating_sub(8));
                    write!(
                        self.out,
                        "{}{}{}\x1b[32m◇\x1b[0m  {label}\r\n\x1b[90m│\x1b[0m  \x1b[2m{chosen}\x1b[0m\r\n\x1b[90m│\x1b[0m\r\n",
                        MoveUp(rendered_lines),
                        MoveToColumn(0),
                        Clear(ClearType::FromCursorDown)
                    )?;
                    self.out.flush()?;
                    return Ok(Some(index));
                }
                None => {
                    write!(
                        self.out,
                        "{}{}{}\x1b[31m■\x1b[0m  {label}\r\n\x1b[90m│\x1b[0m\r\n",
                        MoveUp(rendered_lines),
                        MoveToColumn(0),
                        Clear(ClearType::FromCursorDown)
                    )?;
                    self.out.flush()?;
                    return Ok(None);
                }
                _ => {}
            }
        }
    }

    /// Prompts for a single key press validated by `parse`, returning `None` on Esc or Ctrl+C.
    pub fn key_capture<T>(
        &mut self,
        label: &str,
        invalid_hint: &str,
        mut parse: impl FnMut(KeyEvent) -> Option<T>,
        format: impl Fn(&T) -> String,
    ) -> io::Result<Option<T>> {
        write!(
            self.out,
            "\x1b[36m◆\x1b[0m  \x1b[1m{label}\x1b[0m\r\n\x1b[36m└\x1b[0m  \x1b[2mPress a key · Esc to cancel\x1b[0m"
        )?;
        self.out.flush()?;
        while let Some(key) = read_key()? {
            if let Some(choice) = parse(key) {
                let display = format(&choice);
                write!(
                    self.out,
                    "{}{}{}\x1b[32m◇\x1b[0m  {label}\r\n\x1b[90m│\x1b[0m  \x1b[2m{display}\x1b[0m\r\n\x1b[90m│\x1b[0m\r\n",
                    MoveUp(1),
                    MoveToColumn(0),
                    Clear(ClearType::FromCursorDown)
                )?;
                self.out.flush()?;
                return Ok(Some(choice));
            }
            write!(
                self.out,
                "\r{}\x1b[36m└\x1b[0m  \x1b[33m{invalid_hint}\x1b[0m",
                Clear(ClearType::CurrentLine)
            )?;
            self.out.flush()?;
        }
        write!(
            self.out,
            "{}{}{}\x1b[31m■\x1b[0m  {label}\r\n\x1b[90m│\x1b[0m\r\n",
            MoveUp(1),
            MoveToColumn(0),
            Clear(ClearType::FromCursorDown)
        )?;
        self.out.flush()?;
        Ok(None)
    }
}

fn terminal_width() -> usize {
    terminal::size()
        .ok()
        .map(|(w, _)| usize::from(w))
        .filter(|&w| w > 0)
        .unwrap_or(80)
}

/// Strips control characters and truncates `text` to `max_chars` characters.
pub fn sanitize(text: &str, max_chars: usize) -> String {
    text.chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect()
}

fn read_key() -> io::Result<Option<KeyEvent>> {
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
    fn sanitize_strips_controls_and_truncates() {
        assert_eq!(sanitize("a\x1b[31mb\nc", 3), "a[3");
        assert_eq!(sanitize("classic", 10), "classic");
    }

    #[test]
    fn intro_and_outro_render_clack_chrome() {
        let mut buf = Vec::new();
        let mut ui = Clack::new(&mut buf);
        ui.intro("Setup").unwrap();
        ui.outro("Done").unwrap();
        let rendered = String::from_utf8(buf).unwrap();
        assert!(rendered.contains("┌"));
        assert!(rendered.contains("Setup"));
        assert!(rendered.contains("└"));
        assert!(rendered.contains("Done"));
    }

    #[test]
    fn select_empty_returns_none() {
        let mut buf = Vec::new();
        let mut ui = Clack::new(&mut buf);
        assert_eq!(ui.select("Empty", &[]).unwrap(), None);
    }
}
