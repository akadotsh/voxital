use super::{
    HoldKey,
    state::{HoldState, HoldTracker},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, IsTerminal, Read, Write},
    os::fd::AsRawFd,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const EV_KEY: u16 = 0x01;
const KEY_A: usize = 30;
const KEY_SPACE: u16 = 57;
const KEY_LEFTCTRL: u16 = 29;
const KEY_RIGHTCTRL: u16 = 97;
const KEY_LEFTSHIFT: u16 = 42;
const KEY_RIGHTSHIFT: u16 = 54;
const KEY_LEFTALT: u16 = 56;
const KEY_RIGHTALT: u16 = 100;
const KEY_LEFTMETA: u16 = 125;
const KEY_RIGHTMETA: u16 = 126;
const KEY_MAX: usize = 0x2ff;

fn target_keycode(key: HoldKey) -> Option<u16> {
    match key {
        HoldKey::RightCommand => Some(KEY_RIGHTMETA),
        HoldKey::LeftCommand => Some(KEY_LEFTMETA),
        HoldKey::RightOption => Some(KEY_RIGHTALT),
        HoldKey::LeftOption => Some(KEY_LEFTALT),
        HoldKey::RightControl => Some(KEY_RIGHTCTRL),
        HoldKey::LeftControl => Some(KEY_LEFTCTRL),
        HoldKey::RightShift => Some(KEY_RIGHTSHIFT),
        HoldKey::LeftShift => Some(KEY_LEFTSHIFT),
        HoldKey::OptionSpace => None,
    }
}

fn eviocgbit(ev: u32, len: usize) -> u32 {
    (2 << 30) | ((len as u32) << 16) | ((b'E' as u32) << 8) | (0x20 + ev)
}

fn test_bit(bits: &[u8], bit: usize) -> bool {
    bits.get(bit / 8)
        .is_some_and(|byte| (byte & (1 << (bit % 8))) != 0)
}

fn is_keyboard(file: &File) -> bool {
    let mut ev_bits = [0u8; 8];
    let rc = unsafe {
        libc::ioctl(
            file.as_raw_fd(),
            eviocgbit(0, ev_bits.len()) as _,
            ev_bits.as_mut_ptr(),
        )
    };
    if rc < 0 || !test_bit(&ev_bits, usize::from(EV_KEY)) {
        return false;
    }

    let mut key_bits = [0u8; KEY_MAX / 8 + 1];
    let rc = unsafe {
        libc::ioctl(
            file.as_raw_fd(),
            eviocgbit(u32::from(EV_KEY), key_bits.len()) as _,
            key_bits.as_mut_ptr(),
        )
    };
    rc >= 0 && test_bit(&key_bits, KEY_A) && test_bit(&key_bits, usize::from(KEY_SPACE))
}

struct KeyboardListener {
    devices: Vec<File>,
    target: Option<u16>,
    tracker: HoldTracker,
}

impl KeyboardListener {
    fn open(key: HoldKey) -> Result<Self> {
        let mut devices = Vec::new();
        let mut saw_permission_denied = false;

        let entries = fs::read_dir("/dev/input")
            .context("Cannot read /dev/input. Global push-to-talk requires Linux evdev access.")?;
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name.starts_with("event") {
                continue;
            }
            match OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)
            {
                Ok(file) => {
                    if is_keyboard(&file) {
                        devices.push(file);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    saw_permission_denied = true;
                }
                Err(_) => {}
            }
        }

        if devices.is_empty() {
            if saw_permission_denied {
                bail!(
                    "Cannot read keyboard devices in /dev/input (permission denied). \
                     Add your user to the `input` group (`sudo usermod -aG input $USER`), \
                     then log out and back in."
                );
            }
            bail!("No keyboard devices found in /dev/input.");
        }

