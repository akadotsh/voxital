mod audio;
#[cfg(target_os = "linux")]
#[path = "linux/diagnostics.rs"]
mod diagnostics;
#[cfg(target_os = "windows")]
#[path = "windows/diagnostics.rs"]
mod diagnostics;
mod inference;
mod keyboard;
mod models;
#[cfg(target_os = "macos")]
#[path = "macos/permissions.rs"]
mod permissions;
mod push_to_talk;
#[cfg(target_os = "linux")]
#[path = "linux/service.rs"]
mod service;
#[cfg(target_os = "macos")]
#[path = "macos/service.rs"]
mod service;
#[cfg(target_os = "windows")]
#[path = "windows/service.rs"]
mod service;
mod setup;

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand};
use keyboard::{Action, RawMode, Shortcut};
use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Parser)]
#[command(version, about, disable_help_subcommand = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Diagnose permissions, microphones and model installation
    Doctor,
    /// Choose and save recording preferences interactively
    Setup,
    /// Manage speech recognition models
    Models {
        #[command(subcommand)]
        command: Models,
    },
    /// Download and cache a model
    Pull { model: String },
    /// Record and transcribe from a microphone
    Listen(Listen),
    /// Start the background listener service
    Start,
    /// Stop the background listener service
    Stop,
    /// Show background listener service status
    Status,
    /// Transcribe a WAV file
    Transcribe { audio: PathBuf },
}

#[derive(Subcommand)]
enum Models {
    /// List available models and their cache status
    List,
    /// Delete a cached model from disk
    #[command(visible_aliases = ["rm", "delete"])]
    Remove { model: String },
}

#[derive(Args)]
struct Listen {
    /// Show input device numbers and names
    #[arg(long)]
    list_mics: bool,
    /// Input device number from --list-mics (defaults to the system input)
    #[arg(long, env = "VOXITAL_MIC")]
    mic: Option<usize>,
    /// Wait for this shortcut before starting (defaults to starting immediately)
    #[arg(long, env = "VOXITAL_START_KEY")]
    start_key: Option<Shortcut>,
    /// Stop recording and transcribe when this shortcut is pressed
    #[arg(long, env = "VOXITAL_STOP_KEY")]
    stop_key: Option<Shortcut>,
    /// Enable global push-to-talk (Right Command on macOS, Right Control on Linux/Windows)
    #[arg(long)]
    push_to_talk: bool,
    /// Modifier to hold for push-to-talk (also enables this mode)
    #[arg(long, value_enum, env = "VOXITAL_HOLD_KEY")]
    hold_key: Option<push_to_talk::HoldKey>,
    /// Use manual recording even when push-to-talk is configured
    #[arg(long)]
    manual: bool,
    /// Override the saved sound preset
    #[arg(long, value_enum)]
    sound: Option<setup::Sound>,
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("voxital: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Doctor => {
            #[cfg(target_os = "macos")]
            permissions::report();
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            diagnostics::report();
            match models::installed() {
                Ok(true) => println!("whisper-small: installed"),
                Ok(false) => println!("whisper-small: missing (run voxital pull whisper-small)"),
                Err(error) => println!("Model cache: {error:#}"),
            }
            match audio::mic_names() {
                Ok(names) if names.is_empty() => println!("Microphones: none detected"),
                Ok(names) => {
                    for (index, name) in names.iter().enumerate() {
                        println!("Microphone {}: {name}", index + 1);
                    }
                }
                Err(error) => println!("Microphones: {error:#}"),
            }
            Ok(())
        }
        Command::Setup => setup::run().map(|_| ()),
        Command::Models {
            command: Models::List,
        } => models::list(),
        Command::Models {
            command: Models::Remove { model },
        } => models::remove(&model),
        Command::Pull { model } => models::pull(&model),
        Command::Listen(options) if options.list_mics => audio::list_mics(),
        Command::Listen(options) => listen(options),
        Command::Start => service_command(ServiceAction::Start),
        Command::Stop => service_command(ServiceAction::Stop),
        Command::Status => service_command(ServiceAction::Status),
        Command::Transcribe { audio: path } => {
            let model = models::require()?;
            transcribe(&model, &audio::wav(&path)?)
        }
    }
}

