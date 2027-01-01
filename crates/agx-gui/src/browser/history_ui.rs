//! Connects the address bar's suggestions and the History view to the saved history.
use super::{
    Browser,
    bookmarks_ui::host,
    history::{self, DAY, History, Page, Recorder},
    suggest::{self, Row, Source},
};
use crate::{App, AppWindow, Web, WebHistoryRow, WebSuggestion, calendar::Clock};
use chrono::Datelike;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::time::Instant;

const MAX_LISTED: usize = 400;

#[derive(Default)]
pub(super) struct Visits {
    history: History,
    pub recorder: Recorder,
    /// The address bar's text without the ending ANGI added.
    typed: String,
    rows: Vec<Row>,
    query: String,
}

impl Visits {
    pub fn open() -> Self {
        let path = super::bookmarks::config_dir().map(|dir| dir.join("web-history.jsonl"));
        Self { history: History::open(path), ..Self::default() }
    }

    pub fn close_suggestions(&mut self, web: &Web<'_>) {
        self.rows.clear();
        web.set_suggestions(ModelRc::default());
        web.set_suggestion_index(-1);
    }
}

fn matches(page: &Page, words: &[String]) -> bool {
    let text = format!("{} {}", page.title, page.url).to_lowercase();
    words.iter().all(|word| text.contains(word.as_str()))
}

impl Browser {
    /// Saves the current page once the engine has settled on it.
    pub(super) fn record_visit(&mut self, web: &Web<'_>) {
        if let Some((url, typed)) = self.visits.recorder.poll(web.get_loading(), Instant::now()) {
            let title = web.get_title();
            let title = if title == "Web" { "" } else { title.as_str() };
            self.visits.history.visit(&url, title, typed, history::now());
        }
    }

    fn publish_suggestions(&mut self, web: &Web<'_>, selected: i32) {
        let rows: Vec<WebSuggestion> = self
            .visits
            .rows
            .iter()
            .map(|row| {
                let icon = (row.source != Source::Search).then(|| self.icons.get(&host(&row.url))).flatten();
                WebSuggestion {
                    kind: match row.source {
                        Source::Search => 0,
                        Source::Address => 1,
                        Source::History => 2,
                        Source::Bookmark => 3,
                    },
                    title: row.title.as_str().into(),
                    detail: if row.detail == row.title { "" } else { row.detail.as_str() }.into(),
                    has_icon: icon.is_some(),
                    icon: icon.unwrap_or_default(),
                }
            })
            .collect();
        web.set_suggestions(ModelRc::new(VecModel::from(rows)));
        web.set_suggestion_index(selected);
    }

    fn suggest(&mut self, web: &Web<'_>, complete: bool) {
        let links: Vec<(&str, &str)> = self.bookmarks.links().collect();
        let visits = &mut self.visits;
        let offer = suggest::offer(&visits.typed, complete, visits.history.pages(), &links, history::now());
        visits.rows = offer.rows;
        // `complete-from` tells the address bar which part to select, so the next key replaces it.
        web.set_complete_from(if offer.rest.is_empty() { -1 } else { visits.typed.len() as i32 });
        if !offer.rest.is_empty() {
            web.set_address(format!("{}{}", visits.typed, offer.rest).into());
        }
        let first = if visits.typed.trim().is_empty() || visits.rows.is_empty() { -1 } else { 0 };
        self.publish_suggestions(web, first);
    }

    /// The text in the address bar changed by typing, pasting or deleting.
    fn address_edited(&mut self, web: &Web<'_>, text: &str) {
        self.visits.history.refresh();
        let longer = text.len() > self.visits.typed.len() || !self.visits.typed.starts_with(text);
        self.visits.typed = text.into();
        self.suggest(web, longer);
    }
}

impl App {
    pub(super) fn address_edited(&mut self, ui: &AppWindow, text: &str) {
        self.browser.address_edited(&ui.global::<Web>(), text);
    }

    /// Up and Down walk the list and show each row's address; going past either end wraps around.
    pub(super) fn suggestion_move(&mut self, ui: &AppWindow, step: i32) {
        let web = ui.global::<Web>();
        if self.browser.visits.rows.is_empty() {
            self.browser.visits.typed.clear();
            self.browser.visits.history.refresh();
            self.browser.suggest(&web, false);
            return;
        }
        let count = self.browser.visits.rows.len() as i32;
        let next = match web.get_suggestion_index() {
            -1 if step < 0 => count - 1,
            index => (index + step).rem_euclid(count),
        };
        web.set_suggestion_index(next);
        web.set_address(self.browser.visits.rows[next as usize].fill.as_str().into());
    }

    fn suggestion_open(&mut self, ui: &AppWindow, url: &str) {
        self.browser.visits.recorder.entered();
        self.browser_navigate(ui, url);
    }

    pub(super) fn suggestion_pick(&mut self, ui: &AppWindow, index: i32) {
        let row = usize::try_from(index).ok().and_then(|index| self.browser.visits.rows.get(index));
        if let Some(url) = row.map(|row| row.url.clone()) {
            self.suggestion_open(ui, &url);
        }
    }

