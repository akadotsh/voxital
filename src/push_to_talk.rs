#[cfg(target_os = "macos")]
#[path = "push_to_talk/macos.rs"]
mod macos;

#[derive(Clone, Copy, Debug, Default, clap::ValueEnum)]
pub enum HoldKey {
    #[default]
    RightCommand,
    LeftCommand,
    RightOption,
    LeftOption,
    RightControl,
    LeftControl,
    RightShift,
    LeftShift,
}

#[cfg(target_os = "macos")]
pub use macos::listen;

#[cfg(not(target_os = "macos"))]
pub fn listen(
    _: HoldKey,
    _: Option<usize>,
    _: &std::path::Path,
    _: crate::setup::Sound,
) -> anyhow::Result<()> {
    anyhow::bail!("Push-to-talk is currently available on macOS")
}
