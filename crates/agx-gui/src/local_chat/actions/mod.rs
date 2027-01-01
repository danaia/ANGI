//! Action mode: the changes a local model may ask for. The model only picks from `tools()`; this module checks
//! every value, words the result, and leaves the applying to `desktop.rs` and the undo record to `journal.rs`.
//! There is deliberately no command, file or source access here.
mod colors;
pub(super) mod desktop;
pub(super) mod journal;
#[cfg(test)]
mod tests;

use serde_json::{Map, Value, json};

/// Setting name to value. A missing or null value means the shipped one.
pub(super) type Settings = Map<String, Value>;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Call {
    pub name: String,
    pub arguments: String,
}

/// The name the model uses, the name people see, and the window's place in `wm::Kind::ALL`.
/// Agent Angi, Files, Web and Terminal draw their own backgrounds, so a color would not show there.
const PANELS: [(&str, &str, usize); 9] = [
    ("overview", "ANGI overview", 0),
    ("cpu_and_safety", "CPU & Safety", 1),
    ("memory_and_storage", "Memory and storage", 2),
    ("network", "Network", 3),
    ("hardware", "Hardware", 4),
    ("services", "Services", 5),
    ("system", "System", 6),
    ("settings", "Settings", 9),
    ("local_chat", "Local Chat", 12),
];
const DESKTOP: &str = "desktop_background";
const TOP_BAR: &str = "top_bar";
const ALL_PANELS: &str = "all_panels";
/// Offered to the model only so that it names them instead of guessing a neighbour; always refused.
const FIXED: [(&str, &str); 4] =
    [("files", "Files"), ("terminal", "Terminal"), ("web_browser", "the browser"), ("agent_angi", "Agent Angi")];

/// Parts of the desktop that can be hidden: the model's name, what people see, what tells it apart, and the
/// words of which a request must use one. The
/// names are those of the `hidden-items` style override. Only things that are not needed to work the desktop.
const ITEMS: [(&str, &str, &str, &[&str]); 8] = [
    ("angi_logo", "the ANGI logo on the ANGI panel", "the logo picture",
        &["logo", "logos", "picture", "image", "mark", "brand"]),
    ("device_details", "the device details on the ANGI panel", "host, board, kernel, uptime and address rows",
        &["host", "hostname", "board", "kernel", "uptime", "details", "info", "information", "device", "address"]),
    ("storage_legend", "the file size legend on the ANGI panel", "the file size key under the storage map",
        &["legend", "size", "sizes", "key"]),
    ("cpu_badge", "the CPU badge in the top bar", "CPU percent in the top bar",
        &["cpu", "processor"]),
    ("memory_badge", "the memory badge in the top bar", "memory percent in the top bar",
        &["memory", "ram"]),
    ("address_badge", "the network address in the top bar", "IP address in the top bar",
        &["ip", "address", "network"]),
    ("date", "the date in the top bar", "the date beside the clock",
        &["date", "day"]),
    ("shortcut_hints", "the shortcut hints at the bottom", "the line of keyboard shortcuts",
        &["shortcut", "shortcuts", "hint", "hints", "keyboard", "keys", "help"]),
];

const CANNOT_HIDE: &str = "I can't hide or show that one, so nothing was changed. Agent Angi may be able to.";

const ABOUT: &str = "You control the desktop settings of ANGI, an operating system. Turn the person's request into tool \
calls; you never answer in words.
- Call one tool for each change asked for, and nothing extra.
- A bare follow-up such as \"make it green instead\" is about the last thing changed.
- Use undo when the person wants a change taken back, and color \"default\" to return one place to its normal color.
- \"Brighter\", \"warmer\", \"louder\", \"faster\" and similar are relative: work out the new number from the current settings.
- Only backgrounds have a color. Hide or remove means show_or_hide with visible false, but only for its \
listed items. Text, fonts, sizes, icons, windows, files, apps, networks, passwords and power cannot be changed here.
- Call not_possible, alone, for those (kind change), and for questions and conversation (kind question). A wrong change is worse than none: never \
pick a tool that only roughly fits, and never change something the person did not mention.
Examples:
\"services window light orange\" -> set_color place services, color light orange
\"it is a bit quiet\" with volume 40 -> set_volume percent 55
\"slow the pointer down\" with pointer speed 0 -> set_mouse pointer_speed -30
\"get rid of the date up there\" -> show_or_hide item date, visible false
\"put that back\" -> undo which last
\"make the icons larger\" -> not_possible kind change
\"remove the close buttons\" -> not_possible kind change
\"shut the services window\" -> not_possible kind change
\"erase my downloads\" -> not_possible kind change
\"why is the top bar grey?\" -> not_possible kind question";

