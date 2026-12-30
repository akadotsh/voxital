use super::HoldKey;
use anyhow::{Context, Result, ensure};
use std::{
    cell::Cell,
    ffi::c_void,
    io::{self, IsTerminal, Write},
    path::Path,
    ptr::null,
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn voxital_register_option_space(
        context: Ref,
        callback: unsafe extern "C" fn(Ref, bool),
    ) -> Ref;
    fn voxital_unregister_option_space(handle: Ref);
    fn voxital_dispatch_option_space();
    fn voxital_front_app() -> i32;
    fn voxital_paste(target: i32, bytes: *const u8, length: usize) -> *const std::ffi::c_char;
}

type Ref = *mut c_void;
type TapCallback = unsafe extern "C" fn(Ref, u32, Ref, Ref) -> Ref;
const KEY_DOWN: u32 = 10;
const FLAGS_CHANGED: u32 = 12;
const TAP_DISABLED_TIMEOUT: u32 = 0xffff_fffe;
const TAP_DISABLED_USER: u32 = 0xffff_ffff;
const KEYCODE_FIELD: u32 = 9;
const SESSION_TAP: u32 = 1;
const HEAD_INSERT: u32 = 0;
const LISTEN_ONLY: u32 = 1;
const COMBINED_SESSION: i32 = 0;
const MODIFIER_SIDES: u64 = 0x207f;
const OTHER_MODIFIERS: u64 = 0x9e_0000; // Shift, Control, Option, Command and Fn.
const HOLD_DELAY: Duration = Duration::from_millis(220);

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightListenEventAccess() -> bool;
    fn CGEventTapCreate(
        location: u32,
        placement: u32,
        options: u32,
        mask: u64,
        callback: TapCallback,
        user: Ref,
    ) -> Ref;
    fn CGEventTapEnable(tap: Ref, enabled: bool);
    fn CGEventTapIsEnabled(tap: Ref) -> bool;
    fn CGEventGetFlags(event: Ref) -> u64;
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventSourceKeyState(source: i32, key: u16) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const c_void;
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source: u8) -> i32;
    fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: Ref, order: isize) -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: *const c_void);
    fn CFRunLoopRemoveSource(run_loop: Ref, source: Ref, mode: *const c_void);
    fn CFMachPortInvalidate(port: Ref);
    fn CFRelease(object: Ref);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Pending(Instant),
    Recording,
    Blocked,
    Released,
    Cancelled,
    Paused,
    Interrupted,
    TimedOut,
}

struct Input {
    keycode: u16,
    side: u64,
    family: u64,
    state: Cell<State>,
}

impl Input {
    fn new(key: HoldKey) -> Self {
        // Virtual keycodes from Events.h, side flags from IOLLEvent.h.
        let (keycode, side, family) = match key {
            HoldKey::OptionSpace => (0x31, 0x60, 1 << 19),
            HoldKey::RightCommand => (0x36, 0x10, 1 << 20),
            HoldKey::LeftCommand => (0x37, 0x08, 1 << 20),
            HoldKey::RightOption => (0x3d, 0x40, 1 << 19),
            HoldKey::LeftOption => (0x3a, 0x20, 1 << 19),
            HoldKey::RightControl => (0x3e, 0x2000, 1 << 18),
            HoldKey::LeftControl => (0x3b, 0x01, 1 << 18),
            HoldKey::RightShift => (0x3c, 0x04, 1 << 17),
            HoldKey::LeftShift => (0x38, 0x02, 1 << 17),
        };
        Self {
            keycode,
            side,
            family,
            state: Cell::new(State::Idle),
        }
    }

