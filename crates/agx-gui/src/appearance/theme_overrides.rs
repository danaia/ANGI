//! Reload the account's optional Pebble Line desktop tokens without rebuilding the UI.
use crate::{AppWindow, Theme, VisibleItems};
use serde::Deserialize;
use serde_json::{Map, Value};
use slint::{Color, ComponentHandle, ModelRc, VecModel};
use std::{
    collections::HashMap,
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
/// Names in `panel-colors`. The position is the window's `wm::Kind` index in `Theme.panel-*-colors`; empty
/// ones draw their own background, and the desktop itself comes after the last window.
const PLACES: [&str; 14] = [
    "overview", "cpu_and_safety", "memory_and_storage", "network", "hardware", "services", "system", "", "",
    "settings", "", "", "local_chat", "desktop_background",
];

/// Names in `hidden-items`, matching the properties of `VisibleItems` in ui/visible-items.slint.
const ITEMS: [&str; 8] = [
    "angi_logo", "device_details", "storage_legend", "cpu_badge", "memory_badge", "address_badge", "date",
    "shortcut_hints",
];

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Overrides {
    memory_badge_padding_left: Option<u8>,
    memory_badge_padding_right: Option<u8>,
    top_bar_opacity: Option<u8>,
    top_bar_light_color: Option<String>,
    top_bar_dark_color: Option<String>,
    panel_colors: HashMap<String, Option<PanelColor>>,
    hidden_items: HashMap<String, Option<bool>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PanelColor {
    light: String,
    dark: String,
}

#[derive(Debug, Default)]
struct Tokens {
    left: Option<u8>,
    right: Option<u8>,
    opacity: Option<u8>,
    light: Option<u32>,
    dark: Option<u32>,
    /// Light and dark, in `PLACES` order.
    panels: [[Option<u32>; 2]; PLACES.len()],
    /// In `ITEMS` order.
    hidden: [bool; ITEMS.len()],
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
        let mut panels = [[None; 2]; PLACES.len()];
        for (name, colors) in values.panel_colors {
            let place = PLACES
                .iter()
                .position(|place| !place.is_empty() && *place == name)
                .ok_or_else(|| io::Error::other(format!("panel-colors has no place named {name}")))?;
            if let Some(colors) = colors {
                panels[place] = [color(Some(colors.light), &name)?, color(Some(colors.dark), &name)?];
            }
        }
        let mut hidden = [false; ITEMS.len()];
        for (name, hide) in values.hidden_items {
            let item = ITEMS
                .iter()
                .position(|item| *item == name)
                .ok_or_else(|| io::Error::other(format!("hidden-items has nothing named {name}")))?;
            hidden[item] = hide.unwrap_or(false);
        }
        Ok(Self {
            hidden,
            panels,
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
        let list = |theme: usize| {
            ModelRc::new(VecModel::from(self.panels.map(|colors| swatch(colors[theme])).to_vec()))
        };
        theme.set_panel_light_colors(list(0));
        theme.set_panel_dark_colors(list(1));
        let items = ui.global::<VisibleItems>();
        let [logo, details, legend, cpu, memory, address, date, hints] = self.hidden.map(|hidden| !hidden);
        items.set_angi_logo(logo);
        items.set_device_details(details);
        items.set_storage_legend(legend);
        items.set_cpu_badge(cpu);
        items.set_memory_badge(memory);
        items.set_address_badge(address);
        items.set_date(date);
        items.set_shortcut_hints(hints);
    }
}

fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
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
    Ok(bytes)
}

fn read(path: &Path) -> io::Result<Tokens> {
    Tokens::parse(&read_bytes(path)?)
}

fn path() -> io::Result<std::path::PathBuf> {
    crate::settings::config_file(FILE).ok_or_else(|| io::Error::other("Home directory unavailable"))
}

/// The saved overrides, checked.
pub(crate) fn current() -> io::Result<Map<String, Value>> {
    let bytes = match read_bytes(&path()?) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        bytes => bytes?,
    };
    Tokens::parse(&bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Add `patch` to a copy of the overrides; null removes a key, and `panel-colors` and `hidden-items` merge
/// by name.
fn merged(mut values: Map<String, Value>, patch: &Map<String, Value>) -> Map<String, Value> {
    for (key, value) in patch {
        let value = match (key.as_str(), value) {
            ("panel-colors" | "hidden-items", Value::Object(entries)) => {
                let mut all = values.get(key).and_then(Value::as_object).cloned().unwrap_or_default();
                all.extend(entries.clone());
                all.retain(|_, entry| !entry.is_null());
                if all.is_empty() { Value::Null } else { all.into() }
            }
            _ => value.clone(),
        };
        values.insert(key.clone(), value);
    }
    values.retain(|_, value| !value.is_null());
    values
}

/// Save a change to the overrides, keeping every other key. `watch` applies it within its next poll.
pub(crate) fn edit(patch: &Map<String, Value>) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let path = path()?;
    fs::create_dir_all(path.parent().ok_or_else(|| io::Error::other("Missing settings directory"))?)?;
    // The same lock as Agent Angi's `agent desktop-style`; released when the file closes.
    let lock = fs::OpenOptions::new().append(true).create(true).open(path.with_extension("lock"))?;
    // SAFETY: the descriptor stays open for the call.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::other("another program is changing the style"));
    }
    let values = merged(current()?, patch);
    let text = serde_json::to_string_pretty(&values)?;
    if text.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("the style file would exceed 4 KiB"));
    }
    Tokens::parse(text.as_bytes())?;
    crate::settings::write_private(&path, &text)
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
            br##"{"panel-colors":{"terminal":{"light":"#ffffff","dark":"#000000"}}}"##,
            br##"{"panel-colors":{"":{"light":"#ffffff","dark":"#000000"}}}"##,
            br##"{"panel-colors":{"network":{"light":"#ffffff"}}}"##,
            br#"{"hidden-items":{"close_button":true}}"#,
        ] {
            assert!(Tokens::parse(invalid).is_err());
        }
    }

    #[test]
    fn panel_colors_merge_by_place_and_line_up_with_the_windows() {
        let patch = |text: &str| serde_json::from_str::<Map<String, Value>>(text).unwrap();
        let blue = patch(r##"{"panel-colors":{"memory_and_storage":{"light":"#ddeeff","dark":"#102040"}}}"##);
        let values = merged(patch(r#"{"top-bar-opacity":60}"#), &blue);
        let tokens = Tokens::parse(serde_json::to_string(&values).unwrap().as_bytes()).unwrap();
        assert_eq!(tokens.panels[crate::wm::Kind::Memory.index()], [Some(0xddeeff), Some(0x102040)]);
        assert_eq!(PLACES[crate::wm::Kind::Settings.index()], "settings");
        assert_eq!(PLACES[crate::wm::Kind::LocalChat.index()], "local_chat");
        assert_eq!(PLACES.len(), crate::wm::Kind::ALL.len() + 1);
        let both = merged(values, &patch(r##"{"panel-colors":{"network":{"light":"#ddeeff","dark":"#102040"}}}"##));
        assert_eq!(both["panel-colors"].as_object().unwrap().len(), 2);
        let reset = merged(both, &patch(r#"{"panel-colors":{"network":null,"memory_and_storage":null}}"#));
        assert_eq!(Value::Object(reset), serde_json::json!({"top-bar-opacity": 60}));
    }
}
