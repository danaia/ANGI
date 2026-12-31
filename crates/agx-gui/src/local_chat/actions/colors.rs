//! Turn a color someone names into one shade for each theme, always light or dark enough for ANGI's text.
use serde_json::{Value, json};

/// `Theme.ink-muted`, the faintest text a panel shows, and the contrast it must keep on the new color.
pub(super) const MUTED_DARK: u32 = 0xa1a19d;
pub(super) const MUTED_LIGHT: u32 = 0x62625f;
pub(super) const CONTRAST: f64 = 4.5;

const NAMES: &[(&str, u32)] = &[
    ("red", 0xe53935), ("crimson", 0xdc143c), ("coral", 0xff7f50), ("orange", 0xfb8c00), ("amber", 0xffb300),
    ("gold", 0xffc107), ("yellow", 0xfdd835), ("lime", 0xa4d007), ("olive", 0x9a9a10), ("green", 0x2eaf4a),
    ("mint", 0x3ecf8e), ("teal", 0x009688), ("turquoise", 0x26c6b9), ("cyan", 0x00bcd4), ("aqua", 0x00bcd4),
    ("sky", 0x3fa9f5), ("blue", 0x1e6bff), ("indigo", 0x4b4ded), ("purple", 0x9030d0), ("violet", 0x8a4dff),
    ("lavender", 0x9f8cf0), ("magenta", 0xe020c0), ("pink", 0xf0509a), ("rose", 0xf0506e), ("brown", 0x9a6338),
    ("beige", 0xc8ab78), ("cream", 0xd8b870), ("grey", 0x808080), ("gray", 0x808080), ("silver", 0x808080),
    ("black", 0x000000), ("white", 0xffffff),
];

#[derive(Clone, Copy, PartialEq)]
enum Depth {
    Usual,
    Soft,
    Deep,
}

#[derive(Debug, PartialEq)]
pub(super) struct Shades {
    pub name: String,
    pub light: u32,
    pub dark: u32,
}

impl Shades {
    pub(super) fn value(&self) -> Value {
        json!({"light": format!("#{:06x}", self.light), "dark": format!("#{:06x}", self.dark)})
    }
}

fn channels(rgb: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| f64::from(rgb >> shift & 0xff) / 255.0)
}

