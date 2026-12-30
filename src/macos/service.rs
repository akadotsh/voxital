use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    path::PathBuf,
    process::{Command, Stdio},
};

const LABEL: &str = "com.voxital.listen";

fn plist_path() -> Result<PathBuf> {
    let home = env::home_dir().context("Cannot locate home directory")?;
    Ok(home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{LABEL}.plist")))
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

/// Starts the background LaunchAgent if it is not already running.
pub fn start() -> Result<()> {
    let plist = plist_path()?;
    ensure!(
        plist.exists(),
        "LaunchAgent not found at {}",
        plist.display()
    );
    let domain = gui_domain()?;
    let target = format!("{domain}/{LABEL}");
    if is_loaded(&target)? {
        println!("voxital is already running");
        return Ok(());
    }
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