    fn modifier(&self, is_activation: bool, flags: u64, now: Instant) {
        let held = flags & self.side != 0;
        let chord = flags & ((MODIFIER_SIDES & !self.side) | (OTHER_MODIFIERS & !self.family)) != 0;
        let next = match self.state.get() {
            State::Idle if is_activation && held && !chord => State::Pending(now),
            State::Idle if is_activation && held => State::Blocked,
            State::Pending(_) if !held => State::Idle,
            State::Pending(_) if chord => State::Blocked,
            State::Recording if chord => State::Cancelled,
            State::Recording if !held => State::Released,
            State::Blocked if !held => State::Idle,
            state => state,
        };
        self.state.set(next);
    }

    fn hotkey(&self, pressed: bool, now: Instant) {
        let state = match (self.state.get(), pressed) {
            (State::Idle, true) => State::Pending(now),
            (State::Recording, false) => State::Released,
            (State::Pending(_) | State::Blocked, false) => State::Idle,
            (state, _) => state,
        };
        self.state.set(state);
    }

    fn key_down(&self) {
        match self.state.get() {
            State::Pending(_) => self.state.set(State::Blocked),
            State::Recording => self.state.set(State::Cancelled),
            _ => {}
        }
    }

    fn ready(&self, now: Instant) -> bool {
        matches!(self.state.get(), State::Pending(start) if now.duration_since(start) >= HOLD_DELAY)
    }

    fn held(&self) -> bool {
        // SAFETY: This queries only the configured key in the current login session.
        unsafe { CGEventSourceKeyState(COMBINED_SESSION, self.keycode) }
    }
}

unsafe extern "C" fn option_space(context: Ref, pressed: bool) {
    unsafe { &*context.cast::<Input>() }.hotkey(pressed, Instant::now());
}

struct Tap {
    hotkey: Ref,
    port: Ref,
    source: Ref,
    run_loop: Ref,
    input: Box<Input>,
}

impl Tap {
    fn open(key: HoldKey) -> Result<Self> {
        let input = Box::new(Input::new(key));
        let user = (&*input as *const Input).cast_mut().cast();
        // SAFETY: The input is heap allocated and outlives the tap and its run-loop source.
        // The source is installed, pumped and removed on this same thread.
        unsafe {
            let port = CGEventTapCreate(
                SESSION_TAP,
                HEAD_INSERT,
                LISTEN_ONLY,
                (1 << FLAGS_CHANGED) | (1 << KEY_DOWN),
                observe,
                user,
            );
            ensure!(
                !port.is_null(),
                "Cannot open the macOS keyboard listener. Check Input Monitoring and run from your logged-in desktop session."
            );
            let source = CFMachPortCreateRunLoopSource(null(), port, 0);
            if source.is_null() {
                CFMachPortInvalidate(port);
                CFRelease(port);
                anyhow::bail!("Cannot create the keyboard listener run-loop source");
            }
            let run_loop = CFRunLoopGetCurrent();
            CFRunLoopAddSource(run_loop, source, kCFRunLoopDefaultMode);
            let mut tap = Self {
                hotkey: std::ptr::null_mut(),
                port,
                source,
                run_loop,
                input,
            };
            if matches!(key, HoldKey::OptionSpace) {
                tap.hotkey = voxital_register_option_space(user, option_space);
                ensure!(
                    !tap.hotkey.is_null(),
                    "Could not reserve Option+Space. Check for a conflicting system or app shortcut, or choose another hold key."
                );
            }
            Ok(tap)
        }
    }