fn luminance(rgb: u32) -> f64 {
    let [r, g, b] = channels(rgb)
        .map(|value| if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub(super) fn contrast(one: u32, other: u32) -> f64 {
    let (one, other) = (luminance(one) + 0.05, luminance(other) + 0.05);
    one.max(other) / one.min(other)
}

/// Hue in sixths of a turn, and saturation.
fn hue(rgb: u32) -> (f64, f64) {
    let [r, g, b] = channels(rgb);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let span = high - low;
    if span < 0.02 {
        return (0.0, 0.0);
    }
    let hue = if high == r {
        ((g - b) / span).rem_euclid(6.0)
    } else if high == g {
        (b - r) / span + 2.0
    } else {
        (r - g) / span + 4.0
    };
    (hue, span / (1.0 - (high + low - 1.0).abs()).max(0.02))
}

fn paint((hue, saturation): (f64, f64), lightness: f64) -> u32 {
    let reach = saturation.min(1.0) * lightness.min(1.0 - lightness);
    [0.0, 8.0, 4.0].into_iter().fold(0, |rgb, offset| {
        let at = (offset + hue * 2.0) % 12.0;
        let value = lightness - reach * (at - 3.0).min(9.0 - at).clamp(-1.0, 1.0);
        rgb << 8 | (value * 255.0).round().clamp(0.0, 255.0) as u32
    })
}

/// The strongest shade that keeps the text readable, then softer or deeper if asked.
fn shade(base: u32, dark: bool, depth: Depth) -> u32 {
    let (hue, saturation) = hue(base);
    let tone = (hue, saturation.min(if dark { 0.75 } else { 0.9 }));
    let text = if dark { MUTED_DARK } else { MUTED_LIGHT };
    let (mut readable, mut limit) = if dark { (0.0, 0.5) } else { (1.0, 0.5) };
    for _ in 0..20 {
        let middle = (readable + limit) / 2.0;
        if contrast(paint(tone, middle), text) >= CONTRAST + 0.05 {
            readable = middle;
        } else {
            limit = middle;
        }
    }
    let lightness = match (dark, depth) {
        (true, Depth::Deep) => readable * 0.6,
        (false, Depth::Soft) => (readable + 1.0) / 2.0,
        _ => readable,
    };
    paint(tone, lightness)
}

fn hex(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    let digits = match digits.len() {
        3 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
        6 => digits.to_string(),
        _ => return None,
    };
    digits.bytes().all(|digit| digit.is_ascii_hexdigit()).then(|| u32::from_str_radix(&digits, 16).ok())?
}

/// `None` means the shipped color.
pub(super) fn parse(text: &str, dark_theme: bool) -> Result<Option<Shades>, String> {
    let text = text.trim().to_lowercase();
    if ["default", "normal", "original", "none", "reset", "standard"].contains(&text.as_str()) {
        return Ok(None);
    }
    let mut depth = Depth::Usual;
    let mut found: Option<(String, u32)> = hex(&text).map(|rgb| (text.clone(), rgb));
    if found.is_none() {
        for word in text.split(|letter: char| !letter.is_ascii_alphabetic()).filter(|word| !word.is_empty()) {
            match word {
                "light" | "pale" | "soft" | "pastel" => depth = Depth::Soft,
                "dark" | "deep" => depth = Depth::Deep,
                "navy" => (depth, found) = (Depth::Deep, Some(("navy".into(), 0x1e6bff))),
                "maroon" | "burgundy" => (depth, found) = (Depth::Deep, Some((word.into(), 0xe53935))),
                "charcoal" => (depth, found) = (Depth::Deep, Some(("charcoal".into(), 0x808080))),
                // "sky blue" and "navy blue" keep the first, more precise word.
                _ if found.is_some() => {}
                _ => found = NAMES.iter().find(|(name, _)| *name == word).map(|(name, rgb)| (name.to_string(), *rgb)),
            }
        }
    }
    let Some((name, base)) = found else {
        return Err(format!("I don't know the color “{}”. Try a common name or a code such as #3355aa.", brief(&text)));
    };
    let (_, saturation) = hue(base);
    let brightness = luminance(base);
    let (mut light, mut dark) = (shade(base, false, depth), shade(base, true, depth));
    if brightness > 0.9 && saturation < 0.05 {
        if dark_theme {
            return Err("White would hide the text in the dark theme. Switch to the light theme first.".into());
        }
        light = 0xffffff;
    } else if brightness < 0.01 {
        if !dark_theme {
            return Err("Black would hide the text in the light theme. Switch to the dark theme first.".into());
        }
        dark = 0x000000;
    }
    let name = match depth {
        Depth::Deep if text.contains("dark") || text.contains("deep") => format!("dark {name}"),
        Depth::Soft => format!("light {name}"),
        _ => name,
    };
    Ok(Some(Shades { name, light, dark }))
}

fn brief(text: &str) -> String {
    text.chars().filter(|letter| !letter.is_control()).take(30).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_color_keeps_text_readable_in_both_themes() {
        let tokens = include_str!("../../../ui/pebble/tokens.slint");
        assert!(tokens.contains(&format!("ink-muted: dark ? #{MUTED_DARK:06x} : #{MUTED_LIGHT:06x};")));
        for (name, _) in NAMES {
            for depth in ["", "light ", "dark "] {
                for dark_theme in [true, false] {
                    let Ok(shades) = parse(&format!("{depth}{name}"), dark_theme) else {
                        assert!(["white", "black"].contains(name));
                        continue;
                    };
                    let shades = shades.unwrap();
                    assert!(contrast(shades.light, MUTED_LIGHT) >= CONTRAST, "{shades:x?}");
                    assert!(contrast(shades.dark, MUTED_DARK) >= CONTRAST, "{shades:x?}");
                }
            }
        }
    }

    #[test]
    fn colors_keep_their_hue_and_unknown_ones_are_refused() {
        let blue = parse("Blue", true).unwrap().unwrap();
        let [r, g, b] = channels(blue.dark);
        assert!(b > 2.0 * r && b > g + 0.2, "{blue:x?}");
        assert_eq!(parse("navy blue", true).unwrap().unwrap().name, "navy");
        assert_eq!(parse("dark blue", true).unwrap().unwrap().name, "dark blue");
        assert_ne!(parse("dark blue", true).unwrap().unwrap().dark, blue.dark);
        assert_eq!(hue(parse("#00f", true).unwrap().unwrap().dark).0.round(), 4.0);
        assert_eq!(parse("default", true), Ok(None));
        assert!(parse("white", true).is_err() && parse("black", false).is_err());
        for unknown in ["", "wibble", "#12", "#gggggg", "#ééé"] {
            assert!(parse(unknown, true).is_err(), "{unknown}");
        }
    }
}
