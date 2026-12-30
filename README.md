# Voxital

Local push-to-talk dictation from your terminal. Hold a key, speak, release — text at your cursor. 100% offline, no cloud, no subscription.

- **100% local & offline** — no API key; model is cached and kept warm in memory across clips.
- **Global push-to-talk (macOS)** — hold a key in any app, release to transcribe and paste at the cursor.
- **Background service** — run automatically at login via `voxital start` / `status` / `stop`.
- **Interactive setup** — arrow-key CLI prompts with live sound previews (powered by [`crates/clack-rs`](crates/clack-rs)).

## Quick start (Apple Silicon)

### Homebrew (recommended)

```sh
brew install akadotsh/tap/voxital

voxital setup   # Pick mode, hold key, mic, sounds, and download whisper-small (488 MB)
voxital start   # Start push-to-talk in the background
```

### Build from source

Requires stable Rust (ARM64), Xcode Command Line Tools, CMake, and `curl`:

```sh
xcode-select --install
brew install cmake
cargo install --path .
```

## Commands

| Command | Description |
| --- | --- |
| `voxital setup` | Interactive wizard to configure mode, keys, mic, sound cues, and model |
| `voxital listen` | Run in the foreground (push-to-talk or manual shortcuts) |
| `voxital start` | Create/refresh the macOS LaunchAgent and start in the background |
| `voxital status` | Show background service state and PID |
| `voxital stop` | Stop the background service |
| `voxital doctor` | Check macOS permissions, detected microphones, and model status |
| `voxital models list` | Show available models and installation status |
| `voxital pull whisper-small` | Download and SHA-256 verify Whisper Small (488 MB) |
| `voxital models remove whisper-small` | Delete the cached model (`rm` / `delete` aliases) |
| `voxital transcribe <file.wav>` | Transcribe an uncompressed PCM or 32-bit float WAV file |

## Recording modes

Settings are saved to `${XDG_CONFIG_HOME:-~/.config}/voxital/settings` and can be overridden per run with flags or environment variables.

### Push-to-talk (macOS)

```sh
voxital listen --push-to-talk                 # Defaults to right-command
voxital listen --hold-key left-shift --mic 1  # Choose modifier + mic
voxital listen --hold-key option-space        # Reserved Option+Space chord
```

- Hold your configured key, speak while the live meter is active, and release to transcribe and paste (`⌘V`, no Enter).
- Normal shortcuts (e.g. `⌘C`) pass through untouched; pressing **Escape** while holding cancels the clip.
- Redirect stdout (`voxital listen > out.txt`) to write transcripts to a file instead of pasting.
- Sound presets (`--sound`): `classic` (`Bottle` on start & stop), `soft` (`Purr` / `Frog`), or `silent`.

### Manual shortcuts

```sh
voxital listen --list-mics
voxital listen --manual --mic 1 --start-key ctrl+r --stop-key ctrl+s
```

Environment variables for persistent defaults: `VOXITAL_MIC`, `VOXITAL_HOLD_KEY`, `VOXITAL_START_KEY`, `VOXITAL_STOP_KEY`, and `VOXITAL_MODEL_DIR`.

## macOS permissions

Run `voxital doctor` at any time to inspect permission status without prompting:

- **Microphone** — required for all recording.
- **Input Monitoring** — required for global push-to-talk.
- **Accessibility** — required for auto-pasting transcripts into the focused app.

If macOS asks you to relaunch after granting access, quit and reopen your terminal (or run `voxital stop && voxital start` for the background service).

## Background service (macOS)

`voxital start` automatically generates `~/Library/LaunchAgents/com.voxital.listen.plist` using your saved `voxital setup` configuration (falling back to `--push-to-talk` if no hold key is saved). Logs are written to `~/Library/Logs/voxital.out.log` and `~/Library/Logs/voxital.err.log`.

## Models & verification

Models are cached in `~/.cache/voxital/models` (override with `VOXITAL_MODEL_DIR`) and verified by SHA-256 on download. Standalone `[BLANK_AUDIO]` markers are automatically omitted.

<details>
<summary>Verify WAV transcription with a generated macOS clip</summary>

```sh
clip_dir="$(mktemp -d)"
say -o "$clip_dir/speech.aiff" "The quick brown fox jumps over the lazy dog."
afconvert -f WAVE -d LEI16@16000 "$clip_dir/speech.aiff" "$clip_dir/speech.wav"
voxital transcribe "$clip_dir/speech.wav"
```

</details>

## Development

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```
