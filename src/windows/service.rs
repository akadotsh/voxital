use anyhow::{Context, Result, bail};
use std::{env, path::Path, process::Command};

const TASK_NAME: &str = "VoxitalListen";

fn task_command(exe: &Path, use_default_push_to_talk: bool) -> String {
    let exe_str = exe.to_string_lossy();
    if use_default_push_to_talk {
        format!("\"{exe_str}\" listen --push-to-talk")
    } else {
        format!("\"{exe_str}\" listen")
    }
}

fn query_task() -> Result<Option<String>> {
    let output = Command::new("schtasks")
        .args(["/Query", "/TN", TASK_NAME, "/FO", "LIST"])
        .output()
        .context("Cannot run schtasks.exe")?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()))
}

fn parse_status(output: &str) -> &str {
    output
        .lines()
        .find_map(|line| {
            let trimmed = line.trim();
            trimmed.strip_prefix("Status:").map(str::trim)
        })
        .unwrap_or("unknown")
}

pub fn start() -> Result<()> {
    if let Some(info) = query_task()?
        && parse_status(&info).eq_ignore_ascii_case("running")
    {
        println!("voxital is already running");
        return Ok(());
    }

    let exe = env::current_exe()
        .context("Cannot locate the voxital executable")?
        .canonicalize()
        .unwrap_or_else(|_| env::current_exe().unwrap_or_default());
    let has_saved_hold = crate::setup::Settings::load()?
        .and_then(|s| s.hold)
        .is_some();
    let tr = task_command(&exe, !has_saved_hold);

    let create = Command::new("schtasks")
        .args([
            "/Create", "/F", "/SC", "ONLOGON", "/RL", "LIMITED", "/TN", TASK_NAME, "/TR", &tr,
        ])
        .output()
        .context("Cannot run schtasks /Create")?;
    if !create.status.success() {
        bail!(
            "Cannot register background task: {}",
            String::from_utf8_lossy(&create.stderr).trim()
        );
    }

    let run = Command::new("schtasks")
        .args(["/Run", "/TN", TASK_NAME])
        .output()
        .context("Cannot run schtasks /Run")?;
    if !run.status.success() {
        bail!(
            "Cannot start voxital: {}",
            String::from_utf8_lossy(&run.stderr).trim()
        );
    }

    println!("voxital started");
    Ok(())
}

pub fn stop() -> Result<()> {
    if query_task()?.is_none() {
        println!("voxital is not running");
        return Ok(());
    }
    let _ = Command::new("schtasks")
        .args(["/End", "/TN", TASK_NAME])
        .output();
    let delete = Command::new("schtasks")
        .args(["/Delete", "/F", "/TN", TASK_NAME])
        .output()
        .context("Cannot run schtasks /Delete")?;
    if !delete.status.success() {
        bail!(
            "Cannot stop voxital: {}",
            String::from_utf8_lossy(&delete.stderr).trim()
        );
    }
    println!("voxital stopped");
    Ok(())
}

pub fn status() -> Result<()> {
    match query_task()? {
        None => println!("voxital: stopped"),
        Some(info) => {
            let state = parse_status(&info);
            println!("voxital: {}", state.to_ascii_lowercase());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_task_command_and_parses_status() {
        let cmd = task_command(Path::new(r"C:\Users\Alice\bin\voxital.exe"), true);
        assert_eq!(
            cmd,
            r#""C:\Users\Alice\bin\voxital.exe" listen --push-to-talk"#
        );
        let output =
            "HostName:      PC\r\nTaskName:      \\VoxitalListen\r\nStatus:        Running\r\n";
        assert_eq!(parse_status(output), "Running");
    }
}
