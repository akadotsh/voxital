use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{env, fs, io, path::PathBuf, process::Command};

pub const NAME: &str = "whisper-small";
const FILE: &str = "ggml-small.bin";
const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin";
const SHA256: &str = "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b";
const SIZE: u64 = 487_601_967;

fn path() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("VOXITAL_MODEL_DIR").filter(|dir| !dir.is_empty()) {
        return Ok(PathBuf::from(dir).join(FILE));
    }
    #[cfg(target_os = "windows")]
    if let Some(dir) = env::var_os("LOCALAPPDATA").filter(|dir| !dir.is_empty()) {
        return Ok(PathBuf::from(dir).join("voxital").join("models").join(FILE));
    }
    #[cfg(target_os = "linux")]
    if let Some(dir) = env::var_os("XDG_CACHE_HOME").filter(|dir| !dir.is_empty()) {
        return Ok(PathBuf::from(dir).join("voxital").join("models").join(FILE));
    }
    let home =
        env::home_dir().context("Cannot find your home directory. Set VOXITAL_MODEL_DIR.")?;
    Ok(home
        .join(".cache")
        .join("voxital")
        .join("models")
        .join(FILE))
}

fn cached(path: &std::path::Path) -> Result<bool> {
    match path.metadata() {
        Ok(metadata) => Ok(metadata.is_file() && metadata.len() == SIZE),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("Cannot inspect {}", path.display())),
    }
}

pub fn installed() -> Result<bool> {
    cached(&path()?)
}

pub fn list() -> Result<()> {
    let status = if installed()? {
        "installed"
    } else {
        "available"
    };
    println!("{NAME}\t{status}");
    Ok(())
}

pub fn require() -> Result<PathBuf> {
    let path = path()?;
    ensure!(
        cached(&path)?,
        "Model missing or incomplete. Run `voxital pull {NAME}`."
    );
    Ok(path)
}

pub fn pull(name: &str) -> Result<()> {
    ensure!(
        name == NAME,
        "Unknown model {name:?}. Run `voxital models list`."
    );
    let path = path()?;
    if cached(&path)? && verified(&path)? {
        eprintln!("{NAME} is already cached.");
        return Ok(());
    }

    let dir = path
        .parent()
        .context("Cannot determine model cache directory")?;
    fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    let download =
        tempfile::NamedTempFile::new_in(dir).context("Cannot create temporary model file")?;

    eprintln!("Downloading {NAME} (488 MB)...");
    let status = Command::new("curl")
        .args([
            "--disable",
            "--fail",
            "--location",
            "--progress-bar",
            "--show-error",
            "--connect-timeout",
            "15",
            "--output",
        ])
        .arg(download.path())
        .arg(URL)
        .status()
        .context("Cannot run curl. Install curl and ensure it is on PATH.")?;
    if !status.success() {
        bail!("Download failed ({status}). Run `voxital pull {NAME}` to retry.");
    }
    ensure!(
        cached(download.path())? && verified(download.path())?,
        "Downloaded model failed integrity verification."
    );
    download
        .persist(&path)
        .with_context(|| format!("Cannot cache model at {}", path.display()))?;
    eprintln!("{NAME} is ready.");
    Ok(())
}

pub fn remove(name: &str) -> Result<()> {
    ensure!(
        name == NAME,
        "Unknown model {name:?}. Run `voxital models list`."
    );
    let path = path()?;
    if remove_at(&path)? {
        eprintln!("Removed {NAME} ({}).", path.display());
    } else {
        eprintln!("{NAME} is not installed.");
    }
    Ok(())
}

fn remove_at(path: &std::path::Path) -> Result<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("Cannot remove {}", path.display())),
    }
}

fn verified(path: &std::path::Path) -> Result<bool> {
    let mut file =
        fs::File::open(path).with_context(|| format!("Cannot open {}", path.display()))?;
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest).context("Cannot read model for verification")?;
    Ok(format!("{:x}", digest.finalize()) == SHA256)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_and_incomplete_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        assert!(!cached(&path).unwrap());
        fs::write(&path, b"incomplete").unwrap();
        assert!(!cached(&path).unwrap());
        assert!(!verified(&path).unwrap());
    }

    #[test]
    fn removes_cached_model_and_handles_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        assert!(!remove_at(&path).unwrap());
        fs::write(&path, b"model").unwrap();
        assert!(remove_at(&path).unwrap());
        assert!(!path.exists());
    }
}