    /// Takes a page out of the history from the list. Bookmarks and searches stay.
    pub(super) fn suggestion_remove(&mut self, ui: &AppWindow, index: i32) -> bool {
        let web = ui.global::<Web>();
        let row = usize::try_from(index).ok().and_then(|index| self.browser.visits.rows.get(index));
        let Some(url) = row.filter(|row| row.source == Source::History).map(|row| row.url.clone()) else {
            return false;
        };
        self.history_remove(ui, &url);
        web.set_address(self.browser.visits.typed.as_str().into());
        self.browser.suggest(&web, false);
        true
    }

    /// Enter: the selected row if the text still shows it, otherwise whatever was typed.
    pub(super) fn address_accepted(&mut self, ui: &AppWindow, text: &str) {
        let web = ui.global::<Web>();
        let row = usize::try_from(web.get_suggestion_index())
            .ok()
            .and_then(|index| self.browser.visits.rows.get(index))
            .filter(|row| row.fill == text);
        let url = row.map(|row| row.url.clone()).or_else(|| suggest::destination(text).map(|(url, _)| url));
        // An address that cannot be opened goes through as typed, so the usual message explains it.
        self.suggestion_open(ui, url.as_deref().unwrap_or(text));
    }

    /// Esc closes the list first and keeps what was typed. Returns false when no list is open.
    pub(super) fn suggestions_dismiss(&mut self, ui: &AppWindow) -> bool {
        let web = ui.global::<Web>();
        if self.browser.visits.rows.is_empty() {
            return false;
        }
        web.set_address(self.browser.visits.typed.as_str().into());
        self.browser.visits.close_suggestions(&web);
        true
    }

    pub(super) fn history_toggle(&mut self, ui: &AppWindow) {
        let web = ui.global::<Web>();
        let open = !web.get_history_open();
        self.browser.focus_address(ui, false);
        if open {
            self.browser.visits.history.refresh();
            self.history_query(ui, "");
        }
        web.set_history_open(open);
    }

    pub(super) fn history_query(&mut self, ui: &AppWindow, query: &str) {
        self.browser.visits.query = query.into();
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(Into::into).collect();
        let history = &self.browser.visits.history;
        let mut pages: Vec<Page> = history.pages().filter(|page| matches(page, &words)).cloned().collect();
        pages.sort_by(|a, b| b.last.cmp(&a.last).then_with(|| a.url.cmp(&b.url)));
        pages.truncate(MAX_LISTED);
        let clock = Clock::load();
        let (today, yesterday) = (clock.at(history::now()), clock.at(history::now().saturating_sub(DAY)));
        let mut rows = Vec::new();
        let mut day = None;
        for page in pages {
            let Some(time) = clock.at(page.last) else { continue };
            if day != Some(time.date()) {
                day = Some(time.date());
                let name = match day {
                    day if day == today.map(|time| time.date()) => "Today".into(),
                    day if day == yesterday.map(|time| time.date()) => "Yesterday".into(),
                    _ => clock.day(time.date(), today.map_or(0, |today| today.year())),
                };
                rows.push(WebHistoryRow { heading: true, title: name.into(), ..Default::default() });
            }
            let icon = self.browser.icons.get(&host(&page.url));
            rows.push(WebHistoryRow {
                heading: false,
                title: if page.title.is_empty() { suggest::short(&page.url) } else { page.title.as_str() }.into(),
                detail: host(&page.url).into(),
                time: clock.time(time.time()).into(),
                url: page.url.as_str().into(),
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
            });
        }
        ui.global::<Web>().set_history(ModelRc::new(VecModel::from(rows)));
    }

    pub(super) fn history_open(&mut self, ui: &AppWindow, url: &str) {
        self.browser_navigate(ui, url);
    }

    pub(super) fn history_remove(&mut self, ui: &AppWindow, url: &str) {
        let result = self.browser.visits.history.remove(url);
        self.history_changed(ui, result);
    }

    pub(super) fn history_clear(&mut self, ui: &AppWindow) {
        let result = self.browser.visits.history.clear();
        self.history_changed(ui, result);
    }

