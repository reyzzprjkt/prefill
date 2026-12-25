use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::tui::theme::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_VIOLET, BG_CODE, BG_PILL, BORDER_DIM, TEXT_DIM, TEXT_PRIMARY,
    TEXT_SECONDARY,
};

const CODE_BORDER_STYLE: Style = Style::new().fg(BORDER_DIM);
const CODE_HEADER_STYLE: Style = Style::new().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD);
const CODE_TEXT_STYLE: Style = Style::new().fg(ACCENT_CYAN).bg(BG_CODE);
const INLINE_CODE_STYLE: Style = Style::new().fg(ACCENT_CYAN).bg(BG_PILL);
const H1_STYLE: Style = Style::new().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD);
const H2_STYLE: Style = Style::new().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD);
const H3_STYLE: Style = Style::new().fg(TEXT_PRIMARY).add_modifier(Modifier::BOLD);
const BULLET_STYLE: Style = Style::new().fg(ACCENT_AMBER);
const QUOTE_BAR_STYLE: Style = Style::new().fg(ACCENT_VIOLET);
const QUOTE_TEXT_STYLE: Style = Style::new()
    .fg(TEXT_SECONDARY)
    .add_modifier(Modifier::ITALIC);
const BODY_STYLE: Style = Style::new().fg(TEXT_PRIMARY);
const RULE_STYLE: Style = Style::new().fg(BORDER_DIM);

/// Renders a lightweight subset of Markdown into styled `ratatui` lines.
pub fn render_markdown(text: &str) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut in_code_block = false;

    for raw in text.lines() {
        let trimmed = raw.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if in_code_block {
                lines.push(Line::from(Span::styled(
                    "└────────────────────────",
                    CODE_BORDER_STYLE,
                )));
                in_code_block = false;
            } else {
                let lang = rest.trim();
                let mut spans = vec![Span::styled("┌─ ", CODE_BORDER_STYLE)];
                if lang.is_empty() {
                    spans.push(Span::styled("▪ code", CODE_HEADER_STYLE));
                } else {
                    spans.push(Span::styled(format!("▪ {lang}"), CODE_HEADER_STYLE));
                }
                spans.push(Span::styled(" ─────────────", CODE_BORDER_STYLE));
                lines.push(Line::from(spans));
                in_code_block = true;
            }
            continue;
        }

        if in_code_block {
            lines.push(Line::from(vec![
                Span::styled("│ ", CODE_BORDER_STYLE),
                Span::styled(raw.to_string(), CODE_TEXT_STYLE),
            ]));
            continue;
        }

        if is_horizontal_rule(trimmed) {
            lines.push(Line::from(Span::styled(
                "────────────────────────────",
                RULE_STYLE,
            )));
            continue;
        }

        if let Some((style, heading)) = strip_heading(trimmed) {
            lines.push(Line::from(parse_inline_spans(heading, style)));
            continue;
        }

        if let Some(quoted) = trimmed.strip_prefix("> ") {
            let mut spans = vec![Span::styled("┃ ", QUOTE_BAR_STYLE)];
            spans.extend(parse_inline_spans(quoted, QUOTE_TEXT_STYLE));
            lines.push(Line::from(spans));
            continue;
        }

        if let Some((indent, marker, content)) = strip_list_item(raw) {
            let mut spans = Vec::with_capacity(4);
            if !indent.is_empty() {
                spans.push(Span::raw(indent.to_string()));
            }
            spans.push(Span::styled(marker, BULLET_STYLE));
            spans.extend(parse_inline_spans(content, BODY_STYLE));
            lines.push(Line::from(spans));
            continue;
        }

        lines.push(Line::from(parse_inline_spans(raw, BODY_STYLE)));
    }

    if in_code_block {
        lines.push(Line::from(Span::styled(
            "└────────────────────────",
            CODE_BORDER_STYLE,
        )));
    }

    if lines.is_empty() {
        lines.push(Line::default());
    }

    lines
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    trimmed.len() >= 3
        && (trimmed.chars().all(|c| c == '-')
            || trimmed.chars().all(|c| c == '*')
            || trimmed.chars().all(|c| c == '_'))
}

fn strip_heading(trimmed: &str) -> Option<(Style, &str)> {
    if let Some(h) = trimmed.strip_prefix("### ") {
        Some((H3_STYLE, h))
    } else if let Some(h) = trimmed.strip_prefix("## ") {
        Some((H2_STYLE, h))
    } else {
        trimmed.strip_prefix("# ").map(|h| (H1_STYLE, h))
    }
}

