# Voxital

Voxital transcribes microphone recordings and WAV files locally from your terminal. It uses the multilingual Whisper Small model and enables whisper.cpp's Metal backend in native Apple Silicon builds.

## Build on Apple Silicon

Install current stable Rust for ARM64, the Xcode Command Line Tools, and CMake. The model downloader uses the system `curl`.

```sh
xcode-select --install
brew install cmake
cargo test --workspace
cargo install --path .
voxital --help
```

## Check permissions and devices

Run `voxital doctor` to see the terminal host, macOS permission status, detected input devices, and model installation. It reads status without prompting or recording. Before recording, `listen` checks Microphone access. Push-to-talk also checks Input Monitoring, and interactive auto-paste checks Accessibility. If macOS has already denied access, follow the terminal prompt to open the relevant System Settings pane. Voxital rechecks for up to one minute. If macOS requires a restart, quit the hosting terminal app completely, reopen it, and run the same command again.

## Interactive setup

Run `voxital setup` after installation, or start `voxital listen` without options in an interactive terminal. On first use, Voxital asks how you want to record, which microphone to use, and which sound preset to play on macOS. Use the arrow keys and Enter to choose, press your preferred shortcut when asked, or press Escape to cancel.

If Whisper Small is missing, setup offers to download it (488 MB). Choose Skip to download it later. During recording, a live mic meter appears on interactive stderr. Standalone Whisper `[BLANK_AUDIO]` markers are omitted from transcripts.

The wizard saves settings in `${XDG_CONFIG_HOME:-~/.config}/voxital/settings`. Run `voxital setup` again to change them. You can override settings for a run with options such as `--manual`, `--hold-key right-option`, `--mic 2`, or `--sound silent`. The microphone selection uses the number shown by `voxital listen --list-mics`. Rerun setup if your input device list changes.

## Record and transcribe

```sh
voxital models list
voxital pull whisper-small
voxital models remove whisper-small
voxital listen
```

On macOS, a sound cue plays when recording begins and when recording stops (`classic` plays `Bottle` on both start and stop; `soft` plays `Purr` on start and `Frog` on stop; `silent` disables cues). Wait for the recording prompt, say “The quick brown fox jumps over the lazy dog,” and press Enter. Expect those words on stdout. Prompts, download progress, and errors go to stderr. If macOS asks for microphone access, allow it for your terminal. You can also manage it in **System Settings → Privacy & Security → Microphone**, then relaunch the terminal if prompted.

The first pull downloads [Whisper Small](https://huggingface.co/ggerganov/whisper.cpp/blob/main/ggml-small.bin) (488 MB) and verifies its SHA-256 before caching it in `~/.cache/voxital/models`. Set `VOXITAL_MODEL_DIR` to use another directory. Once the model is cached, transcription works offline and requires no API key.

### Keyboard controls

```sh
voxital listen --list-mics
voxital listen --mic 1 --start-key ctrl+r --stop-key ctrl+s > transcript.txt
```

Choose the microphone number from your device list. With these options, press Ctrl+R to start and Ctrl+S to stop. Ctrl+C cancels. Shortcuts work while `listen` is running in the focused terminal. Use Enter, Space, a lowercase letter key, a digit, or a Ctrl+letter combination (Ctrl+C, Ctrl+I, and Ctrl+M are reserved). The terminal must pass the selected keys to Voxital.

For persistent defaults, add these lines to your shell profile (for example, `~/.zshrc`). Command-line flags override them.

```sh
export VOXITAL_MIC=1
export VOXITAL_START_KEY=ctrl+r
export VOXITAL_STOP_KEY=ctrl+s
```

### Push-to-talk across apps (macOS)

```sh
voxital listen --push-to-talk
voxital listen --hold-key right-option --mic 1
voxital listen --hold-key option-space
```

`--push-to-talk` defaults to Right Command. Use `--hold-key` to choose the left or right Command, Option, Control, or Shift key. With `option-space`, hold either Option, press and hold Space to record, then release Space to transcribe. Plain Space remains available for typing. Set `VOXITAL_HOLD_KEY=right-option` in your shell profile to use that key and enable push-to-talk by default. Unset it to use your saved mode, or pass `--manual` to switch for one run. Manual start and stop shortcuts apply in manual mode.

On first use, allow **Input Monitoring** under **System Settings → Privacy & Security** for the launching terminal or Voxital, whichever macOS presents. Quit and reopen the terminal if prompted, then rerun the command. **Microphone** access is a separate permission. See [Apple’s input-monitoring explanation](https://developer.apple.com/videos/play/wwdc2019/701/) and [microphone settings](https://support.apple.com/guide/mac-help/control-access-to-the-microphone-on-mac-mchla1b1e1fe/mac).

1. Keep `voxital listen --push-to-talk` running and focus a different app.
2. Hold Right Command by itself, wait for the start sound to finish (or for **Recording** to appear in silent mode), then speak. Release it to transcribe and paste at the focused cursor. Keep the intended tab focused until the text appears. Voxital sends ⌘V without pressing Enter. Grant Accessibility to your terminal when prompted. Redirect stdout to keep transcripts in a file instead. If paste permission is missing, focus moves to another app, or Secure Keyboard Entry is enabled, the transcript appears in the Voxital terminal. The stop sound plays after capture closes. Repeat for another clip.
3. Try a normal shortcut such as Right Command+C. It should reach the focused app without producing a transcript. A brief press arms nothing, and pressing another key during a longer hold discards the clip. Press Escape while holding the key to cancel explicitly.
4. Press Ctrl+C in the terminal running Voxital to exit.

Voxital resumes listening after each transcription and keeps the Whisper model loaded in memory across clips. macOS may prevent event delivery during Secure Keyboard Entry, even with Input Monitoring enabled. Voxital does not read typed text or save keyboard events.

### Background service (macOS)

You can run push-to-talk automatically in the background via a macOS `LaunchAgent` (auto-created at `~/Library/LaunchAgents/com.voxital.listen.plist` using your saved `voxital setup` configuration):

```sh
voxital start    # Create/refresh LaunchAgent and start in background
voxital status   # Show running state and PID
voxital stop     # Stop the background service
```

Logs are written to `~/Library/Logs/voxital.out.log` and `~/Library/Logs/voxital.err.log`. On first run as a background service, approve the macOS Microphone, Input Monitoring, and Accessibility prompts for `voxital`.

### Verify WAV transcription

Run `voxital transcribe audio.wav` with a recording whose words you know. On macOS with a system voice installed, you can also generate a test clip.

```sh
clip_dir="$(mktemp -d)"
say -o "$clip_dir/speech.aiff" "The quick brown fox jumps over the lazy dog."
afconvert -f WAVE -d LEI16@16000 "$clip_dir/speech.aiff" "$clip_dir/speech.wav"
voxital transcribe "$clip_dir/speech.wav" > "$clip_dir/transcript.txt"
cat "$clip_dir/transcript.txt"
```

Expect the same phrase, with possible capitalization or punctuation differences. Voxital accepts uncompressed PCM and 32-bit float WAV input and converts it to 16 kHz mono before inference. Clips and transcripts are processed after recording stops. Audio is held in memory, so this release is intended for short recordings.