fn listen(options: Listen) -> Result<()> {
    let explicit_mode = if options.manual {
        Some(None)
    } else if options.push_to_talk || options.hold_key.is_some() {
        Some(Some(options.hold_key.unwrap_or_default()))
    } else if options.start_key.is_some() || options.stop_key.is_some() {
        Some(None)
    } else {
        None
    };
    let settings = match setup::Settings::load()? {
        Some(settings) => settings,
        None if explicit_mode.is_none()
            && options.mic.is_none()
            && options.sound.is_none()
            && setup::interactive() =>
        {
            let Some(settings) = setup::run()? else {
                return Ok(());
            };
            settings
        }
        None => setup::Settings::default(),
    };
    let mic = options.mic.or(settings.mic);
    let sound = options.sound.unwrap_or(settings.sound);
    let model = models::require()?;
    let hold = explicit_mode.unwrap_or(settings.hold);
    #[cfg(target_os = "macos")]
    permissions::preflight(hold.is_some(), io::stdout().is_terminal())?;
    if let Some(hold) = hold {
        return push_to_talk::listen(hold, mic, &model, sound);
    }
    let start_key = options.start_key.or(settings.start);
    let stop_key = options
        .stop_key
        .or(settings.stop)
        .unwrap_or("Enter".parse()?);
    ensure!(
        io::stdin().is_terminal(),
        "listen requires an interactive terminal"
    );
    ensure!(
        start_key.as_ref() != Some(&stop_key),
        "Choose different start and stop shortcuts"
    );
    let raw = RawMode::enable()?;
    if let Some(start_key) = &start_key {
        write!(io::stderr(), "Press {start_key} to start recording.\r\n")?;
        loop {
            match keyboard::poll(start_key)? {
                Action::Match => break,
                Action::Cancel => return Ok(()),
                Action::Continue => {}
            }
        }
    }

    let mut cancelled = false;
    let clip = audio::record(
        mic,
        || sound.play(true),
        |errors, meter| {
            write!(io::stderr(), "Recording. Press {} to stop.\r\n", stop_key)?;
            loop {
                meter();
                if let Ok(error) = errors.try_recv() {
                    return Err(error).context("Microphone stream failed");
                }
                match keyboard::poll(&stop_key)? {
                    Action::Match => return Ok(()),
                    Action::Cancel => {
                        cancelled = true;
                        return Ok(());
                    }
                    Action::Continue => {}
                }
            }
        },
    );
    drop(raw);
    if cancelled {
        return Ok(());
    }
    let clip = clip.context(if cfg!(target_os = "macos") {
        "Check your input device and allow microphone access for your terminal in System Settings > Privacy & Security > Microphone"
    } else if cfg!(target_os = "windows") {
        "Check your input device and allow microphone access in Settings > Privacy & security > Microphone"
    } else {
        "Check your input device and audio permissions"
    })?;
    sound.play(false);
    transcribe(&model, &clip)
}

fn transcribe(model: &Path, samples: &[f32]) -> Result<()> {
    let text = inference::transcribe(model, samples)?;
    if !text.is_empty() {
        writeln!(io::stdout().lock(), "{text}").context("Cannot write transcript")?;
    }
    Ok(())
}

enum ServiceAction {
    Start,
    Stop,
    Status,
}

fn service_command(action: ServiceAction) -> Result<()> {
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    {
        match action {
            ServiceAction::Start => service::start(),
            ServiceAction::Stop => service::stop(),
            ServiceAction::Status => service::status(),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = action;
        anyhow::bail!("Background service management is not supported on this operating system")
    }
}

#[cfg(target_os = "macos")]
fn play_cue(sound: &str) {
    use std::process::{Command, Stdio};

    let _ = Command::new("/usr/bin/afplay")
        .arg(format!("/System/Library/Sounds/{sound}.aiff"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