fn strip_list_item(raw: &str) -> Option<(&str, String, &str)> {
    let indent_len = raw.len() - raw.trim_start().len();
    let indent = &raw[..indent_len];
    let rest = &raw[indent_len..];
    if let Some(content) = rest.strip_prefix("- ").or_else(|| rest.strip_prefix("* ")) {
        return Some((indent, "▪ ".to_string(), content));
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0
        && rest.len() > digits + 1
        && rest.as_bytes()[digits] == b'.'
        && rest.as_bytes()[digits + 1] == b' '
    {
        let marker = format!("{}. ", &rest[..digits]);
        return Some((indent, marker, &rest[digits + 2..]));
    }
    None
}

fn parse_inline_spans(line: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut buf = String::new();
    let mut rest = line;
    let mut bold = false;
    let mut italic = false;

    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            flush_span(&mut spans, &mut buf, current_style(base, bold, italic));
            let code = &after[..end];
            let style = if bold {
                INLINE_CODE_STYLE.add_modifier(Modifier::BOLD)
            } else {
                INLINE_CODE_STYLE
            };
            spans.push(Span::styled(code.to_string(), style));
            rest = &after[end + 1..];
            continue;
        }

        if let Some(after) = rest.strip_prefix("**")
            && (bold || after.contains("**"))
        {
            flush_span(&mut spans, &mut buf, current_style(base, bold, italic));
            bold = !bold;
            rest = after;
            continue;
        }

        if let Some(after) = rest.strip_prefix('*')
            && !after.starts_with('*')
            && (italic || after.contains('*'))
        {
            flush_span(&mut spans, &mut buf, current_style(base, bold, italic));
            italic = !italic;
            rest = after;
            continue;
        }

        let mut chars = rest.chars();
        if let Some(ch) = chars.next() {
            buf.push(ch);
            rest = chars.as_str();
        }
    }

    flush_span(&mut spans, &mut buf, current_style(base, bold, italic));
    if spans.is_empty() && !line.is_empty() {
        spans.push(Span::styled(line.to_string(), Style::new().fg(TEXT_DIM)));
    }
    spans
}

fn current_style(base: Style, bold: bool, italic: bool) -> Style {
    let mut style = base;
    if bold {
        style = style.add_modifier(Modifier::BOLD);
    }
    if italic {
        style = style.add_modifier(Modifier::ITALIC);
    }
    style
}

fn flush_span(spans: &mut Vec<Span<'static>>, buf: &mut String, style: Style) {
    if !buf.is_empty() {
        spans.push(Span::styled(std::mem::take(buf), style));
    }
}

#[cfg(test)]
mod tests {
    use ratatui::style::Modifier;

    use super::render_markdown;
    use crate::tui::theme::ACCENT_CYAN;

    #[test]
    fn renders_fenced_code_blocks_including_unclosed() {
        let lines = render_markdown("```rust\nlet x = 1;\n```");
        assert_eq!(lines.len(), 3);
        assert!(lines[0].to_string().contains("rust"));
        assert_eq!(lines[1].spans[0].content, "│ ");
        assert_eq!(lines[1].spans[1].content, "let x = 1;");
        assert_eq!(lines[1].spans[1].style.fg, Some(ACCENT_CYAN));
        assert!(lines[2].to_string().contains("└─"));

        let unclosed = render_markdown("```\nfn main() {}");
        assert_eq!(unclosed.len(), 3);
        assert!(unclosed[2].to_string().contains("└─"));
    }

    #[test]
    fn renders_headings_bullets_numbered_quotes_and_rules() {
        let lines =
            render_markdown("# Title\n## Sub\n### Leaf\n- one\n  * two\n1. first\n> note\n---");
        assert_eq!(lines.len(), 8);
        for line in &lines[..3] {
            assert!(line.spans[0].style.add_modifier.contains(Modifier::BOLD));
        }
        assert_eq!(lines[0].to_string(), "Title");
        assert_eq!(lines[3].to_string(), "▪ one");
        assert_eq!(lines[4].to_string(), "  ▪ two");
        assert_eq!(lines[5].to_string(), "1. first");
        assert_eq!(lines[6].to_string(), "┃ note");
        assert!(lines[7].to_string().contains("──"));
    }

    #[test]
    fn renders_inline_code_bold_and_italic_spans() {
        let lines = render_markdown("Use `cargo test` for **fast** *clean* checks.");
        assert_eq!(lines.len(), 1);
        let spans = &lines[0].spans;
        assert_eq!(spans[1].content, "cargo test");
        assert_eq!(spans[1].style.fg, Some(ACCENT_CYAN));
        assert_eq!(spans[3].content, "fast");
        assert!(spans[3].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(spans[5].content, "clean");
        assert!(spans[5].style.add_modifier.contains(Modifier::ITALIC));
    }

    #[test]
    fn handles_unclosed_delimiters_and_utf8() {
        let lines = render_markdown("Unclosed `tick and **bold — café");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].to_string(), "Unclosed `tick and **bold — café");
    }
}
