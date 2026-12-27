//! Syntax scopes for fenced code blocks, colored with the Pebble Line palette.
use crate::CodeLine;
use serde_json::Value;
use slint::StyledText;
use std::sync::LazyLock;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static PALETTE: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../brand/pebble-line/tokens.json"))
        .expect("valid Pebble Line tokens")
});

struct SyntaxColor {
    scope: Scope,
    light: &'static str,
    dark: &'static str,
}

static COLORS: LazyLock<Vec<SyntaxColor>> = LazyLock::new(|| {
    let tokens = PALETTE["color"]["tokens"].as_array().expect("color tokens");
    [
        ("comment", "ink-muted"),
        ("keyword", "danger-ink"),
        ("storage", "danger-ink"),
        ("string", "success-ink"),
        ("constant", "warning-ink"),
    ]
    .into_iter()
    .map(|(scope, name)| {
        let token = tokens
            .iter()
            .find(|token| token["name"] == name)
            .expect("syntax token");
        SyntaxColor {
            scope: Scope::new(scope).expect("valid syntax scope"),
            light: token["value"]["light"].as_str().expect("light color"),
            dark: token["value"]["dark"].as_str().expect("dark color"),
        }
    })
    .collect()
});

pub(super) fn highlight(code: &str, language: &str) -> Vec<CodeLine> {
    let language = match language.to_ascii_lowercase().as_str() {
        "javascript" | "js" | "jsx" => "js".into(),
        "typescript" | "ts" | "tsx" => "ts".into(),
        "sh" | "shell" | "bash" | "zsh" => "sh".into(),
        other => other.to_owned(),
    };
    let mut parser = SYNTAXES
        .find_syntax_by_token(&language)
        .map(ParseState::new);
    let mut scopes = ScopeStack::new();
    code.split_inclusive('\n')
        .map(|line| {
            let ops = parser
                .as_mut()
                .and_then(|parser| parser.parse_line(line, &SYNTAXES).ok());
            let line = line.strip_suffix('\n').unwrap_or(line);
            let Some(ops) = ops else {
                return plain_line(line);
            };
            let mut light = String::new();
            let mut dark = String::new();
            let mut start = 0;
            for (end, op) in ops {
                let end = end.min(line.len());
                render_span(&line[start..end], &scopes, &mut light, &mut dark);
                if scopes.apply(&op).is_err() {
                    scopes = ScopeStack::new();
                    parser = None;
                    return plain_line(line);
                }
                start = end;
            }
            render_span(&line[start..], &scopes, &mut light, &mut dark);
            if light.is_empty() {
                return plain_line(line);
            }
            CodeLine {
                light: StyledText::from_markdown(&light).unwrap_or_else(|_| plain_text(line)),
                dark: StyledText::from_markdown(&dark).unwrap_or_else(|_| plain_text(line)),
            }
        })
        .collect()
}

fn render_span(text: &str, scopes: &ScopeStack, light: &mut String, dark: &mut String) {
    if text.is_empty() {
        return;
    }
    let color = scopes
        .as_slice()
        .iter()
        .rev()
        .find_map(|scope| COLORS.iter().find(|color| color.scope.is_prefix_of(*scope)));
    for (markup, ink) in [
        (light, color.map(|c| c.light)),
        (dark, color.map(|c| c.dark)),
    ] {
        if let Some(ink) = ink {
            markup.push_str(&format!("<font color=\"{ink}\">"));
        }
        for character in text.chars() {
            match character {
                ' ' => markup.push('\u{a0}'),
                '\t' => markup.push_str("\u{a0}\u{a0}\u{a0}\u{a0}"),
                value if value.is_ascii_punctuation() => {
                    markup.push('\\');
                    markup.push(value);
                }
                value => markup.push(value),
            }
        }
        if ink.is_some() {
            markup.push_str("</font>");
        }
    }
}

fn plain_text(line: &str) -> StyledText {
    let display = line.replace('\t', "    ");
    StyledText::from_plain_text(if display.is_empty() {
        "\u{a0}"
    } else {
        &display
    })
}

fn plain_line(line: &str) -> CodeLine {
    let light = plain_text(line);
    CodeLine {
        dark: light.clone(),
        light,
    }
}
