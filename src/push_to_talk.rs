#[cfg(target_os = "linux")]
#[path = "push_to_talk/linux.rs"]
mod linux;
#[cfg(target_os = "macos")]
#[path = "push_to_talk/macos.rs"]
mod macos;
#[cfg(target_os = "windows")]
#[path = "push_to_talk/windows.rs"]
mod windows;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum HoldKey {
    #[cfg_attr(target_os = "macos", default)]
    #[value(aliases = ["right-super", "right-win", "right-meta"])]
    RightCommand,
    #[value(aliases = ["left-super", "left-win", "left-meta"])]
    LeftCommand,
    #[value(alias = "right-alt")]
    RightOption,
    #[value(alias = "left-alt")]
    LeftOption,
    #[cfg_attr(not(target_os = "macos"), default)]
    #[value(alias = "right-ctrl")]
    RightControl,
    #[value(alias = "left-ctrl")]
    LeftControl,
    RightShift,
    LeftShift,
    #[value(aliases = ["option+space", "alt-space", "alt+space"])]
    OptionSpace,
}

impl HoldKey {
    /// Human-friendly label for interactive menus on the current OS.
    pub fn display_label(self) -> &'static str {
        if cfg!(target_os = "macos") {
            match self {
                Self::RightCommand => "right-command",
                Self::LeftCommand => "left-command",
                Self::RightOption => "right-option",
                Self::LeftOption => "left-option",
                Self::RightControl => "right-control",
                Self::LeftControl => "left-control",
                Self::RightShift => "right-shift",
                Self::LeftShift => "left-shift",
                Self::OptionSpace => "option-space",
            }
        } else if cfg!(target_os = "windows") {
            match self {
                Self::RightCommand => "right-win",
                Self::LeftCommand => "left-win",
                Self::RightOption => "right-alt",
                Self::LeftOption => "left-alt",
                Self::RightControl => "right-control",
                Self::LeftControl => "left-control",
                Self::RightShift => "right-shift",
                Self::LeftShift => "left-shift",
                Self::OptionSpace => "alt-space",
            }
        } else {
            match self {
                Self::RightCommand => "right-super",
                Self::LeftCommand => "left-super",
                Self::RightOption => "right-alt",
                Self::LeftOption => "left-alt",
                Self::RightControl => "right-control",
                Self::LeftControl => "left-control",
                Self::RightShift => "right-shift",
                Self::LeftShift => "left-shift",
                Self::OptionSpace => "alt-space",
            }
        }
    }
}

/// Platform-independent state machine for hold-to-talk key detection.
#[cfg(any(target_os = "linux", target_os = "windows", test))]
pub(crate) mod state {
    use std::time::{Duration, Instant};

    pub const HOLD_DELAY: Duration = Duration::from_millis(220);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum HoldState {
        Idle,
        Pending(Instant),
        Recording,
        Blocked,
        Released,
        Cancelled,
    }

    #[derive(Debug)]
    pub struct HoldTracker {
        pub state: HoldState,
        pub target_down: bool,
        pub alt_down: bool,
        pub space_down: bool,
        pub other_keys_down: usize,
        pub is_alt_space: bool,
    }

    impl HoldTracker {
        pub fn new(is_alt_space: bool) -> Self {
            Self {
                state: HoldState::Idle,
                target_down: false,
                alt_down: false,
                space_down: false,
                other_keys_down: 0,
                is_alt_space,
            }
        }

