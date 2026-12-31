use super::{
    HoldKey,
    state::{HoldState, HoldTracker},
};
use anyhow::{Context, Result, ensure};
use std::{
    cell::RefCell,
    io::{self, IsTerminal, Write},
    path::Path,
    ptr,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
        },
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
            SendInput, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL,
            VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SPACE, VK_V,
        },
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG,
            PM_REMOVE, PeekMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
            WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
        },
    },
};

const CF_UNICODETEXT: u32 = 13;

struct HookState {
    target_vk: Option<u32>,
    paused: bool,
    tracker: HoldTracker,
}

thread_local! {
    static HOOK_STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

fn target_vk(key: HoldKey) -> Option<u32> {
    match key {
        HoldKey::RightCommand => Some(u32::from(VK_RWIN)),
        HoldKey::LeftCommand => Some(u32::from(VK_LWIN)),
        HoldKey::RightOption => Some(u32::from(VK_RMENU)),
        HoldKey::LeftOption => Some(u32::from(VK_LMENU)),
        HoldKey::RightControl => Some(u32::from(VK_RCONTROL)),
        HoldKey::LeftControl => Some(u32::from(VK_LCONTROL)),
        HoldKey::RightShift => Some(u32::from(VK_RSHIFT)),
        HoldKey::LeftShift => Some(u32::from(VK_LSHIFT)),
        HoldKey::OptionSpace => None,
    }
}

fn key_is_down(vk: u16) -> bool {
    // SAFETY: GetAsyncKeyState is safe to call with any virtual-key code.
    unsafe { (GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000) != 0 }
}

fn hold_key_is_down(key: HoldKey) -> bool {
    match key {
        HoldKey::RightCommand => key_is_down(VK_RWIN),
        HoldKey::LeftCommand => key_is_down(VK_LWIN),
        HoldKey::RightOption => key_is_down(VK_RMENU),
        HoldKey::LeftOption => key_is_down(VK_LMENU),
        HoldKey::RightControl => key_is_down(VK_RCONTROL),
        HoldKey::LeftControl => key_is_down(VK_LCONTROL),
        HoldKey::RightShift => key_is_down(VK_RSHIFT),
        HoldKey::LeftShift => key_is_down(VK_LSHIFT),
        HoldKey::OptionSpace => {
            (key_is_down(VK_LMENU) || key_is_down(VK_RMENU)) && key_is_down(VK_SPACE)
        }
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if (info.flags & LLKHF_INJECTED) == 0 {
            let pressed = match wparam as u32 {
                WM_KEYDOWN | WM_SYSKEYDOWN => Some(true),
                WM_KEYUP | WM_SYSKEYUP => Some(false),
                _ => None,
            };
            if let Some(pressed) = pressed {
                let vk = info.vkCode;
                let now = Instant::now();
                HOOK_STATE.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(state) = guard.as_mut()
                        && !state.paused
                    {
                        let is_target = state.target_vk == Some(vk);
                        let is_alt = vk == u32::from(VK_LMENU) || vk == u32::from(VK_RMENU);
                        let is_space = vk == u32::from(VK_SPACE);
                        state
                            .tracker
                            .on_key(is_target, is_alt, is_space, pressed, now);
                    }
                });
            }
        }
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
}

struct KeyboardHook {
    handle: HHOOK,
    key: HoldKey,
}

impl KeyboardHook {
    fn open(key: HoldKey) -> Result<Self> {
        HOOK_STATE.with(|cell| {
            *cell.borrow_mut() = Some(HookState {
                target_vk: target_vk(key),
                paused: false,
                tracker: HoldTracker::new(matches!(key, HoldKey::OptionSpace)),
            });
        });

        let handle =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), ptr::null_mut(), 0) };
        if handle.is_null() {
            HOOK_STATE.with(|cell| {
                *cell.borrow_mut() = None;
            });
            anyhow::bail!("Cannot install Windows keyboard hook (SetWindowsHookExW failed)");
        }

        Ok(Self { handle, key })
    }

    fn pump(&self) {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while unsafe { PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn pause(&self) {
        HOOK_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.paused = true;
            }
        });
    }

    fn resume(&self) {
        self.pump();
        let still_held = hold_key_is_down(self.key);
        HOOK_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.tracker.reset_after_pause(still_held);
                state.paused = false;
            }
        });
    }

    fn state(&self) -> HoldState {
        HOOK_STATE.with(|cell| {
            cell.borrow()
                .as_ref()
                .map_or(HoldState::Idle, |s| s.tracker.state)
        })
    }

    fn set_state(&self, next: HoldState) {
        HOOK_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.tracker.state = next;
            }
        });
    }

    fn ready(&self, now: Instant) -> bool {
        HOOK_STATE.with(|cell| cell.borrow().as_ref().is_some_and(|s| s.tracker.ready(now)))
    }
}

