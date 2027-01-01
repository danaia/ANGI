//! Pages this account has opened in ANGI Web, kept on this device only. Visits are appended as JSON
//! lines, so two desktops signed in to the same account never overwrite each other's.
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_FILE: u64 = 16 * 1024 * 1024;
const MAX_PAGES: usize = 5000;
const KEEP: u64 = 90 * DAY;
pub(super) const DAY: u64 = 24 * 60 * 60;
const MAX_URL: usize = 2048;
const MAX_TITLE: usize = 200;
/// A page counts as opened once it stops loading, or after this long if it never does.
const SETTLE: Duration = Duration::from_millis(400);
const SLOW_PAGE: Duration = Duration::from_secs(3);
/// Pages often rewrite their own query right after loading; that is not another visit.
const REWRITE: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Page {
    pub url: String,
    pub title: String,
    pub visits: u32,
    /// How often its address was entered by hand.
    pub typed: u32,
    pub last: u64,
}

#[derive(Default)]
pub(super) struct History {
    path: Option<PathBuf>,
    pages: HashMap<String, Page>,
    stamp: Option<(u64, u64, i64, i64)>,
}

pub(super) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// Only web pages are kept, and never an address that carries a name or password.
fn keeps(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else {
        return false;
    };
    let site = rest.split(['/', '?', '#']).next().unwrap_or("");
    !site.is_empty() && !site.contains('@') && url.len() <= MAX_URL
}

fn line(page: &Page) -> Vec<u8> {
    let mut text = json!({"u": page.url, "t": page.title, "v": page.visits, "y": page.typed, "a": page.last})
        .to_string()
        .into_bytes();
    text.push(b'\n');
    text
}

fn parse(text: &str) -> Option<Page> {
    let value: Value = serde_json::from_str(text).ok()?;
    let count = |key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
    let url = value.get("u")?.as_str()?;
    keeps(url).then(|| Page {
        url: url.into(),
        title: value.get("t").and_then(Value::as_str).unwrap_or("").chars().take(MAX_TITLE).collect(),
        visits: count("v").min(1_000_000) as u32,
        typed: count("y").min(1_000_000) as u32,
        last: count("a"),
    })
}

impl History {
    pub fn open(path: Option<PathBuf>) -> Self {
        let mut history = Self { path, ..Self::default() };
        history.refresh();
        history
    }

    pub fn pages(&self) -> impl Iterator<Item = &Page> {
        self.pages.values()
    }

    fn merge(&mut self, page: Page) {
        let known = self.pages.entry(page.url.clone()).or_insert_with(|| Page { url: page.url, ..Page::default() });
        known.visits = known.visits.saturating_add(page.visits);
        known.typed = known.typed.saturating_add(page.typed);
        known.last = known.last.max(page.last);
        if !page.title.is_empty() {
            known.title = page.title;
        }
    }

    /// Reads the file again if it changed, which includes visits from the account's other desktop.
    pub fn refresh(&mut self) {
        let Some(path) = self.path.clone() else { return };
        let Ok(meta) = fs::metadata(&path) else {
            self.pages.clear();
            self.stamp = None;
            return;
        };
        let stamp = Some((meta.ino(), meta.len(), meta.mtime(), meta.mtime_nsec()));
        if stamp == self.stamp || !meta.is_file() || meta.len() > MAX_FILE {
            return;
        }
        let Ok(bytes) = fs::read(&path) else { return };
        self.stamp = stamp;
        self.pages.clear();
        let mut lines = 0;
        for page in String::from_utf8_lossy(&bytes).lines().filter_map(parse) {
            lines += 1;
            self.merge(page);
        }
        let oldest = now().saturating_sub(KEEP);
        self.pages.retain(|_, page| page.last >= oldest);
        if self.pages.len() > MAX_PAGES {
            let mut newest: Vec<Page> = std::mem::take(&mut self.pages).into_values().collect();
            newest.sort_by(|a, b| b.last.cmp(&a.last));
            newest.truncate(MAX_PAGES);
            self.pages = newest.into_iter().map(|page| (page.url.clone(), page)).collect();
        }
        if lines > 2 * self.pages.len() + 500 {
            self.report(self.rewrite());
        }
    }

    pub fn visit(&mut self, url: &str, title: &str, typed: bool, at: u64) {
        if !keeps(url) {
            return;
        }
        let page = Page {
            url: url.into(),
            title: title.chars().take(MAX_TITLE).collect(),
            visits: 1,
            typed: typed.into(),
            last: at,
        };
        self.report(self.append(&page));
        self.merge(page);
    }

    pub fn remove(&mut self, url: &str) -> io::Result<()> {
        self.refresh();
        self.pages.remove(url);
        self.rewrite()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.pages.clear();
        self.rewrite()
    }

    fn report(&self, result: io::Result<()>) {
        if let Err(error) = result {
            eprintln!("agx-gui: Web history: {error}");
        }
    }

    fn folder(path: &Path) -> io::Result<()> {
        path.parent().map_or(Ok(()), |dir| fs::DirBuilder::new().recursive(true).mode(0o700).create(dir))
    }

