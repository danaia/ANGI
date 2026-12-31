//! Read and apply the settings Action mode may change, through the same paths the Settings window uses.
use super::{DESKTOP, ITEMS, PANELS, Settings, TOP_BAR};
use crate::{AppWindow, AppearanceSettings, MouseSettings, NightLight, Theme, appearance};
use serde_json::{Value, json};
use slint::ComponentHandle;

const TOP_BAR_KEYS: [(&str, &str); 2] = [("light", "top-bar-light-color"), ("dark", "top-bar-dark-color")];

/// The current settings. `volume` is missing without a sound output.
pub(in crate::local_chat) fn read(ui: &AppWindow, volume: Option<i32>) -> Result<Settings, String> {
    let (night, mouse) = (ui.global::<NightLight>(), ui.global::<MouseSettings>());
    let mut now = Settings::new();
    let mut set = |key: &str, value: Value| now.insert(key.into(), value);
    set("theme", if ui.global::<Theme>().get_dark() { "dark" } else { "light" }.into());
    set("night-light", night.get_enabled().into());
    set("night-warmth", (night.get_warmth().round() as i64).into());
    set("mouse-speed", (mouse.get_speed().round() as i64).into());
    set("mouse-scroll", (mouse.get_scroll_speed().round() as i64).into());
    set("mouse-natural", mouse.get_natural().into());
    set("mouse-left", mouse.get_left_handed().into());
    if let Some(volume) = volume {
        set("volume", volume.into());
    }
    let style = appearance::overrides()
        .map_err(|error| format!("I can't read this account's style file, so I changed nothing ({error})."))?;
    for place in PANELS.iter().map(|panel| panel.0).chain([DESKTOP]) {
        if let Some(color) = style.get("panel-colors").and_then(|colors| colors.get(place)) {
            set(&format!("color/{place}"), color.clone());
        }
    }
    for item in ITEMS.map(|item| item.0) {
        if style.get("hidden-items").and_then(|items| items.get(item)) == Some(&Value::Bool(true)) {
            set(&format!("hidden/{item}"), true.into());
        }
    }
    let bar: Settings = TOP_BAR_KEYS
        .iter()
        .filter_map(|(theme, key)| Some((theme.to_string(), style.get(*key).filter(|color| !color.is_null())?.clone())))
        .collect();
    if !bar.is_empty() {
        set(&format!("color/{TOP_BAR}"), bar.into());
    }
    Ok(now)
}

/// Apply `changes`. The style file, the only part that can fail here, goes first.
pub(in crate::local_chat) fn apply(ui: &AppWindow, changes: &Settings) -> Result<(), String> {
    let mut style = Settings::new();
    let (mut panels, mut hidden) = (Settings::new(), Settings::new());
    for (key, value) in changes {
        if let Some(item) = key.strip_prefix("hidden/") {
            hidden.insert(item.into(), value.clone());
        }
        match key.strip_prefix("color/") {
            Some(TOP_BAR) => {
                for (theme, key) in TOP_BAR_KEYS {
                    style.insert(key.into(), value.get(theme).cloned().unwrap_or(Value::Null));
                }
            }
            Some(place) => {
                panels.insert(place.into(), value.clone());
            }
            None => {}
        }
    }
    if !panels.is_empty() {
        style.insert("panel-colors".into(), json!(panels));
    }
    if !hidden.is_empty() {
        style.insert("hidden-items".into(), json!(hidden));
    }
    if !style.is_empty() {
        appearance::edit_overrides(&style).map_err(|error| format!("I couldn't save the new look: {error}."))?;
    }

    let (theme, night, mouse) = (ui.global::<Theme>(), ui.global::<NightLight>(), ui.global::<MouseSettings>());
    let (mut look, mut pointer) = (false, false);
    for (key, value) in changes {
        let (on, number) = (value.as_bool(), value.as_i64().map(|number| number as f32));
        match (key.as_str(), on, number) {
            ("theme", ..) => theme.set_dark(value != "light"),
            ("night-light", Some(on), _) => night.set_enabled(on),
            ("night-warmth", _, Some(warmth)) => night.set_warmth(warmth),
            ("mouse-speed", _, Some(speed)) => mouse.set_speed(speed),
            ("mouse-scroll", _, Some(speed)) => mouse.set_scroll_speed(speed),
            ("mouse-natural", Some(on), _) => mouse.set_natural(on),
            ("mouse-left", Some(on), _) => mouse.set_left_handed(on),
            ("volume", _, Some(percent)) => crate::sound::set_level(percent as i32),
            _ => continue,
        }
        look |= key == "theme" || key.starts_with("night-");
        pointer |= key.starts_with("mouse-");
    }
    if look {
        ui.global::<AppearanceSettings>().invoke_changed();
    }
    if pointer {
        mouse.invoke_changed();
    }
    Ok(())
}
