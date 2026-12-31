# Voxital

Local push-to-talk dictation from your terminal. Hold a key, speak, release — text at your cursor. 100% offline, no cloud, no subscription.

- **100% local & offline** — no API key; model is cached and kept warm in memory across clips.
- **Cross-platform global push-to-talk** — macOS, Linux (Wayland & X11), and Windows: hold a key in any app, release to transcribe and paste at the cursor.
- **Background service** — run automatically at login via `voxital start` / `status` / `stop` (`launchd` on macOS, `systemd --user` on Linux, Task Scheduler on Windows).
- **Interactive setup** — arrow-key CLI prompts with live sound previews (powered by [`crates/clack-rs`](crates/clack-rs)).

## Quick start

### macOS & Linux (Homebrew)

```sh
brew install akadotsh/tap/voxital

voxital setup   # Pick mode, hold key, mic, sounds, and download whisper-small (488 MB)
voxital start   # Start push-to-talk in the background
```

### Build from source

Requires stable Rust, CMake, and `curl`:

- **macOS**:
  ```sh
  xcode-select --install
  brew install cmake
  cargo install --path .
  ```
- **Linux (Debian/Ubuntu)**:
  ```sh
  sudo apt install build-essential cmake pkg-config libasound2-dev libclang-dev curl
  cargo install --path .
  ```
- **Windows**:
  Install [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (C++ workload), CMake, and LLVM/Clang, then:
  ```powershell
  cargo install --path .
  ```

## Commands

| Command | Description |
| --- | --- |
| `voxital setup` | Interactive wizard to configure mode, keys, mic, sound cues, and model |
| `voxital listen` | Run in the foreground (push-to-talk or manual shortcuts) |
| `voxital start` | Install/refresh and start the background service |
| `voxital status` | Show background service state and PID |
| `voxital stop` | Stop the background service |
| `voxital doctor` | Check OS permissions/tools, detected microphones, and model status |
| `voxital models list` | Show available models and installation status |
| `voxital pull whisper-small` | Download and SHA-256 verify Whisper Small (488 MB) |
| `voxital models remove whisper-small` | Delete the cached model (`rm` / `delete` aliases) |
| `voxital transcribe <file.wav>` | Transcribe an uncompressed PCM or 32-bit float WAV file |

## Recording modes

Settings are saved to `${XDG_CONFIG_HOME:-~/.config}/voxital/settings` (`%APPDATA%\voxital\settings` on Windows) and can be overridden per run with flags or environment variables.

### Push-to-talk (macOS, Linux, Windows)

```sh
voxital listen --push-to-talk                 # Right Command (macOS) / Right Control (Linux & Windows)
voxital listen --hold-key left-shift --mic 1  # Choose modifier + mic
voxital listen --hold-key option-space        # Option+Space / Alt+Space chord (alias: alt-space)
```

- Hold your configured key, speak while the live meter is active, and release to transcribe and paste (`⌘V` on macOS, `Ctrl+V` on Linux/Windows, no Enter).
- Normal shortcuts (e.g. `⌘C` / `Ctrl+C`) pass through untouched; pressing another key while holding cancels the clip.
- Redirect stdout (`voxital listen > out.txt`) to write transcripts to a file instead of pasting.
- Sound presets (`--sound`): `classic`, `soft`, or `silent`.

### Manual shortcuts

```sh
voxital listen --list-mics
voxital listen --manual --mic 1 --start-key ctrl+r --stop-key ctrl+s
```

Environment variables for persistent defaults: `VOXITAL_MIC`, `VOXITAL_HOLD_KEY`, `VOXITAL_START_KEY`, `VOXITAL_STOP_KEY`, and `VOXITAL_MODEL_DIR`.

## Platform setup & permissions

Run `voxital doctor` at any time to inspect platform readiness.

### macOS
- **Microphone** — required for all recording.
- **Input Monitoring** — required for global push-to-talk.
- **Accessibility** — required for auto-pasting transcripts into the focused app.
- Background service: LaunchAgent at `~/Library/LaunchAgents/com.voxital.listen.plist` (logs in `~/Library/Logs/voxital.{out,err}.log`).

### Linux (Wayland & X11)
- **Global push-to-talk**: reads keyboard events via `/dev/input/event*` (evdev). Add your user to the `input` group and log out/in:
  ```sh
  sudo usermod -aG input "$USER"
  ```
- **Auto-paste**:
  - Wayland: install `wl-clipboard` (`wl-copy`) and `wtype` (or `ydotool`).
  - X11: install `xclip` (or `xsel`) and `xdotool`.
- **Background service**: `systemd --user` unit at `~/.config/systemd/user/voxital.service`.

### Windows
- **Global push-to-talk & auto-paste**: uses native Win32 keyboard hooks, clipboard, and `SendInput` (no extra tools required).
- **Microphone**: ensure microphone access is enabled in Settings > Privacy & security > Microphone.
- **Background service**: registered as a user logon task (`VoxitalListen`) via Windows Task Scheduler (`schtasks`).

## Models & verification

Models are cached in `~/.cache/voxital/models` (`%LOCALAPPDATA%\voxital\models` on Windows, override with `VOXITAL_MODEL_DIR`) and verified by SHA-256 on download. Standalone `[BLANK_AUDIO]` markers are automatically omitted.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
