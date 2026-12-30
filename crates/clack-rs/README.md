# clack-rs

A lightweight, Clack-inspired interactive prompt library for Rust CLIs built on `crossterm`.

## Features

- `Clack::intro`, `Clack::outro`, `Clack::outro_cancel` — clean vertical rail chrome (`┌`, `│`, `◆`, `◇`, `└`).
- `Clack::select` / `Clack::select_with_hook` — arrow-key (`↑`/`↓` and `k`/`j`) vertical radio selector with optional per-item hints and live highlight callbacks.
- `Clack::key_capture` — validated single-key shortcut prompt.
- `TerminalGuard` — RAII guard that enables raw mode and hides the cursor, restoring both automatically on drop.

## Example

```rust
use clack_rs::{Clack, SelectOption, TerminalGuard};
use std::io;

let mut ui = Clack::new(io::stderr().lock());
let _guard = TerminalGuard::enter(ui.writer_mut())?;
ui.intro("Setup")?;
let options = [
    SelectOption::new("classic").with_hint("Bottle sound on start & stop"),
    SelectOption::new("soft").with_hint("Purr on start, Frog on stop"),
    SelectOption::new("silent").with_hint("No sound cues"),
];
let choice = ui.select("Recording sounds", &options)?;
drop(_guard);
if let Some(i) = choice {
    ui.outro(&format!("Selected {}", options[i].label))?;
} else {
    ui.outro_cancel("Cancelled.")?;
}
```
