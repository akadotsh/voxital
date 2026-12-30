use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const LABEL: &str = "com.voxital.listen";

fn home_dir() -> Result<PathBuf> {
    env::home_dir().context("Cannot locate home directory")
}

fn plist_path() -> Result<PathBuf> {
    Ok(home_dir()?
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

fn logs_dir() -> Result<PathBuf> {
    Ok(home_dir()?.join("Library").join("Logs"))
}

fn gui_domain() -> Result<String> {
    let output = Command::new("/usr/bin/id")
        .arg("-u")
        .output()
        .context("Cannot determine current user ID")?;
    ensure!(output.status.success(), "Failed to read current user ID");
    let uid = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(format!("gui/{uid}"))
}

fn service_target() -> Result<String> {
    Ok(format!("{}/{LABEL}", gui_domain()?))
}

fn is_loaded(target: &str) -> Result<bool> {
    let status = Command::new("/bin/launchctl")
        .args(["print", target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("Cannot run launchctl")?;
    Ok(status.success())
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render_plist(exe: &Path, logs: &Path, use_default_push_to_talk: bool) -> String {
    let exe_str = xml_escape(&exe.to_string_lossy());
    let out_log = xml_escape(&logs.join("voxital.out.log").to_string_lossy());
    let err_log = xml_escape(&logs.join("voxital.err.log").to_string_lossy());
    let extra_arg = if use_default_push_to_talk {
        "        <string>--push-to-talk</string>\n"
    } else {
        ""
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>/usr/bin/script</string>
        <string>-q</string>
        <string>/dev/null</string>
        <string>{exe_str}</string>
        <string>listen</string>
{extra_arg}    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
    <key>StandardOutPath</key>
    <string>{out_log}</string>
    <key>StandardErrorPath</key>
    <string>{err_log}</string>
</dict>
</plist>
"#
    )
}

fn ensure_plist(plist: &Path) -> Result<()> {
    let exe = env::current_exe()
        .context("Cannot locate the voxital executable")?
        .canonicalize()
        .unwrap_or_else(|_| env::current_exe().unwrap_or_default());
    let logs = logs_dir()?;
    if let Some(parent) = plist.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Cannot create {}", parent.display()))?;
    }
    fs::create_dir_all(&logs).with_context(|| format!("Cannot create {}", logs.display()))?;
    let has_saved_hold = crate::setup::Settings::load()?
        .and_then(|s| s.hold)
        .is_some();
    let contents = render_plist(&exe, &logs, !has_saved_hold);
    fs::write(plist, contents).with_context(|| format!("Cannot write {}", plist.display()))?;
    Ok(())
}

/// Starts the background LaunchAgent, creating or refreshing its plist if needed.
pub fn start() -> Result<()> {
    let plist = plist_path()?;
    let domain = gui_domain()?;
    let target = format!("{domain}/{LABEL}");
    if is_loaded(&target)? {
        println!("voxital is already running");
        return Ok(());
    }
    ensure_plist(&plist)?;
    let output = Command::new("/bin/launchctl")
        .args(["bootstrap", &domain])
        .arg(&plist)
        .output()
        .context("Cannot run launchctl bootstrap")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("Cannot start voxital: {}", stderr.trim());
    }
    println!("voxital started");
    Ok(())
}

/// Stops the background LaunchAgent if it is running.
pub fn stop() -> Result<()> {
    let target = service_target()?;
    if !is_loaded(&target)? {
        println!("voxital is not running");
        return Ok(());
    }
    let output = Command::new("/bin/launchctl")
        .args(["bootout", &target])
        .output()
        .context("Cannot run launchctl bootout")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("Cannot stop voxital: {}", stderr.trim());
    }
    println!("voxital stopped");
    Ok(())
}

/// Prints whether the background LaunchAgent is currently running.
pub fn status() -> Result<()> {
    let target = service_target()?;
    let output = Command::new("/bin/launchctl")
        .args(["print", &target])
        .output()
        .context("Cannot run launchctl print")?;
    if !output.status.success() {
        println!("voxital: stopped");
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let state = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("state = "))
        .unwrap_or("loaded");
    let pid = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("pid = "));
    match pid {
        Some(pid) => println!("voxital: {state} (pid {pid})"),
        None => println!("voxital: {state}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_escaped_launch_agent_plist() {
        let plist = render_plist(
            Path::new("/Users/a&b/.cargo/bin/voxital"),
            Path::new("/Users/a&b/Library/Logs"),
            true,
        );
        assert!(plist.contains("<string>/Users/a&amp;b/.cargo/bin/voxital</string>"));
        assert!(plist.contains("<string>--push-to-talk</string>"));
        assert!(plist.contains("<string>/Users/a&amp;b/Library/Logs/voxital.out.log</string>"));

        let saved = render_plist(
            Path::new("/usr/local/bin/voxital"),
            Path::new("/tmp/logs"),
            false,
        );
        assert!(!saved.contains("--push-to-talk"));
    }
}