    fn append(&self, page: &Page) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        Self::folder(path)?;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)?;
        file.write_all(&line(page))
    }

    fn rewrite(&self) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        Self::folder(path)?;
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        let _ = fs::remove_file(&temporary);
        let mut file = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&temporary)?;
        file.write_all(&self.pages.values().flat_map(line).collect::<Vec<_>>())?;
        file.sync_all()?;
        fs::rename(temporary, path)
    }
}

/// Decides when the address shown by the engine is a page the person opened.
#[derive(Default)]
pub(super) struct Recorder {
    pending: Option<(String, Instant)>,
    last: String,
    recorded: Option<Instant>,
    switched: Option<Instant>,
    /// The pending address came from changing tabs; only a page that is loading counts.
    from_switch: bool,
    typed: bool,
}

impl Recorder {
    /// The next page follows from an address entered by hand.
    pub fn entered(&mut self) {
        self.typed = true;
    }

    pub fn tab_changed(&mut self, now: Instant) {
        self.switched = Some(now);
        self.pending = None;
        self.typed = false;
    }

    pub fn address(&mut self, url: &str, now: Instant) {
        self.from_switch = self
            .switched
            .is_some_and(|since| now.saturating_duration_since(since) < Duration::from_millis(300));
        self.pending = Some((url.into(), now));
    }

    pub fn failed(&mut self) {
        self.pending = None;
        self.typed = false;
    }

    /// The address to record now, and whether it was typed.
    pub fn poll(&mut self, loading: bool, now: Instant) -> Option<(String, bool)> {
        let since = self.pending.as_ref()?.1;
        let age = now.saturating_duration_since(since);
        self.from_switch &= !loading;
        if age < if loading { SLOW_PAGE } else { SETTLE } {
            return None;
        }
        let (url, _) = self.pending.take()?;
        let typed = std::mem::take(&mut self.typed);
        let page = |url: &str| url.split(['?', '#']).next().unwrap_or("").to_string();
        let rewritten = self.recorded.is_some_and(|at| since.saturating_duration_since(at) < REWRITE)
            && page(&url) == page(&self.last);
        let opened = !self.from_switch && (typed || (url != self.last && !rewritten));
        self.last = url.clone();
        if opened {
            self.recorded = Some(now);
        }
        opened.then_some((url, typed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("angi-history-{name}-{}", std::process::id()));
        let _ = fs::remove_file(&path);
        path
    }

    #[test]
    fn visits_survive_a_restart_are_private_and_merge_between_desktops() {
        let path = temporary("merge");
        let (mut one, mut two) = (History::open(Some(path.clone())), History::open(Some(path.clone())));
        one.visit("https://example.org/", "Example", true, now());
        two.visit("https://example.org/", "Example Domain", false, now());
        two.visit("https://angi.test/a", "A", false, now());
        one.refresh();
        let page = &one.pages["https://example.org/"];
        assert_eq!((page.visits, page.typed, page.title.as_str()), (2, 1, "Example Domain"));
        assert_eq!(one.pages.len(), 2);
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        one.remove("https://example.org/").unwrap();
        two.refresh();
        assert_eq!(two.pages.len(), 1);
        two.clear().unwrap();
        one.refresh();
        assert!(one.pages.is_empty());
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn old_pages_and_private_addresses_are_not_kept() {
        let path = temporary("old");
        let mut history = History::open(Some(path.clone()));
        history.visit("https://old.test/", "Old", false, now() - KEEP - 10);
        for url in ["file:///etc/passwd", "about:blank", "https://me:secret@example.org/", "data:text/html,x"] {
            history.visit(url, "", false, now());
        }
        history.visit("https://new.test/", "New", false, now());
        let urls: Vec<_> = History::open(Some(path.clone())).pages.into_keys().collect();
        assert_eq!(urls, ["https://new.test/"]);
        fs::write(&path, "not json\n{\"u\":5}\n").unwrap();
        assert!(History::open(Some(path.clone())).pages.is_empty());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn pages_count_once_loaded_but_not_when_only_changing_tabs() {
        let (mut recorder, start) = (Recorder::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        recorder.entered();
        recorder.address("http://example.org/", at(0));
        assert_eq!(recorder.poll(true, at(500)), None);
        recorder.address("https://example.org/", at(600));
        assert_eq!(recorder.poll(true, at(900)), None);
        assert_eq!(recorder.poll(false, at(1100)), Some(("https://example.org/".into(), true)));
        assert_eq!(recorder.poll(false, at(1200)), None);
        recorder.address("https://example.org/?session=1", at(1300));
        assert_eq!(recorder.poll(false, at(1800)), None, "the page rewrote its own address");
        recorder.tab_changed(at(2000));
        recorder.address("https://other.test/", at(2010));
        assert_eq!(recorder.poll(false, at(3000)), None);
        // A new tab loads its page.
        recorder.tab_changed(at(4000));
        recorder.address("https://new.test/", at(4010));
        assert_eq!(recorder.poll(true, at(4100)), None);
        assert_eq!(recorder.poll(false, at(4900)), Some(("https://new.test/".into(), false)));
        recorder.address("https://broken.test/", at(5000));
        recorder.failed();
        assert_eq!(recorder.poll(false, at(6000)), None);
    }
}
