//! Render the shared Markdown blocks used by chat replies and work summaries.
use crate::MarkdownBlock;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
mod code;
use slint::{ModelRc, StyledText, VecModel};

pub(super) fn parse(text: &str) -> ModelRc<MarkdownBlock> {
    let mut blocks = Vec::new();
    let mut current = String::new();
    let mut styles = Vec::new();
    let mut kind = "paragraph";
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut link = None;
    let mut language = String::new();
    let flush = |blocks: &mut Vec<MarkdownBlock>,
                 current: &mut String,
                 styles: &mut Vec<(usize, &str)>,
                 kind: &str| {
        let value = current.trim_end();
        if !value.is_empty() {
            let styled = if styles.is_empty() {
                StyledText::from_plain_text(value)
            } else {
                let mut markup = String::new();
                let mut start = 0;
                for &(at, marker) in styles.iter() {
                    let at = at.min(value.len());
                    push_literal(&mut markup, &value[start..at]);
                    markup.push_str(marker);
                    start = at;
                }
                push_literal(&mut markup, &value[start..]);
                StyledText::from_markdown(&markup)
                    .unwrap_or_else(|_| StyledText::from_plain_text(value))
            };
            blocks.push(MarkdownBlock {
                text: value.into(),
                styled,
                kind: kind.into(),
                ..Default::default()
            });
        }
        current.clear();
        styles.clear();
    };
    for event in Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES) {
        match event {
            Event::Start(Tag::Heading { .. }) => {
                flush(&mut blocks, &mut current, &mut styles, kind);
                kind = "heading";
            }
            Event::Start(Tag::CodeBlock(fence)) => {
                flush(&mut blocks, &mut current, &mut styles, kind);
                kind = "code";
                language = match fence {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
            }
            Event::Start(Tag::List(start)) => lists.push(start),
            Event::Start(Tag::Item) => {
                flush(&mut blocks, &mut current, &mut styles, kind);
                current.push_str(&"  ".repeat(lists.len().saturating_sub(1)));
                match lists.last_mut() {
                    Some(Some(number)) => {
                        current.push_str(&format!("{number}. "));
                        *number += 1;
                    }
                    _ => current.push_str("• "),
                }
            }
            Event::Start(Tag::TableRow) => {
                flush(&mut blocks, &mut current, &mut styles, kind);
            }
            Event::Start(Tag::TableCell) => {
                if !current.is_empty() {
                    current.push_str("  |  ");
                }
            }
            Event::End(TagEnd::TableRow) => {
                flush(&mut blocks, &mut current, &mut styles, kind);
            }
            Event::Start(Tag::Strong) | Event::End(TagEnd::Strong) => {
                styles.push((current.len(), "**"))
            }
            Event::Start(Tag::Emphasis) | Event::End(TagEnd::Emphasis) => {
                styles.push((current.len(), "*"))
            }
            Event::Start(Tag::Strikethrough) | Event::End(TagEnd::Strikethrough) => {
                styles.push((current.len(), "~~"))
            }
            Event::Start(Tag::BlockQuote(_)) => current.push_str("│ "),
            Event::Start(Tag::Link { dest_url, .. }) => link = Some(dest_url.to_string()),
            Event::End(TagEnd::Link) => {
                if let Some(url) = link.take() {
                    if !current.ends_with(&url) {
                        current.push_str(&format!(" ({url})"));
                    }
                }
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::End(TagEnd::CodeBlock) => {
                blocks.push(MarkdownBlock {
                    code_lines: ModelRc::new(VecModel::from(code::highlight(&current, &language))),
                    text: std::mem::take(&mut current).into(),
                    kind: "code".into(),
                    language: std::mem::take(&mut language).into(),
                    ..Default::default()
                });
                kind = "paragraph";
            }
            Event::End(TagEnd::Heading(_) | TagEnd::Paragraph | TagEnd::Item) => {
                flush(&mut blocks, &mut current, &mut styles, kind);
                kind = "paragraph";
            }
            Event::Text(value)
            | Event::Code(value)
            | Event::Html(value)
            | Event::InlineHtml(value) => current.push_str(&value),
            Event::SoftBreak | Event::HardBreak => current.push('\n'),
            Event::Rule => {
                flush(&mut blocks, &mut current, &mut styles, kind);
                current.push_str("────────");
                flush(&mut blocks, &mut current, &mut styles, kind);
            }
            _ => {}
        }
    }
    flush(&mut blocks, &mut current, &mut styles, kind);
    ModelRc::new(VecModel::from(blocks))
}

fn push_literal(markup: &mut String, text: &str) {
    for character in text.chars() {
        if character.is_ascii_punctuation() {
            markup.push('\\');
        }
        markup.push(character);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;

    #[test]
    fn formats_headings_lists_code_and_links() {
        let blocks = parse(
            "# Report\n\n- First\n- [Next](https://example.com)\n\n\x60\x60\x60rust\nlet x = 1;\n\x60\x60\x60",
        );
        let rows: Vec<_> = blocks.iter().collect();
        assert_eq!(rows[0].kind, "heading");
        assert_eq!(rows[0].text, "Report");
        assert_eq!(rows[1].text, "• First");
        assert_eq!(rows[2].text, "• Next (https://example.com)");
        assert_eq!(rows[3].kind, "code");
        assert_eq!(rows[3].text, "let x = 1;\n");
        assert_eq!(rows[3].language, "rust");
        let line = rows[3].code_lines.row_data(0).unwrap();
        assert_ne!(line.light, line.dark);
        assert_ne!(line.light, StyledText::from_plain_text("let x = 1;"));
    }
}
