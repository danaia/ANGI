//! What the address bar offers while typing: the best completion, a search, then matching pages from
//! history and bookmarks. Everything is matched on this device; nothing typed is sent anywhere.
use super::{history::{DAY, Page}, protocol};
use std::collections::HashMap;

pub(super) const MAX_ROWS: usize = 8;
const SEARCH: &str = "https://www.google.com/search?q=";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Source {
    Search,
    Address,
    History,
    Bookmark,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    pub source: Source,
    pub title: String,
    pub detail: String,
    pub url: String,
    /// The address bar's text while this row is selected.
    pub fill: String,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Offer {
    pub rows: Vec<Row>,
    /// Text to add after what was typed.
    pub rest: String,
}

/// An address as people write it: no scheme, `www.` or final slash.
pub(super) fn short(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    match rest.strip_suffix('/') {
        Some(site) if !site.contains('/') => site,
        _ => rest,
    }
}

fn site(url: &str) -> &str {
    short(url).split(['/', '?', '#']).next().unwrap_or("")
}

fn looks_like_address(text: &str) -> bool {
    if text.contains("://") || protocol::local_server(text) {
        return true;
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or("");
    let (name, port) = host.split_once(':').map_or((host, None), |(name, port)| (name, Some(port)));
    if port.is_some_and(|port| port.parse::<u16>().is_err()) {
        return false;
    }
    if name.parse::<std::net::Ipv4Addr>().is_ok() || (port.is_some() && !name.is_empty()) {
        return true;
    }
    let labels: Vec<&str> = name.split('.').collect();
    labels.len() > 1
        && labels.iter().all(|label| !label.is_empty())
        && labels.last().is_some_and(|end| end.chars().count() > 1 && end.chars().all(char::is_alphabetic))
}

fn search(words: &str) -> String {
    let mut url = String::from(SEARCH);
    for byte in words.bytes() {
        match byte {
            b' ' => url.push('+'),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => url.push(byte as char),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

/// Where Enter goes for plain text: an address, or a Google search for anything else.
pub(super) fn destination(text: &str) -> Option<(String, Source)> {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    if ["javascript:", "data:", "file:"].iter().any(|scheme| lower.starts_with(scheme)) {
        return protocol::address(text).map(|url| (url, Source::Address));
    }
    if looks_like_address(text) {
        return protocol::address(text).map(|url| (url, Source::Address));
    }
    (!text.is_empty() && text.len() <= 2048 && !text.chars().any(char::is_control))
        .then(|| (search(text), Source::Search))
}

fn worth(page: &Page, now: u64) -> f32 {
    let age = now.saturating_sub(page.last) / DAY;
    let fresh = match age {
        0 => 1.0,
        1..=6 => 0.8,
        7..=29 => 0.55,
        _ => 0.35,
    };
    (1.0 + (page.visits as f32 + 3.0 * page.typed as f32).ln_1p()) * fresh
}

/// How well every typed word matches, or `None` if one does not appear at all.
fn quality(words: &[String], address: &str, title: &str) -> Option<f32> {
    let (address, title) = (address.to_lowercase(), title.to_lowercase());
    words.iter().try_fold(0.0, |total, word| {
        let starts = |text: &str| {
            text.match_indices(word.as_str())
                .any(|(at, _)| !text[..at].chars().next_back().is_some_and(char::is_alphanumeric))
        };
        let found = if address.starts_with(word.as_str()) {
            4.0
        } else if starts(&title) || starts(&address) {
            2.0
        } else if address.contains(word.as_str()) || title.contains(word.as_str()) {
            0.7
        } else {
            return None;
        };
        Some(total + found)
    })
}

struct Known<'a> {
    url: &'a str,
    title: &'a str,
    worth: f32,
    /// Used often enough to be finished inline.
    usual: bool,
    source: Source,
}

fn known<'a>(pages: impl Iterator<Item = &'a Page>, bookmarks: &[(&'a str, &'a str)], now: u64) -> Vec<Known<'a>> {
    let mut all: HashMap<&str, Known> = pages
        .map(|page| {
            let usual = page.typed > 0 || page.visits > 1;
            (page.url.as_str(), Known { url: &page.url, title: &page.title, worth: worth(page, now), usual, source: Source::History })
        })
        .collect();
    for &(title, url) in bookmarks {
        let entry = all.entry(url).or_insert(Known { url, title, worth: 0.8, usual: true, source: Source::Bookmark });
        entry.source = Source::Bookmark;
        entry.usual = true;
        entry.worth += 0.5;
        if !title.is_empty() {
            entry.title = title;
        }
    }
    all.into_values().collect()
}

/// The address that best finishes `typed`, with the text still to add.
fn finish(typed: &str, known: &[Known]) -> Option<(String, String)> {
    let bare = typed.split_once("://").map_or(typed, |(_, rest)| rest);
    let key = bare.strip_prefix("www.").unwrap_or(bare);
    if key.is_empty() || typed.contains(char::is_whitespace) {
        return None;
    }
    let rest = |text: &str| -> Option<String> {
        let start = text.get(..key.len())?;
        start.eq_ignore_ascii_case(key).then(|| text[key.len()..].to_string())
    };
    let scheme = typed.split_once("://").map(|(scheme, _)| scheme);
    let fits = |url: &str| scheme.is_none_or(|scheme| url.split_once("://").is_some_and(|(s, _)| s.eq_ignore_ascii_case(scheme)));
    if key.contains('/') {
        let best = known
            .iter()
            .filter(|page| page.usual && fits(page.url) && rest(short(page.url)).is_some())
            .max_by(|a, b| a.worth.total_cmp(&b.worth).then_with(|| b.url.cmp(a.url)))?;
        return Some((best.url.into(), rest(short(best.url))?));
    }
    // Sites come before their individual pages.
    let mut sites: HashMap<&str, (f32, bool, &Known)> = HashMap::new();
    for page in known.iter().filter(|page| fits(page.url) && rest(site(page.url)).is_some()) {
        let entry = sites.entry(site(page.url)).or_insert((0.0, false, page));
        entry.0 += page.worth;
        entry.1 |= page.usual;
        if page.worth > entry.2.worth {
            entry.2 = page;
        }
    }
    let (name, (_, _, page)) = sites
        .into_iter()
        .filter(|(_, (_, usual, _))| *usual)
        .max_by(|a, b| a.1.0.total_cmp(&b.1.0).then_with(|| b.0.cmp(a.0)))?;
    let (scheme, after) = page.url.split_once("://")?;
    let host = after.split(['/', '?', '#']).next()?;
    Some((format!("{scheme}://{host}/"), rest(name)?))
}

/// The rows for `typed`. `complete` is off while deleting, so a removed ending does not come straight back.
pub(super) fn offer<'a>(
    typed: &str,
    complete: bool,
    pages: impl Iterator<Item = &'a Page>,
    bookmarks: &[(&'a str, &'a str)],
    now: u64,
) -> Offer {
    let typed = typed.trim_start();
    let known = known(pages, bookmarks, now);
    let mut offer = Offer::default();
    if let Some((url, rest)) = complete.then(|| finish(typed, &known)).flatten() {
        let page = known.iter().find(|page| page.url == url);
        offer.rows.push(Row {
            source: page.map_or(Source::Address, |page| page.source),
            title: page.map(|page| page.title).filter(|title| !title.is_empty()).unwrap_or(short(&url)).into(),
            detail: short(&url).into(),
            fill: format!("{typed}{rest}"),
            url,
        });
        offer.rest = rest;
    }
    let words = typed.trim();
    if let Some((url, source)) = destination(words) {
        if source == Source::Address && offer.rows.is_empty() {
            offer.rows.push(Row { source, title: words.into(), detail: "Open address".into(), url, fill: typed.into() });
        }
        if !words.contains("://") {
            offer.rows.push(Row {
                source: Source::Search,
                title: words.into(),
                detail: "Search Google".into(),
                url: search(words),
                fill: typed.into(),
            });
        }
    }
    let wanted: Vec<String> = short(words).to_lowercase().split_whitespace().map(Into::into).collect();
    let mut found: Vec<(f32, &Known)> = known
        .iter()
        .filter_map(|page| Some((page.worth * (1.0 + quality(&wanted, short(page.url), page.title)?), page)))
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.url.cmp(b.1.url)));
    for (_, page) in found {
        if offer.rows.len() == MAX_ROWS {
            break;
        }
        if offer.rows.iter().any(|row| row.source != Source::Search && short(&row.url) == short(page.url)) {
            continue;
        }
        offer.rows.push(Row {
            source: page.source,
            title: if page.title.is_empty() { short(page.url) } else { page.title }.into(),
            detail: short(page.url).into(),
            url: page.url.into(),
            fill: short(page.url).into(),
        });
    }
    offer
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: u64 = 1_800_000_000;

    fn page(url: &str, title: &str, visits: u32, typed: u32, days: u64) -> Page {
        Page { url: url.into(), title: title.into(), visits, typed, last: NOW - days * DAY }
    }

    fn pages() -> Vec<Page> {
        vec![
            page("https://github.com/", "GitHub", 9, 4, 0),
            page("https://github.com/slint-ui/slint", "slint-ui/slint: a GUI toolkit", 3, 0, 1),
            page("https://www.gitlab.com/", "GitLab", 2, 0, 20),
            page("http://printer.lan:8080/status", "Printer status", 2, 1, 2),
            page("https://once.test/", "Seen once", 1, 0, 0),
        ]
    }

    fn ask(typed: &str, complete: bool) -> Offer {
        let pages = pages();
        offer(typed, complete, pages.iter(), &[("Weather", "https://forecast.test/pittsburgh")], NOW)
    }

    #[test]
    fn typing_finishes_the_usual_site_then_its_pages() {
        let found = ask("gi", true);
        assert_eq!((found.rest.as_str(), found.rows[0].url.as_str()), ("thub.com", "https://github.com/"));
        assert_eq!(found.rows[0].title, "GitHub");
        assert_eq!(found.rows[1].source, Source::Search);
        assert!(found.rows.iter().any(|row| row.url == "https://www.gitlab.com/"));
        assert_eq!(ask("GitL", true).rows[0].fill, "GitLab.com");
        assert_eq!(ask("github.com/sl", true).rows[0].url, "https://github.com/slint-ui/slint");
        // The scheme and port that worked before are kept.
        assert_eq!(ask("printer", true).rows[0].url, "http://printer.lan:8080/");
        assert_eq!(ask("https://printer", true).rest, "");
    }

    #[test]
    fn deleting_and_single_visits_do_not_finish_inline() {
        let found = ask("gi", false);
        assert_eq!((found.rest.as_str(), found.rows[0].source), ("", Source::Search));
        let found = ask("onc", true);
        assert_eq!(found.rest, "");
        assert_eq!(found.rows[1].url, "https://once.test/");
    }

    #[test]
    fn every_word_matches_titles_addresses_and_bookmarks() {
        let found = ask("toolkit slint", true);
        assert_eq!(found.rows[0].source, Source::Search);
        assert_eq!(found.rows[1].url, "https://github.com/slint-ui/slint");
        assert_eq!(found.rows.len(), 2);
        let found = ask("weath", true);
        assert_eq!((found.rows[1].source, found.rows[1].url.as_str()), (Source::Bookmark, "https://forecast.test/pittsburgh"));
        let empty = ask("", true);
        assert_eq!((empty.rest.as_str(), empty.rows[0].title.as_str(), empty.rows.len()), ("", "GitHub", 6));
    }

    #[test]
    fn enter_opens_addresses_and_searches_for_everything_else() {
        let at = |text| destination(text).map(|(url, _)| url);
        for (text, url) in [
            ("example.org", "https://example.org"),
            ("localhost:8000", "http://localhost:8000"),
            ("nas:5000", "https://nas:5000"),
            ("192.168.1.201", "https://192.168.1.201"),
            ("weather", "https://www.google.com/search?q=weather"),
            ("rust & slint 50%", "https://www.google.com/search?q=rust+%26+slint+50%25"),
            ("what is 3.14", "https://www.google.com/search?q=what+is+3.14"),
            ("3.14", "https://www.google.com/search?q=3.14"),
            ("café", "https://www.google.com/search?q=caf%C3%A9"),
        ] {
            assert_eq!(at(text).as_deref(), Some(url), "{text}");
        }
        for text in ["", "  ", "javascript:alert(1)", "file:///etc/passwd", "data:text/html,x", "https://"] {
            assert_eq!(at(text), None, "{text}");
        }
    }
}