        Ok(Self {
            devices,
            target: target_keycode(key),
            tracker: HoldTracker::new(matches!(key, HoldKey::OptionSpace)),
        })
    }

    fn poll(&mut self, timeout_ms: i32) -> Result<()> {
        let mut fds: Vec<libc::pollfd> = self
            .devices
            .iter()
            .map(|file| libc::pollfd {
                fd: file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();

        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
        if ready < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                return Ok(());
            }
            return Err(err).context("Keyboard poll failed");
        }
        if ready == 0 {
            return Ok(());
        }

        let now = Instant::now();
        let event_size = std::mem::size_of::<libc::input_event>();
        let mut buf = vec![0u8; event_size * 16];

        for (index, pfd) in fds.iter().enumerate() {
            if pfd.revents & libc::POLLIN == 0 {
                continue;
            }
            loop {
                match self.devices[index].read(&mut buf) {
                    Ok(0) => break,
                    Ok(bytes) => {
                        for chunk in buf[..bytes].chunks_exact(event_size) {
                            let event = unsafe {
                                std::ptr::read_unaligned(chunk.as_ptr().cast::<libc::input_event>())
                            };
                            if event.type_ != EV_KEY || event.value == 2 {
                                continue;
                            }
                            let pressed = event.value == 1;
                            let is_target = self.target == Some(event.code);
                            let is_alt = event.code == KEY_LEFTALT || event.code == KEY_RIGHTALT;
                            let is_space = event.code == KEY_SPACE;
                            self.tracker
                                .on_key(is_target, is_alt, is_space, pressed, now);
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }
        Ok(())
    }

    fn drain(&mut self) {
        let mut buf = [0u8; 512];
        for device in &mut self.devices {
            while matches!(device.read(&mut buf), Ok(n) if n > 0) {}
        }
        self.tracker.reset_after_pause(false);
    }
}

fn command_exists(name: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {name} >/dev/null 2>&1")])
        .status()
        .is_ok_and(|s| s.success())
}

fn run_with_stdin(program: &str, args: &[&str], input: &[u8]) -> Result<()> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("Cannot run {program}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input)?;
    }
    let status = child.wait()?;
    ensure!(status.success(), "{program} exited with {status}");
    Ok(())
}

fn paste_text(text: &str) -> Result<()> {
    let is_wayland = env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());

    if is_wayland {
        ensure!(
            command_exists("wl-copy"),
            "Install `wl-clipboard` (wl-copy) and `wtype` (or `ydotool`) for Wayland auto-paste"
        );
        let previous = Command::new("wl-paste")
            .arg("--no-newline")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| o.stdout);

        run_with_stdin("wl-copy", &[], text.as_bytes())?;
        std::thread::sleep(Duration::from_millis(30));

        let pasted = if command_exists("wtype") {
            Command::new("wtype")
                .args(["-M", "ctrl", "-k", "v", "-m", "ctrl"])
                .status()
                .is_ok_and(|s| s.success())
        } else if command_exists("ydotool") {
            Command::new("ydotool")
                .args(["key", "29:1", "47:1", "47:0", "29:0"])
                .status()
                .is_ok_and(|s| s.success())
        } else {
            bail!("Install `wtype` or `ydotool` for Wayland auto-paste");
        };

        ensure!(pasted, "Failed to send paste keystroke on Wayland");
        if let Some(prev) = previous {
            std::thread::sleep(Duration::from_millis(120));
            let _ = run_with_stdin("wl-copy", &[], &prev);
        }
        return Ok(());
    }

    ensure!(
        env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()),
        "No graphical session detected (DISPLAY/WAYLAND_DISPLAY unset)"
    );

    let use_xclip = command_exists("xclip");
    let use_xsel = !use_xclip && command_exists("xsel");
    ensure!(
        use_xclip || use_xsel,
        "Install `xclip` (or `xsel`) and `xdotool` for X11 auto-paste"
    );
    ensure!(
        command_exists("xdotool"),
        "Install `xdotool` for X11 auto-paste"
    );

    let previous = if use_xclip {
        Command::new("xclip")
            .args(["-o", "-selection", "clipboard"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| o.stdout)
    } else {
        Command::new("xsel")
            .args(["--clipboard", "--output"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| o.stdout)
    };

    if use_xclip {
        run_with_stdin("xclip", &["-selection", "clipboard"], text.as_bytes())?;
    } else {
        run_with_stdin("xsel", &["--clipboard", "--input"], text.as_bytes())?;
    }
    std::thread::sleep(Duration::from_millis(30));

    let status = Command::new("xdotool")
        .args(["key", "--clearmodifiers", "ctrl+v"])
        .status()
        .context("Cannot run xdotool")?;
    ensure!(status.success(), "xdotool failed to send Ctrl+V");

    if let Some(prev) = previous {
        std::thread::sleep(Duration::from_millis(120));
        if use_xclip {
            let _ = run_with_stdin("xclip", &["-selection", "clipboard"], &prev);
        } else {
            let _ = run_with_stdin("xsel", &["--clipboard", "--input"], &prev);
        }
    }
    Ok(())
}

pub fn listen(
    key: HoldKey,
    mic: Option<usize>,
    model: &Path,
    sound: crate::setup::Sound,
) -> Result<()> {
    let transcriber = crate::inference::Transcriber::load(model)?;
    let mut listener = KeyboardListener::open(key)?;
    eprintln!(
        "Hold {} to record. Release to transcribe. Any other key cancels a clip.",
        key.display_label()
    );

    loop {
        listener.poll(25)?;
        if !listener.tracker.ready(Instant::now()) {
            continue;
        }
        listener.tracker.state = HoldState::Recording;
        let mut cancelled = false;
        let mut poll_error = None;
        let clip = crate::audio::record(
            mic,
            || sound.play(true),
            |errors, meter| {
                if !io::stderr().is_terminal() {
                    eprintln!("Recording.");
                }
                loop {
                    meter();
                    if let Err(error) = listener.poll(25) {
                        poll_error = Some(error);
                        return Ok(());
                    }
                    match listener.tracker.state {
                        HoldState::Released => return Ok(()),
                        HoldState::Cancelled => {
                            cancelled = true;
                            return Ok(());
                        }
                        _ => {}
                    }
                    if let Ok(error) = errors.try_recv() {
                        return Err(error).context("Microphone stream failed");
                    }
                }
            },
        );
        if let Some(error) = poll_error {
            return Err(error);
        }
        if !cancelled {
            let clip = clip.context("Check your input device and audio permissions")?;
            sound.play(false);
            let text = transcriber.transcribe(&clip)?;
            if !text.is_empty() {
                if io::stdout().is_terminal() {
                    if let Err(error) = paste_text(&text) {
                        eprintln!("voxital: auto-paste unavailable ({error:#})");
                        writeln!(io::stdout().lock(), "{text}")?;
                    }
                } else {
                    writeln!(io::stdout().lock(), "{text}")?;
                }
            }
            listener.drain();
        } else if listener.tracker.state == HoldState::Cancelled {
            listener.tracker.state = if listener.tracker.target_down {
                HoldState::Blocked
            } else {
                HoldState::Idle
            };
        } else {
            listener.tracker.state = HoldState::Idle;
        }
    }
}
