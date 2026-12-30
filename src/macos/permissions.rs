use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{self, Write},
    process::Command,
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn voxital_mic_status() -> i32;
    fn voxital_request_mic();
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
    fn CGPreflightPostEventAccess() -> bool;
    fn CGRequestPostEventAccess() -> bool;
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Status {
    Granted,
    Undetermined,
    Denied,
    Restricted,
    Unavailable,
}

#[derive(Clone, Copy)]
enum Permission {
    Mic,
    Input,
    Paste,
}

impl Permission {
    fn name(self) -> &'static str {
        match self {
            Self::Mic => "Microphone",
            Self::Input => "Input Monitoring",
            Self::Paste => "Accessibility",
        }
    }
    fn pane(self) -> &'static str {
        match self {
            Self::Mic => "Microphone",
            Self::Input => "ListenEvent",
            Self::Paste => "Accessibility",
        }
    }
    fn status(self) -> Status {
        unsafe {
            match self {
                Self::Mic => match voxital_mic_status() {
                    0 => Status::Undetermined,
                    1 => Status::Restricted,
                    2 => Status::Denied,
                    3 => Status::Granted,
                    _ => Status::Unavailable,
                },
                Self::Input if CGPreflightListenEventAccess() => Status::Granted,
                Self::Paste if CGPreflightPostEventAccess() => Status::Granted,
                _ => Status::Unavailable,
            }
        }
    }
    fn should_request(self, status: Status) -> bool {
        match self {
            Self::Mic => status == Status::Undetermined,
            Self::Input | Self::Paste => status == Status::Unavailable,
        }
    }

    fn check(self, host: &str) -> Result<()> {
        let status = self.status();
        if status == Status::Granted {
            return Ok(());
        }
        let name = self.name();
        ensure!(
            status != Status::Restricted,
            "{name} is restricted by macOS policy. Contact the administrator of this Mac."
        );
        eprintln!("Voxital needs {name}. In the macOS prompt, look for {host} or Voxital.");
        if self.should_request(status) {
            unsafe {
                match self {
                    Self::Mic => voxital_request_mic(),
                    Self::Input => {
                        CGRequestListenEventAccess();
                    }
                    Self::Paste => {
                        CGRequestPostEventAccess();
                    }
                }
            }
        }
        if self.status() == Status::Granted {
            return Ok(());
        }
        eprintln!(
            "Enable {name} for the app named by macOS in System Settings > Privacy & Security > {name}."
        );
        if crate::setup::interactive() {
            eprint!("Open this Settings pane now? [y/N] ");
            io::stderr().flush()?;
            let mut answer = String::new();
            io::stdin().read_line(&mut answer)?;
            if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                let url = format!(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_{}",
                    self.pane()
                );
                ensure!(
                    Command::new("/usr/bin/open")
                        .arg(url)
                        .status()
                        .context("Cannot open System Settings")?
                        .success(),
                    "Could not open the {name} pane."
                );
                eprintln!("Waiting up to one minute for {name} approval. Ctrl+C cancels.");
                let deadline = Instant::now() + Duration::from_secs(60);
                while Instant::now() < deadline {
                    if self.status() == Status::Granted {
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
        }
        bail!(
            "{name} is unavailable. After granting access, fully quit and reopen {host}, then rerun the same listen command."
        );
    }
}

fn host() -> String {
    match std::env::var("TERM_PROGRAM").as_deref() {
        Ok("Apple_Terminal") => "Terminal".into(),
        Ok("iTerm.app") => "iTerm".into(),
        Ok("vscode") => "Visual Studio Code".into(),
        Ok(value)
            if !value.is_empty()
                && value
                    .chars()
                    .all(|c| c.is_alphanumeric() || " ._-".contains(c)) =>
        {
            value.into()
        }
        _ => "the app hosting this terminal".into(),
    }
}

pub fn preflight(push_to_talk: bool, paste: bool) -> Result<()> {
    let host = host();
    Permission::Mic.check(&host)?;
    if push_to_talk {
        Permission::Input.check(&host)?;
        if paste && let Err(error) = Permission::Paste.check(&host) {
            eprintln!(
                "{error} Transcripts will appear in this terminal while paste is unavailable."
            );
        }
    }
    Ok(())
}

pub fn report() {
    println!("Terminal host: {}", host());
    for (permission, purpose) in [
        (Permission::Mic, "recording"),
        (Permission::Input, "push-to-talk"),
        (Permission::Paste, "auto-paste"),
    ] {
        println!(
            "{} ({}): {}",
            permission.name(),
            purpose,
            match permission.status() {
                Status::Granted => "granted",
                Status::Denied => "denied",
                Status::Undetermined => "not requested",
                Status::Restricted => "restricted",
                Status::Unavailable => "not granted or unavailable",
            }
        );
    }
}

#[test]
fn requests_only_actionable_permissions() {
    for permission in [Permission::Mic, Permission::Input, Permission::Paste] {
        assert!(!permission.should_request(Status::Granted));
    }
    assert!(!Permission::Mic.should_request(Status::Denied));
    assert!(!Permission::Mic.should_request(Status::Restricted));
    assert!(Permission::Mic.should_request(Status::Undetermined));
    assert!(Permission::Input.should_request(Status::Unavailable));
}