    fn poll(&self) -> Result<()> {
        // SAFETY: The source is attached to this thread's current run loop.
        unsafe {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.025, 0);
            if !self.hotkey.is_null() {
                voxital_dispatch_option_space();
            }
            if !CGEventTapIsEnabled(self.port)
                || matches!(self.input.state.get(), State::TimedOut | State::Interrupted)
            {
                ensure!(
                    CGPreflightListenEventAccess(),
                    "Input Monitoring was revoked. Grant access to the terminal host, then restart listen."
                );
                // macOS can transiently disable an event tap while audio starts or hotkeys fire.
                // Re-enable it automatically if Input Monitoring is still granted.
                CGEventTapEnable(self.port, true);
                if CGEventTapIsEnabled(self.port)
                    && matches!(self.input.state.get(), State::TimedOut | State::Interrupted)
                {
                    self.input.state.set(if self.input.held() {
                        State::Recording
                    } else {
                        State::Idle
                    });
                }
            }
            ensure!(
                self.input.state.get() != State::TimedOut,
                "Keyboard listener timed out while processing events. Restart voxital listen."
            );
            ensure!(
                self.input.state.get() != State::Interrupted,
                "macOS interrupted the keyboard listener (disabled by user/system). Restart voxital listen."
            );
            ensure!(
                CGEventTapIsEnabled(self.port),
                "macOS disabled the keyboard listener event tap. Restart voxital listen."
            );
        }
        Ok(())
    }

    fn pause(&self) {
        self.input.state.set(State::Paused);
        // SAFETY: The port remains valid until Tap is dropped.
        unsafe { CGEventTapEnable(self.port, false) };
    }

    fn resume(&self) {
        // SAFETY: Drain pending callbacks while the input is still paused, then re-enable.
        unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.001, 0) };
        if !self.hotkey.is_null() {
            unsafe { voxital_dispatch_option_space() };
        }
        self.input.state.set(if self.input.held() {
            State::Blocked
        } else {
            State::Idle
        });
        unsafe { CGEventTapEnable(self.port, true) };
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: Remove the source and invalidate the port before freeing callback data.
        unsafe {
            if !self.hotkey.is_null() {
                voxital_unregister_option_space(self.hotkey);
            }
            CFRunLoopRemoveSource(self.run_loop, self.source, kCFRunLoopDefaultMode);
            CFMachPortInvalidate(self.port);
            CFRelease(self.source);
            CFRelease(self.port);
        }
    }
}

unsafe extern "C" fn observe(_: Ref, kind: u32, event: Ref, user: Ref) -> Ref {
    // SAFETY: Tap owns the callback context and Quartz owns the event for this call.
    let input = unsafe { &*user.cast::<Input>() };
    if input.state.get() != State::Paused {
        match kind {
            FLAGS_CHANGED if !event.is_null() => {
                let flags = unsafe { CGEventGetFlags(event) };
                let is_activation = input.keycode != 0x31
                    && input.state.get() == State::Idle
                    && flags & input.side != 0
                    && unsafe { CGEventGetIntegerValueField(event, KEYCODE_FIELD) }
                        == i64::from(input.keycode);
                input.modifier(is_activation, flags, Instant::now());
            }
            // Any key cancels an in-progress hold. No keycode or text is read here.
            KEY_DOWN => {
                // Carbon delivers the reserved chord separately. Ignore its Space repeats.
                if input.keycode != 0x31
                    || !matches!(input.state.get(), State::Pending(_) | State::Recording)
                    || event.is_null()
                    || unsafe { CGEventGetIntegerValueField(event, KEYCODE_FIELD) } != 0x31
                {
                    input.key_down();
                }
            }
            TAP_DISABLED_TIMEOUT => input.state.set(State::TimedOut),
            TAP_DISABLED_USER => input.state.set(State::Interrupted),
            _ => {}
        }
    }
    event
}

