use super::Device;
use crate::{AppWindow, KeyBindings, settings};
use slint::{ComponentHandle, SharedString, VecModel};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

const RUNTIME: &str = "/usr/local/libexec/angi-voxtype/keyboard.py";
const OPTIONS: [(&str, &str); 6] = [
    ("off", "Off"),
    ("home", "Home"),
    ("end", "End"),
    ("insert", "Insert"),
    ("page-up", "Page Up"),
    ("page-down", "Page Down"),
];

fn preference() -> Option<PathBuf> {
    // The physical keyboard and Voxtype are shared with the account's remote desktop.
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".config/agx/voxtype-key.conf"))
        .filter(|_| Path::new(RUNTIME).is_file())
}

fn chosen_key(path: &Path) -> i32 {
    let saved = std::fs::read_to_string(path).unwrap_or_default();
    OPTIONS
        .iter()
        .position(|(id, _)| *id == saved.trim())
        .unwrap_or(1) as i32
}

pub(super) fn install(ui: &AppWindow) {
    let view = ui.global::<KeyBindings>();
    let Some(path) = preference() else { return };
    view.set_dictation_available(true);
    view.set_dictation_options(
        Rc::new(VecModel::from(
            OPTIONS.map(|(_, label)| SharedString::from(label)).to_vec(),
        ))
        .into(),
    );
    view.set_dictation_key(chosen_key(&path));
    let weak = ui.as_weak();
    view.on_set_dictation_key(move |index| {
        let Some(ui) = weak.upgrade() else { return };
        let Some((id, _)) = OPTIONS.get(index as usize) else {
            return;
        };
        let view = ui.global::<KeyBindings>();
        match settings::write_private(&path, &format!("{id}\n")) {
            Ok(()) => {
                view.set_dictation_key(index);
                view.set_dictation_error("".into());
            }
            Err(error) => {
                eprintln!("agx-gui: save Voxtype key: {error}");
                view.set_dictation_error("Could not save the dictation key.".into());
            }
        }
    });
}

pub(super) fn filter(view: &KeyBindings<'_>, device: Device, query: &str) {
    if let Some(path) = preference() {
        view.set_dictation_key(chosen_key(&path));
    }
    let selected = OPTIONS
        .get(view.get_dictation_key() as usize)
        .map_or("", |(_, label)| *label);
    let searchable = format!("voxtype dictation hold to record {selected}").to_lowercase();
    view.set_dictation_visible(
        view.get_dictation_available()
            && device == Device::Keyboard
            && query
                .split_whitespace()
                .all(|word| searchable.contains(word)),
    );
}