impl Drop for KeyboardHook {
    fn drop(&mut self) {
        unsafe {
            UnhookWindowsHookEx(self.handle);
        }
        HOOK_STATE.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}

fn read_clipboard_utf16() -> Option<Vec<u16>> {
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return None;
            }
            let ptr = GlobalLock(handle) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len + 1);
            let copy = slice.to_vec();
            GlobalUnlock(handle);
            Some(copy)
        })();
        CloseClipboard();
        result
    }
}

fn write_clipboard_utf16(wide: &[u16]) -> Result<()> {
    unsafe {
        ensure!(
            OpenClipboard(ptr::null_mut()) != 0,
            "Cannot open Windows clipboard"
        );
        let result = (|| {
            ensure!(EmptyClipboard() != 0, "Cannot clear Windows clipboard");
            let byte_len = std::mem::size_of_val(wide);
            let mem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            ensure!(!mem.is_null(), "Cannot allocate clipboard memory");
            let dst = GlobalLock(mem) as *mut u16;
            ensure!(!dst.is_null(), "Cannot lock clipboard memory");
            ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
            GlobalUnlock(mem);
            ensure!(
                !SetClipboardData(CF_UNICODETEXT, mem).is_null(),
                "Cannot write Windows clipboard"
            );
            Ok(())
        })();
        CloseClipboard();
        result
    }
}

fn key_input(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn paste_text(text: &str) -> Result<()> {
    let previous = read_clipboard_utf16();
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    write_clipboard_utf16(&wide)?;
    std::thread::sleep(Duration::from_millis(25));

    let inputs = [
        key_input(VK_CONTROL, false),
        key_input(VK_V, false),
        key_input(VK_V, true),
        key_input(VK_CONTROL, true),
    ];
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    ensure!(sent == inputs.len() as u32, "SendInput failed to paste");

    if let Some(prev) = previous {
        std::thread::sleep(Duration::from_millis(120));
        let _ = write_clipboard_utf16(&prev);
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
    let hook = KeyboardHook::open(key)?;
    eprintln!(
        "Hold {} to record. Release to transcribe. Any other key cancels a clip.",
        key.display_label()
    );

    loop {
        hook.pump();
        if !hook.ready(Instant::now()) {
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        if !hold_key_is_down(key) {
            hook.set_state(HoldState::Idle);
            continue;
        }
        hook.set_state(HoldState::Recording);
        let mut cancelled = false;
        let clip = crate::audio::record(
            mic,
            || sound.play(true),
            |errors, meter| {
                if !hold_key_is_down(key) {
                    cancelled = true;
                    return Ok(());
                }
                if !io::stderr().is_terminal() {
                    eprintln!("Recording.");
                }
                loop {
                    meter();
                    hook.pump();
                    match hook.state() {
                        HoldState::Released => return Ok(()),
                        HoldState::Cancelled => {
                            cancelled = true;
                            return Ok(());
                        }
                        _ => {}
                    }
                    if !hold_key_is_down(key) {
                        cancelled = true;
                        return Ok(());
                    }
                    if let Ok(error) = errors.try_recv() {
                        return Err(error).context("Microphone stream failed");
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
            },
        );
        if !cancelled {
            let clip = clip.context(
                "Check your input device and allow microphone access in Settings > Privacy & security > Microphone",
            )?;
            hook.pause();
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
            hook.resume();
        } else if hook.state() == HoldState::Cancelled {
            hook.set_state(if hold_key_is_down(key) {
                HoldState::Blocked
            } else {
                HoldState::Idle
            });
        } else {
            hook.set_state(HoldState::Idle);
        }
    }
}