    fn history_changed(&mut self, ui: &AppWindow, result: std::io::Result<()>) {
        let web = ui.global::<Web>();
        web.set_history_error(
            result.err().map(|error| format!("Could not save this change: {error}")).unwrap_or_default().into(),
        );
        if web.get_history_open() {
            let query = self.browser.visits.query.clone();
            self.history_query(ui, &query);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{keymap::{Cmd, Mods}, wm::Kind};
    use slint::{
        Model, PhysicalSize, Rgb8Pixel, SharedString,
        platform::{
            Key, Platform, PlatformError, WindowAdapter, WindowEvent,
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        },
    };
    use std::{cell::RefCell, rc::Rc, time::Duration};

    struct Headless(Rc<MinimalSoftwareWindow>);
    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.0.clone())
        }
    }

    fn settle() {
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
        }
    }

    fn press(ui: &AppWindow, text: impl Into<SharedString>) {
        let text = text.into();
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window().dispatch_event(WindowEvent::KeyReleased { text });
    }

    /// Writes what is on screen to `ANGI_WEB_SCREENSHOTS`, if set.
    fn picture(window: &MinimalSoftwareWindow, name: &str) {
        let Some(folder) = std::env::var_os("ANGI_WEB_SCREENSHOTS") else { return };
        std::thread::sleep(Duration::from_millis(130));
        settle();
        let size = window.size();
        let mut pixels = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, size.width as usize);
        });
        let mut bytes = format!("P6\n{} {}\n255\n", size.width, size.height).into_bytes();
        bytes.extend(pixels.iter().flat_map(|p| [p.r, p.g, p.b]));
        std::fs::write(std::path::PathBuf::from(folder).join(format!("{name}.ppm")), bytes).unwrap();
    }

    #[test]
    fn typing_completes_arrows_choose_escape_restores_and_history_lists_pages() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        let app = Rc::new(RefCell::new(App::new()));
        ui.set_wins(ModelRc::from(app.borrow().view.windows.clone()));
        ui.window().set_size(PhysicalSize::new(1280, 720));
        ui.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        let _timer = super::super::install(&ui, &app);
        let web = ui.global::<Web>();
        {
            let mut app = app.borrow_mut();
            app.resized(&ui, 1280.0, 720.0);
            // No engine and nothing from the real account.
            app.browser = Browser { attempted: true, ..Browser::default() };
            app.run(&ui, Cmd::Open(Kind::Web));
            app.browser.attempted = true;
            app.browser.visits = Visits::default();
            app.browser.bookmarks.toggle("Git book", "https://git-scm.com/book");
            let visits = &mut app.browser.visits.history;
            let now = history::now();
            for (url, title, typed, ago) in [
                ("https://github.com/", "GitHub", true, 60),
                ("https://github.com/slint-ui/slint", "slint-ui/slint: a toolkit for graphical interfaces on every screen", false, 90),
                ("https://gitlab.com/", "GitLab", false, DAY),
                ("https://docs.rs/", "Docs.rs", false, 9 * DAY),
            ] {
                visits.visit(url, title, typed, now - ago);
            }
            app.browser.focus_address(&ui, true);
        }
        settle();
        for key in ["g", "i"] {
            press(&ui, key);
        }
        assert_eq!(web.get_address(), "github.com");
        assert_eq!(web.get_suggestion_index(), 0);
        press(&ui, "t");
        assert_eq!(web.get_address(), "github.com", "the added ending is replaced, not kept");
        for dark in [false, true] {
            ui.global::<crate::Theme>().set_dark(dark);
            picture(&window, &format!("suggest-{dark}"));
        }
        press(&ui, Key::Backspace);
        assert_eq!(web.get_address(), "git", "deleting keeps what was typed");
        let rows = web.get_suggestions();
        assert!(rows.iter().any(|row| row.kind == 3 && row.title == "Git book"));
        press(&ui, Key::DownArrow);
        assert_eq!((web.get_suggestion_index(), web.get_address().as_str()), (1, "github.com"));
        press(&ui, Key::UpArrow);
        press(&ui, Key::UpArrow);
        assert_eq!(web.get_suggestion_index(), rows.row_count() as i32 - 1);
        assert_eq!(app.borrow_mut().browser_shortcut(&ui, "escape", Mods::default()), Some(true));
        assert_eq!((web.get_address().as_str(), web.get_suggestions().row_count()), ("git", 0));
        press(&ui, "h");
        assert_eq!(web.get_address(), "github.com");
        press(&ui, Key::Return);
        assert_eq!(web.get_address(), "https://github.com/");
        assert!(!web.get_address_focused() && web.get_suggestions().row_count() == 0);

        app.borrow_mut().browser.focus_address(&ui, true);
        settle();
        for key in ["s", "l", "i", "n", "t", " ", "x"] {
            press(&ui, key);
        }
        press(&ui, Key::Return);
        assert_eq!(web.get_address(), "https://www.google.com/search?q=slint+x");

        web.invoke_history_toggle();
        settle();
        let titles = |web: &Web<'_>| web.get_history().iter().map(|row| row.title.to_string()).collect::<Vec<_>>();
        assert_eq!(titles(&web).iter().filter(|title| !title.contains("Git") && !title.contains("slint") && *title != "Docs.rs").count(), 3);
        for (dark, width) in [(false, 1280), (true, 1280), (false, 620)] {
            ui.global::<crate::Theme>().set_dark(dark);
            ui.window().set_size(PhysicalSize::new(width, 720));
            app.borrow_mut().resized(&ui, width as f32, 720.0);
            picture(&window, &format!("history-{dark}-{width}"));
        }
        for key in ["d", "o", "c"] {
            press(&ui, key);
        }
        assert_eq!(titles(&web).len(), 2);
        web.invoke_history_remove("https://docs.rs/".into());
        assert!(titles(&web).is_empty());
        web.invoke_history_query("".into());
        web.invoke_history_clear();
        assert!(titles(&web).is_empty());
        assert_eq!(app.borrow_mut().browser_shortcut(&ui, "escape", Mods::default()), Some(true));
        assert!(!web.get_history_open());
        ui.hide().unwrap();
    }
}
