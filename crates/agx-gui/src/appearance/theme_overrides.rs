//! Reload the account's optional Pebble Line desktop tokens without rebuilding the UI.
use crate::{AppWindow, Theme};
use serde::Deserialize;
use slint::{Color, ComponentHandle};
use std::{
    fs,
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::Duration,
};

const FILE: &str = "pebble-overrides.json";
const MAX_BYTES: u64 = 4096;
const POLL: Duration = Duration::from_millis(500);

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Overrides {
    memory_badge_padding_left: Option<u8>,
    memory_badge_padding_right: Option<u8>,
    top_bar_opacity: Option<u8>,
    top_bar_light_color: Option<String>,
    top_bar_dark_color: Option<String>,
}

#[derive(Debug, Default)]
struct Tokens {
    left: Option<u8>,
    right: Option<u8>,
    opacity: Option<u8>,
    light: Option<u32>,
    dark: Option<u32>,
}

fn bounded(value: Option<u8>, max: u8, name: &str) -> io::Result<Option<u8>> {
    if value.is_some_and(|value| value > max) {
        return Err(io::Error::other(format!(
            "{name} must be between 0 and {max}"
        )));
    }
    Ok(value)
}

fn color(value: Option<String>, name: &str) -> io::Result<Option<u32>> {
    value
        .map(|value| {
            value
                .strip_prefix('#')
                .filter(|digits| {
                    digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
                .and_then(|digits| u32::from_str_radix(digits, 16).ok())
                .ok_or_else(|| io::Error::other(format!("{name} must be a #RRGGBB color")))
        })
        .transpose()
}

impl Tokens {
    fn parse(bytes: &[u8]) -> io::Result<Self> {
        let values: Overrides = serde_json::from_slice(bytes)?;
        Ok(Self {
            left: bounded(
                values.memory_badge_padding_left,
                24,
                "memory-badge-padding-left",
            )?,
            right: bounded(
                values.memory_badge_padding_right,
                24,
                "memory-badge-padding-right",
            )?,
            opacity: bounded(values.top_bar_opacity, 100, "top-bar-opacity")?,
            light: color(values.top_bar_light_color, "top-bar-light-color")?,
            dark: color(values.top_bar_dark_color, "top-bar-dark-color")?,
        })
    }

    fn apply(self, ui: &AppWindow) {
        let theme = ui.global::<Theme>();
        let padding = theme.get_badge_padding();
        theme.set_memory_badge_padding_left(self.left.map_or(padding, f32::from));
        theme.set_memory_badge_padding_right(self.right.map_or(padding, f32::from));
        theme.set_top_bar_opacity(self.opacity.map_or_else(
            || theme.get_top_bar_default_opacity(),
            |percent| f32::from(percent) / 100.0,
        ));
        let swatch =
            |rgb: Option<u32>| Color::from_argb_encoded(rgb.map_or(0, |rgb| 0xff00_0000 | rgb));
        theme.set_top_bar_light_override(swatch(self.light));
        theme.set_top_bar_dark_override(swatch(self.dark));
    }
}

fn read(path: &Path) -> io::Result<Tokens> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("expected a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("file exceeds 4 KiB"));
    }
    Tokens::parse(&bytes)
}

/// Keep the returned sender alive for the lifetime of the desktop.
pub(crate) fn watch(ui: &AppWindow) -> Option<Sender<()>> {
    let path = crate::settings::config_file(FILE)?;
    let weak = ui.as_weak();
    let (stop, stopped) = mpsc::channel();
    std::thread::spawn(move || {
        let mut previous = None;
        loop {
            let current = fs::symlink_metadata(&path).map(|file| {
                (
                    file.dev(),
                    file.ino(),
                    file.len(),
                    file.mtime(),
                    file.mtime_nsec(),
                    file.ctime(),
                    file.ctime_nsec(),
                )
            });
            let signature = current.as_ref().copied().map_err(io::Error::kind);
            if previous.as_ref() != Some(&signature) {
                previous = Some(signature);
                let loaded = match current {
                    Ok(_) => read(&path),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Tokens::default()),
                    Err(error) => Err(error),
                };
                match loaded {
                    Ok(tokens) => {
                        if weak
                            .upgrade_in_event_loop(move |ui| tokens.apply(&ui))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(error) => eprintln!("agx-gui: {FILE}: {error}"),
                }
            }
            if stopped.recv_timeout(POLL) != Err(RecvTimeoutError::Timeout) {
                break;
            }
        }
    });
    Some(stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_accept_partial_values_and_clear_with_an_empty_object() {
        let tokens =
            Tokens::parse(br##"{"memory-badge-padding-right":0,"top-bar-dark-color":"#182030"}"##)
                .unwrap();
        assert_eq!(tokens.right, Some(0));
        assert_eq!(tokens.dark, Some(0x182030));
        assert_eq!(tokens.left, None);
        assert_eq!(Tokens::parse(b"{}").unwrap().right, None);
    }

    #[test]
    fn rejected_overrides_cannot_partially_apply() {
        for invalid in [
            br#"{"memory-badge-padding-right":25,"top-bar-opacity":80}"#.as_slice(),
            br#"{"top-bar-opacity":101}"#,
            br##"{"top-bar-light-color":"#ffffffaa"}"##,
            br#"{"unknown":0}"#,
            br#"{"memory-badge-padding-left":-1}"#,
        ] {
            assert!(Tokens::parse(invalid).is_err());
        }
    }
}