pub(super) fn about() -> &'static str {
    ABOUT
}

pub(super) const HELP: &str = "In Action mode I can change panel, top bar and desktop colors, hide or show parts such \
as the logo and the top bar badges, and change the theme, night light, volume and mouse.";

pub(super) fn tools() -> Value {
    let places: Vec<&str> = PANELS
        .iter()
        .map(|panel| panel.0)
        .chain([ALL_PANELS, DESKTOP, TOP_BAR])
        .chain(FIXED.iter().map(|place| place.0))
        .collect();
    let tool = |name: &str, description: &str, properties: Value, required: Value| {
        json!({"type": "function", "function": {"name": name, "description": description, "parameters":
            {"type": "object", "properties": properties, "required": required, "additionalProperties": false}}})
    };
    let number = |low: i32, high: i32, text: &str| json!({"type": "integer", "minimum": low, "maximum": high, "description": text});
    let switch = |text: &str| json!({"type": "boolean", "description": text});
    json!([
        tool("set_color", "Change the background color of a panel, the top bar or the desktop.", json!({
            "place": {"type": "string", "enum": places, "description": "all_panels means every panel at once"},
            "color": {"type": "string", "description": "The color exactly as the person said it, with light or dark if they said so; a #RRGGBB code; or default"},
        }), json!(["place", "color"])),
        tool("show_or_hide", "Hide (remove) or show one part of the desktop.", json!({
            "item": {"type": "string", "enum": ITEMS.map(|item| item.0), "description":
                ITEMS.map(|item| format!("{}: {}", item.0, item.2)).join("; ")},
            "visible": switch("false hides it, true shows it again"),
        }), json!(["item", "visible"])),
        tool("set_theme", "Switch the whole desktop between the light and dark theme.", json!({
            "theme": {"type": "string", "enum": ["light", "dark"]},
        }), json!(["theme"])),
        tool("set_night_light", "Turn night light, the warm screen filter, on or off, or change its warmth.", json!({
            "on": switch("Whether night light is on"),
            "warmth": number(0, 100, "0 is the gentlest, 100 the deepest. Leave out to keep it."),
        }), json!(["on"])),
        tool("set_volume", "Set the sound output volume. 0 is silent.", json!({
            "percent": number(0, 100, "The new volume"),
        }), json!(["percent"])),
        tool("set_mouse", "Change mouse settings. Give only the ones to change.", json!({
            "pointer_speed": number(-100, 100, "0 is normal"),
            "scroll_speed": number(25, 300, "Percent; 100 is normal"),
            "natural_scrolling": switch("Content follows the fingers"),
            "left_handed": switch("Swap the left and right buttons"),
        }), json!([])),
        tool("undo", "Take back earlier changes: last is the usual choice, all only when the person says all or everything.", json!({
            "which": {"type": "string", "enum": ["last", "all"]},
        }), json!(["which"])),
        tool("not_possible", "For questions, conversation, and changes no other tool covers.", json!({
            "kind": {"type": "string", "enum": ["change", "question"], "description": "question also covers conversation"},
        }), json!(["kind"])),
    ])
}

/// The newest request as the model sees it, with what relative wishes start from.
pub(super) fn with_state(request: &str, now: &Settings) -> String {
    let shown = |key: &str| now.get(key).map_or("unknown".into(), Value::to_string);
    format!(
        "Current settings: theme {}, night light on {}, night light warmth {}, volume {}, pointer speed {}, scroll \
         speed {}, natural scrolling {}, left handed {}.\nRequest: {request}",
        shown("theme"), shown("night-light"), shown("night-warmth"), shown("volume"), shown("mouse-speed"),
        shown("mouse-scroll"), shown("mouse-natural"), shown("mouse-left"),
    )
}

/// "undo" needs no model.
pub(super) fn plain_undo(request: &str) -> Option<bool> {
    let words: String = request.to_lowercase().chars().filter(|c| c.is_alphabetic() || *c == ' ').collect();
    match words.trim().trim_end_matches(" please") {
        "undo" | "undo it" | "undo that" | "undo this" | "undo last" | "undo last change" | "undo the last change"
        | "revert" | "revert it" | "revert that" | "revert the last change" => Some(false),
        "undo all" | "undo everything" | "undo all changes" | "undo all my changes" | "revert all"
        | "revert everything" | "revert all changes" => Some(true),
        _ => None,
    }
}