        pub fn on_key(
            &mut self,
            is_target: bool,
            is_alt: bool,
            is_space: bool,
            pressed: bool,
            now: Instant,
        ) {
            if self.is_alt_space {
                if is_alt {
                    self.alt_down = pressed;
                } else if is_space {
                    self.space_down = pressed;
                } else if pressed {
                    self.other_keys_down = self.other_keys_down.saturating_add(1);
                    self.cancel_or_block();
                    return;
                } else {
                    self.other_keys_down = self.other_keys_down.saturating_sub(1);
                    return;
                }

                let chord = self.alt_down && self.space_down;
                self.target_down = chord;
                self.state = match self.state {
                    HoldState::Idle if chord && self.other_keys_down == 0 => {
                        HoldState::Pending(now)
                    }
                    HoldState::Idle if chord => HoldState::Blocked,
                    HoldState::Pending(_) if !chord => HoldState::Idle,
                    HoldState::Recording if !chord => HoldState::Released,
                    HoldState::Blocked if !chord => HoldState::Idle,
                    state => state,
                };
                return;
            }

            if is_target {
                self.target_down = pressed;
                self.state = match self.state {
                    HoldState::Idle if pressed && self.other_keys_down == 0 => {
                        HoldState::Pending(now)
                    }
                    HoldState::Idle if pressed => HoldState::Blocked,
                    HoldState::Pending(_) if !pressed => HoldState::Idle,
                    HoldState::Recording if !pressed => HoldState::Released,
                    HoldState::Blocked if !pressed => HoldState::Idle,
                    state => state,
                };
            } else if pressed {
                self.other_keys_down = self.other_keys_down.saturating_add(1);
                self.cancel_or_block();
            } else {
                self.other_keys_down = self.other_keys_down.saturating_sub(1);
            }
        }

        fn cancel_or_block(&mut self) {
            match self.state {
                HoldState::Pending(_) => self.state = HoldState::Blocked,
                HoldState::Recording => self.state = HoldState::Cancelled,
                _ => {}
            }
        }

        pub fn ready(&self, now: Instant) -> bool {
            matches!(self.state, HoldState::Pending(start) if now.duration_since(start) >= HOLD_DELAY)
        }

        pub fn reset_after_pause(&mut self, still_held: bool) {
            self.target_down = still_held;
            self.other_keys_down = 0;
            self.state = if still_held {
                HoldState::Blocked
            } else {
                HoldState::Idle
            };
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn single_modifier_hold_and_release() {
            let mut tracker = HoldTracker::new(false);
            let now = Instant::now();
            tracker.on_key(true, false, false, true, now);
            assert!(!tracker.ready(now));
            assert!(tracker.ready(now + HOLD_DELAY));
            tracker.state = HoldState::Recording;
            tracker.on_key(true, false, false, false, now + HOLD_DELAY);
            assert_eq!(tracker.state, HoldState::Released);
        }

        #[test]
        fn other_key_blocks_pending_and_cancels_recording() {
            let mut tracker = HoldTracker::new(false);
            let now = Instant::now();
            tracker.on_key(true, false, false, true, now);
            tracker.on_key(false, false, false, true, now);
            assert_eq!(tracker.state, HoldState::Blocked);
            tracker.on_key(false, false, false, false, now);
            tracker.on_key(true, false, false, false, now);
            assert_eq!(tracker.state, HoldState::Idle);

            tracker.on_key(true, false, false, true, now);
            tracker.state = HoldState::Recording;
            tracker.on_key(false, false, false, true, now);
            assert_eq!(tracker.state, HoldState::Cancelled);
        }

        #[test]
        fn alt_space_chord_transitions() {
            let mut tracker = HoldTracker::new(true);
            let now = Instant::now();
            tracker.on_key(false, true, false, true, now);
            assert_eq!(tracker.state, HoldState::Idle);
            tracker.on_key(false, false, true, true, now);
            assert!(tracker.ready(now + HOLD_DELAY));
            tracker.state = HoldState::Recording;
            tracker.on_key(false, false, true, false, now + HOLD_DELAY);
            assert_eq!(tracker.state, HoldState::Released);

            tracker.reset_after_pause(true);
            assert_eq!(tracker.state, HoldState::Blocked);
            tracker.reset_after_pause(false);
            assert_eq!(tracker.state, HoldState::Idle);
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos::listen;

#[cfg(target_os = "linux")]
pub use linux::listen;

#[cfg(target_os = "windows")]
pub use windows::listen;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub fn listen(
    _: HoldKey,
    _: Option<usize>,
    _: &std::path::Path,
    _: crate::setup::Sound,
) -> anyhow::Result<()> {
    anyhow::bail!("Push-to-talk is not supported on this operating system")
}
