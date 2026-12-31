use anyhow::{Context, Result, bail};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const UNIT_NAME: &str = "voxital.service";

fn unit_path() -> Result<PathBuf> {
    let config_dir = env::var_os("XDG_CONFIG_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".config")))
        .context("Cannot locate config directory. Set XDG_CONFIG_HOME.")?;
    Ok(config_dir.join("systemd").join("user").join(UNIT_NAME))
}

fn systemd_quote(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let escaped = raw.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

pub fn render_unit(exe: &Path, use_default_push_to_talk: bool) -> String {
    let exe_str = systemd_quote(exe);
    let extra = if use_default_push_to_talk {
        " --push-to-talk"
    } else {
        ""
    };
    format!(
        "[Unit]\n\
Description=Voxital local push-to-talk dictation\n\
PartOf=graphical-session.target\n\
After=graphical-session.target\n\
\n\
[Service]\n\
Type=simple\n\
ExecStart={exe_str} listen{extra}\n\
Restart=on-failure\n\
RestartSec=2\n\
\n\
[Install]\n\
WantedBy=graphical-session.target\n"
    )
}

fn ensure_unit(path: &Path) -> Result<()> {
    let exe = env::current_exe()
        .context("Cannot locate the voxital executable")?
        .canonicalize()
        .unwrap_or_else(|_| env::current_exe().unwrap_or_default());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Cannot create {}", parent.display()))?;
    }
    let has_saved_hold = crate::setup::Settings::load()?
        .and_then(|s| s.hold)
        .is_some();
    let contents = render_unit(&exe, !has_saved_hold);
    fs::write(path, contents).with_context(|| format!("Cannot write {}", path.display()))?;
    Ok(())
}

fn run_systemctl(args: &[&str]) -> Result<std::process::Output> {
    Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .context("Cannot run `systemctl --user`. Ensure systemd user services are available.")
}

fn is_active() -> Result<bool> {
    let status = Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", UNIT_NAME])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("Cannot run `systemctl --user`")?;
    Ok(status.success())
}

pub fn start() -> Result<()> {
    if is_active()? {
        println!("voxital is already running");
        return Ok(());
    }
    let path = unit_path()?;
    ensure_unit(&path)?;
    let reload = run_systemctl(&["daemon-reload"])?;
    if !reload.status.success() {
        bail!(
            "Cannot reload systemd user daemon: {}",
            String::from_utf8_lossy(&reload.stderr).trim()
        );
    }
    let output = run_systemctl(&["enable", "--now", UNIT_NAME])?;
    if !output.status.success() {
        bail!(
            "Cannot start voxital: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    println!("voxital started");
    Ok(())
}

pub fn stop() -> Result<()> {
    if !is_active()? {
        println!("voxital is not running");
        return Ok(());
    }
    let output = run_systemctl(&["disable", "--now", UNIT_NAME])?;
    if !output.status.success() {
        bail!(
            "Cannot stop voxital: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    println!("voxital stopped");
    Ok(())
}

pub fn status() -> Result<()> {
    let output = run_systemctl(&[
        "show",
        "--property=ActiveState,MainPID",
        "--value",
        UNIT_NAME,
    ])?;
    if !output.status.success() {
        println!("voxital: stopped");
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines();
    let state = lines.next().unwrap_or("inactive").trim();
    let pid = lines.next().unwrap_or("0").trim();
    if state == "active" && pid != "0" && !pid.is_empty() {
        println!("voxital: running (pid {pid})");
    } else if state == "inactive" || state == "failed" {
        println!("voxital: stopped ({state})");
    } else {
        println!("voxital: {state}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_systemd_unit_with_quoted_path() {
        let unit = render_unit(Path::new("/home/alice/my bin/voxital"), true);
        assert!(unit.contains("ExecStart=\"/home/alice/my bin/voxital\" listen --push-to-talk"));
        let saved = render_unit(Path::new("/usr/local/bin/voxital"), false);
        assert!(saved.contains("ExecStart=\"/usr/local/bin/voxital\" listen\n"));
    }
}