/// Catch what small models get wrong however they are asked, using the person's own words.
/// The error says whether Agent Angi could take the request over.
pub(super) fn check(request: &str, calls: &mut [Call]) -> Result<(), (String, bool)> {
    let request = request.to_lowercase();
    let words: Vec<&str> = request.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
    let says = |any: &[&str]| words.iter().any(|word| any.contains(word));
    for call in calls.iter_mut().filter(|call| call.name == "undo") {
        if !says(&["all", "everything", "every", "both", "changes"]) {
            call.arguments = r#"{"which":"last"}"#.into();
        }
    }
    if calls.iter().any(|call| call.name == "set_color") && says(&["text", "font", "fonts", "letters", "icon", "icons"]) {
        return Err(("I can only change background colors, not text or icons, so I changed nothing.".into(), true));
    }
    // Models like to repeat their last answer or hide something at random, so the request has to refer to the item.
    let refers = |item: &str| {
        let named = ITEMS.iter().find(|known| known.0 == item).is_some_and(|known| says(known.3));
        named || says(&["it", "that", "this", "them", "again", "back", "both"])
    };
    let unrelated = |call: &Call| {
        call.name == "show_or_hide"
            && serde_json::from_str::<Settings>(&call.arguments)
                .is_ok_and(|values| !values.get("item").and_then(Value::as_str).is_some_and(refers))
    };
    if calls.iter().any(unrelated) {
        return Err(if says(&["hide", "remove", "rid", "show", "take", "delete", "lose", "without", "off", "away"]) {
            (CANNOT_HIDE.into(), true)
        } else {
            (format!("I wasn't sure what you meant, so I changed nothing. {HELP}"), false)
        });
    }
    // A request nothing fits can come back as one of everything.
    let mut kinds: Vec<&str> = calls.iter().map(|call| call.name.as_str()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let joined = request.matches([',', ';', '.', '+', '&']).count()
        + words.iter().filter(|word| ["and", "then", "also", "with", "plus"].contains(word)).count();
    if kinds.len() > 2.max(joined + 1) {
        return Err((format!("I wasn't sure what you meant, so I changed nothing. {HELP}"), true));
    }
    Ok(())
}

#[derive(Debug, Default)]
pub(super) struct Plan {
    /// Only the settings that really change.
    pub changes: Settings,
    pub done: Vec<String>,
    pub refused: Vec<String>,
    /// Something was refused that Agent Angi could do by changing ANGI itself.
    pub handoff: bool,
    /// `Some(true)` is every change.
    pub undo: Option<bool>,
}

/// Check the model's calls against the current settings. Nothing is applied here.
pub(super) fn plan(calls: &[Call], now: &Settings) -> Plan {
    let mut plan = Plan::default();
    let mut next = now.clone();
    for call in calls {
        let values = serde_json::from_str::<Settings>(&call.arguments).unwrap_or_default();
        match one(&call.name, &values, &next) {
            Ok(Step::Undo(all)) => plan.undo = Some(all),
            Ok(Step::Change(changes, text)) => {
                let same = changes.iter().all(|(key, value)| next.get(key).unwrap_or(&Value::Null) == value);
                next.extend(changes.clone());
                plan.changes.extend(changes);
                plan.done.push(if same { format!("{text} It already was.") } else { text });
            }
            Err(reason) => {
                plan.handoff |= match call.name.as_str() {
                    "not_possible" => values.get("kind").and_then(Value::as_str) != Some("question"),
                    "set_color" => values.get("place").is_some_and(|place| FIXED.iter().any(|fixed| place == fixed.0)),
                    "show_or_hide" => !values.get("item").is_some_and(|item| ITEMS.iter().any(|known| item == known.0)),
                    _ => false,
                };
                if !plan.refused.contains(&reason) {
                    plan.refused.push(reason);
                }
            }
        }
    }
    plan.changes.retain(|key, value| now.get(key).unwrap_or(&Value::Null) != value);
    plan
}

enum Step {
    Change(Settings, String),
    Undo(bool),
}

fn one(name: &str, values: &Settings, now: &Settings) -> Result<Step, String> {
    let unclear = || "I couldn't work out that change. Try saying it another way.".to_string();
    let number = |key: &str, low: i64, high: i64| -> Result<Option<i64>, String> {
        match values.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value.as_i64().filter(|value| (low..=high).contains(value)).map(Some).ok_or_else(unclear),
        }
    };
    let switch = |key: &str| values.get(key).and_then(Value::as_bool);
    let text = |key: &str| values.get(key).and_then(Value::as_str).ok_or_else(unclear);
    let mut changes = Settings::new();
    let said = match name {
        "set_color" => {
            let place = text("place")?;
            let dark = now.get("theme").and_then(Value::as_str) != Some("light");
            let shades = colors::parse(text("color")?, dark)?;
            let value = shades.as_ref().map_or(Value::Null, colors::Shades::value);
            let mut paint = |id: &str| changes.insert(format!("color/{id}"), value.clone());
            let label = if place == ALL_PANELS {
                PANELS.iter().for_each(|panel| {
                    paint(panel.0);
                });
                "every panel".to_string()
            } else {
                let label = label(place).ok_or_else(|| {
                    let fixed = FIXED.iter().find(|fixed| fixed.0 == place).map_or("that place", |fixed| fixed.1);
                    format!("I can't recolor {fixed} yet.")
                })?;
                paint(place);
                label
            };
            match shades {
                Some(shades) => format!("Changed {label} to {}.", shades.name),
                None => format!("Changed {label} back to its normal color."),
            }
        }
        "show_or_hide" => {
            let item = text("item")?;
            let item = ITEMS
                .iter()
                .find(|known| known.0 == item)
                .ok_or(CANNOT_HIDE)?;
            let visible = switch("visible").ok_or_else(unclear)?;
            changes.insert(format!("hidden/{}", item.0), if visible { Value::Null } else { true.into() });
            if visible { format!("Showing {} again.", item.1) } else { format!("Hid {}.", item.1) }
        }
        "set_theme" => {
            let theme = Some(text("theme")?).filter(|theme| ["light", "dark"].contains(theme)).ok_or_else(unclear)?;
            changes.insert("theme".into(), theme.into());
            format!("Switched to the {theme} theme.")
        }
        "set_night_light" => {
            let on = switch("on").ok_or_else(unclear)?;
            changes.insert("night-light".into(), on.into());
            match number("warmth", 0, 100)?.filter(|_| on) {
                Some(warmth) => {
                    changes.insert("night-warmth".into(), warmth.into());
                    format!("Night light is on at {warmth}% warmth.")
                }
                None => format!("Night light is {}.", if on { "on" } else { "off" }),
            }
        }
        "set_volume" => {
            let percent = number("percent", 0, 100)?.ok_or_else(unclear)?;
            if !now.contains_key("volume") {
                return Err("I can't change the volume because no sound output is available.".into());
            }
            changes.insert("volume".into(), percent.into());
            format!("Set the volume to {percent}%.")
        }
        "set_mouse" => {
            let mut parts = Vec::new();
            if let Some(speed) = number("pointer_speed", -100, 100)? {
                changes.insert("mouse-speed".into(), speed.into());
                parts.push(format!("pointer speed {speed}"));
            }
            if let Some(speed) = number("scroll_speed", 25, 300)? {
                changes.insert("mouse-scroll".into(), speed.into());
                parts.push(format!("scroll speed {speed}%"));
            }
            for (argument, key, label) in [
                ("natural_scrolling", "mouse-natural", "natural scrolling"),
                ("left_handed", "mouse-left", "left-handed buttons"),
            ] {
                if let Some(on) = switch(argument) {
                    changes.insert(key.into(), on.into());
                    parts.push(format!("{label} {}", if on { "on" } else { "off" }));
                }
            }
            if parts.is_empty() {
                return Err(unclear());
            }
            format!("Changed the mouse: {}.", parts.join(", "))
        }
        "undo" => return Ok(Step::Undo(text("which")? == "all")),
        "not_possible" => {
            return Err(if values.get("kind").and_then(Value::as_str) == Some("question") {
                format!("I didn't change anything. For questions, switch to Chat. {HELP}")
            } else {
                "I can't make that change myself, so nothing was changed. Agent Angi may be able to, by changing \
                 ANGI itself."
                    .to_string()
            });
        }
        _ => return Err(unclear()),
    };
    Ok(Step::Change(changes, said))
}

fn label(place: &str) -> Option<String> {
    match place {
        DESKTOP => Some("the desktop background".into()),
        TOP_BAR => Some("the top bar".into()),
        _ => PANELS.iter().find(|panel| panel.0 == place).map(|panel| format!("the {} panel", panel.1)),
    }
}
