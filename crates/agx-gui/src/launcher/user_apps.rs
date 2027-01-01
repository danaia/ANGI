//! The person's own desktop apps, described by standard `.desktop` files in `~/.local/share/applications`.
//!
//! They are listed in the launcher beside installed catalogue apps and open as separate Wayland windows.
use super::{APP_ICON, APPS, Entry, Status, packages};
use crate::{App, AppWindow, keymap::Cmd};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// `AppIcon` kind for `Icon=camera` and its common variants.
const CAMERA_ICON: i32 = 18;
/// Larger files are not desktop entries.
const MAX_SIZE: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UserApp {
    name: String,
    comment: String,
    keywords: String,
    icon: String,
    exec: Vec<String>,
}

#[cfg(test)]
impl UserApp {
    pub(super) fn arguments(&self) -> &[String] {
        &self.exec
    }
}

/// Every app the launcher can open, sorted by name. Broken, hidden and terminal entries are left out.
pub(super) fn installed() -> Vec<UserApp> {
    std::env::home_dir().map(|home| scan(&home.join(".local/share/applications"))).unwrap_or_default()
}

pub(super) fn scan(directory: &Path) -> Vec<UserApp> {
    let mut apps: Vec<_> = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "desktop"))
        .filter(|path| path.metadata().is_ok_and(|data| data.is_file() && data.len() <= MAX_SIZE))
        .filter_map(|path| parse(&std::fs::read_to_string(path).ok()?))
        .filter(|app| Path::new(&app.exec[0]).is_file())
        .collect();
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps
}

pub(super) fn parse(text: &str) -> Option<UserApp> {
    let mut lines = text.lines().map(str::trim).skip_while(|line| *line != "[Desktop Entry]");
    lines.next()?;
    let fields: Vec<_> = lines
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect();
    let field = |name: &str| fields.iter().find(|(key, _)| *key == name).map_or("", |(_, value)| *value);
    let on = |name: &str| field(name) == "true";
    if field("Type") != "Application" || on("Hidden") || on("NoDisplay") || on("Terminal") {
        return None;
    }
    let exec = arguments(field("Exec"))?;
    // Absolute programs only, so the launcher never depends on the desktop's own PATH.
    if field("Name").is_empty() || !exec.first()?.starts_with('/') {
        return None;
    }
    Some(UserApp {
        name: field("Name").into(),
        comment: field("Comment").into(),
        keywords: field("Keywords").replace(';', " "),
        icon: field("Icon").into(),
        exec,
    })
}

/// Splits an `Exec` value into arguments. Nothing goes through a shell. File placeholders such as `%U`
/// are dropped because the launcher never passes files; an unfinished quote makes the entry invalid.
fn arguments(exec: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quoted = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            '\\' if quoted => word.get_or_insert_default().push(chars.next()?),
            ' ' | '\t' if !quoted => words.extend(word.take()),
            '%' if !quoted => match chars.next()? {
                '%' => word.get_or_insert_default().push('%'),
                _ => {}
            },
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    (!quoted).then_some(words)
}

pub(super) fn entry(index: usize, app: &UserApp) -> Entry {
    Entry {
        label: app.name.clone(),
        description: app.comment.clone(),
        hint: "Installed".into(),
        aliases: app.keywords.clone().into(),
        icon: if app.icon.starts_with("camera") { CAMERA_ICON } else { APP_ICON },
        section: APPS,
        running: false,
        command: Cmd::UserApp(index),
        status: Status { state: packages::INSTALLED, action: "Open".into(), ..Status::default() },
        badge: "",
        heading: String::new(),
    }
}

impl App {
    pub(crate) fn user_app_open(&mut self, ui: &AppWindow, index: usize) {
        let Some(app) = self.user_apps.get(index).cloned() else {
            return;
        };
        self.desk.goto(self.menu_workspace);
        let program = PathBuf::from(&app.exec[0]);
        let mut command = Command::new(&program);
        command.args(&app.exec[1..]);
        if let Some(home) = std::env::home_dir() {
            command.current_dir(home);
        }
        self.open_window(ui, &app.name, command);
    }
}