pub fn listen(
    key: HoldKey,
    mic: Option<usize>,
    model: &Path,
    sound: crate::setup::Sound,
) -> Result<()> {
    let transcriber = crate::inference::Transcriber::load(model)?;
    let tap = Tap::open(key)?;
    let name = clap::ValueEnum::to_possible_value(&key).context("Invalid hold key")?;
    eprintln!(
        "Hold {} to record. Release to transcribe. Escape cancels a clip.",
        name.get_name()
    );
    loop {
        tap.poll()?;
        if !tap.input.ready(Instant::now()) {
            continue;
        }
        if !tap.input.held() {
            tap.input.state.set(State::Idle);
            continue;
        }
        tap.input.state.set(State::Recording);
        let mut cancelled = false;
        let mut tap_error = None;
        let clip = crate::audio::record(
            mic,
            || sound.play(true),
            |errors, meter| {
                if !tap.input.held() {
                    cancelled = true;
                    return Ok(());
                }
                if !io::stderr().is_terminal() {
                    eprintln!("Recording.");
                }
                loop {
                    meter();
                    if let Err(error) = tap.poll() {
                        tap_error = Some(error);
                        return Ok(());
                    }
                    match tap.input.state.get() {
                        State::Released => return Ok(()),
                        State::Cancelled => {
                            cancelled = true;
                            return Ok(());
                        }
                        _ => {}
                    }
                    if !tap.input.held() {
                        cancelled = true;
                        return Ok(());
                    }
                    if let Ok(error) = errors.try_recv() {
                        return Err(error).context("Microphone stream failed");
                    }
                }
            },
        );
        if let Some(error) = tap_error {
            return Err(error);
        }
        if !cancelled {
            let clip = clip.context("Check your input device and allow microphone access in System Settings > Privacy & Security > Microphone")?;
            tap.pause();
            let target = io::stdout()
                .is_terminal()
                .then(|| unsafe { voxital_front_app() });
            sound.play(false);
            let text = transcriber.transcribe(&clip)?;
            if !text.is_empty() {
                if let Some(target) = target {
                    // The native helper borrows the UTF-8 bytes and returns a static diagnostic.
                    let error = unsafe { voxital_paste(target, text.as_ptr(), text.len()) };
                    if !error.is_null() {
                        eprintln!(
                            "{}",
                            unsafe { std::ffi::CStr::from_ptr(error) }.to_string_lossy()
                        );
                        writeln!(io::stdout().lock(), "{text}")?;
                    }
                } else {
                    writeln!(io::stdout().lock(), "{text}")?;
                }
            }
            tap.resume();
        } else if tap.input.state.get() == State::Cancelled {
            tap.input.state.set(if tap.input.held() {
                State::Blocked
            } else {
                State::Idle
            });
        } else {
            tap.input.state.set(State::Idle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_space_requires_the_registered_chord() {
        let input = Input::new(HoldKey::OptionSpace);
        let now = Instant::now();
        input.key_down(); // Plain Space.
        input.modifier(false, 0x40 | input.family, now); // Option alone.
        assert_eq!(input.state.get(), State::Idle);
        input.hotkey(true, now);
        assert!(input.ready(now + HOLD_DELAY));
        input.state.set(State::Recording);
        input.hotkey(false, now);
        assert_eq!(input.state.get(), State::Released);
    }

    #[test]
    fn activation_requires_a_hold_and_its_own_side() {
        let input = Input::new(HoldKey::RightCommand);
        let now = Instant::now();
        input.modifier(false, 0x08 | input.family, now);
        assert_eq!(input.state.get(), State::Idle);
        input.modifier(true, input.side | input.family, now);
        assert!(!input.ready(now));
        assert!(input.ready(now + HOLD_DELAY));
        input.state.set(State::Recording);
        input.modifier(true, 0, now);
        assert_eq!(input.state.get(), State::Released);
    }

    #[test]
    fn shortcut_keys_and_escape_discard_the_hold() {
        let input = Input::new(HoldKey::RightCommand);
        let now = Instant::now();
        input.modifier(true, input.side | input.family | (1 << 17), now);
        assert_eq!(input.state.get(), State::Blocked);
        input.modifier(true, 0, now);
        input.modifier(true, input.side | input.family, now);
        input.key_down();
        assert_eq!(input.state.get(), State::Blocked);
        input.state.set(State::Recording);
        input.key_down();
        input.modifier(true, 0, now);
        assert_eq!(input.state.get(), State::Cancelled);
    }
}
