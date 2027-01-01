//! Opens pictures in aqiv, the default image viewer, as a window of its own.
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const VIEWER: &str = "aqiv";

/// The user's own copy first, then the app library's, then the system's.
fn program() -> Option<PathBuf> {
    let own = std::env::home_dir().map(|home| home.join(".local/bin"));
    own.into_iter()
        .chain([crate::library::bin_directory(), "/usr/bin".into()])
        .map(|dir| dir.join(VIEWER))
        .find(|path| path.is_file())
}

pub(super) fn open(picture: &Path) -> Result<(), String> {
    if !std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty()) {
        return Err("Open pictures from an ANGI Wayland session.".into());
    }
    let program = program().ok_or("The image viewer is not installed.")?;
    let mut child = Command::new(program)
        .arg(picture)
        .stdin(Stdio::null())
        .spawn()
        .map_err(|error| format!("Could not open the image viewer. {error}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
