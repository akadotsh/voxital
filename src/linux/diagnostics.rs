use std::{
    env,
    fs::{self, OpenOptions},
    io,
    process::Command,
};

fn command_exists(name: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {name} >/dev/null 2>&1")])
        .status()
        .is_ok_and(|s| s.success())
}

pub fn report() {
    let wayland = env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let x11 = env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    let session = match (wayland, x11) {
        (true, _) => "Wayland",
        (false, true) => "X11",
        (false, false) => "headless (no DISPLAY or WAYLAND_DISPLAY)",
    };
    println!("Display server: {session}");

    let mut readable = false;
    let mut denied = false;
    if let Ok(entries) = fs::read_dir("/dev/input") {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("event"))
            {
                match OpenOptions::new().read(true).open(&path) {
                    Ok(_) => {
                        readable = true;
                        break;
                    }
                    Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                        denied = true;
                    }
                    Err(_) => {}
                }
            }
        }
    }
    if readable {
        println!("Input devices (/dev/input): accessible");
    } else if denied {
        println!(
            "Input devices (/dev/input): permission denied (run `sudo usermod -aG input $USER` and log out/in)"
        );
    } else {
        println!("Input devices (/dev/input): unavailable");
    }

    if wayland {
        let clip = if command_exists("wl-copy") {
            "wl-copy"
        } else {
            "missing (install wl-clipboard)"
        };
        let paste = if command_exists("wtype") {
            "wtype"
        } else if command_exists("ydotool") {
            "ydotool"
        } else {
            "missing (install wtype or ydotool)"
        };
        println!("Clipboard (auto-paste): {clip}");
        println!("Key injection (auto-paste): {paste}");
    } else if x11 {
        let clip = if command_exists("xclip") {
            "xclip"
        } else if command_exists("xsel") {
            "xsel"
        } else {
            "missing (install xclip or xsel)"
        };
        let paste = if command_exists("xdotool") {
            "xdotool"
        } else {
            "missing (install xdotool)"
        };
        println!("Clipboard (auto-paste): {clip}");
        println!("Key injection (auto-paste): {paste}");
    }

    let systemd = Command::new("systemctl")
        .args(["--user", "status"])
        .output()
        .is_ok();
    println!(
        "Background service (systemd --user): {}",
        if systemd { "available" } else { "unavailable" }
    );
}
