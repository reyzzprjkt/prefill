use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

const CODE_BORDER_STYLE: Style = Style::new().fg(Color::DarkGray);
const CODE_TEXT_STYLE: Style = Style::new().fg(Color::Cyan);
const INLINE_CODE_STYLE: Style = Style::new().fg(Color::Cyan).bg(Color::Rgb(32, 36, 44));
const HEADING_STYLE: Style = Style::new().fg(Color::White).add_modifier(Modifier::BOLD);
const BULLET_STYLE: Style = Style::new().fg(Color::Yellow);

/// Renders a lightweight subset of Markdown into styled `ratatui` lines.
pub fn render_markdown(text: &str) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut in_code_block = false;

    for raw in text.lines() {
        let trimmed = raw.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if in_code_block {
                lines.push(Line::from(Span::styled("  └─", CODE_BORDER_STYLE)));
                in_code_block = false;
            } else {
                let lang = rest.trim();
                let label = if lang.is_empty() {
                    "  ┌─".to_string()
                } else {
                    format!("  ┌─ {lang}")
                };
                lines.push(Line::from(Span::styled(label, CODE_BORDER_STYLE)));
                in_code_block = true;
            }
            continue;
        }

        if in_code_block {
            lines.push(Line::from(vec![
                Span::styled("  │ ", CODE_BORDER_STYLE),
                Span::styled(raw.to_string(), CODE_TEXT_STYLE),
            ]));
            continue;
        }

        if let Some(heading) = strip_heading(trimmed) {
            lines.push(Line::from(parse_inline_spans(heading, HEADING_STYLE)));
            continue;
        }

        if let Some((indent, content)) = strip_bullet(raw) {
            let mut spans = Vec::with_capacity(4);
            if !indent.is_empty() {
                spans.push(Span::raw(indent.to_string()));
            }
            spans.push(Span::styled("• ", BULLET_STYLE));
            spans.extend(parse_inline_spans(content, Style::default()));
            lines.push(Line::from(spans));
            continue;
        }

        lines.push(Line::from(parse_inline_spans(raw, Style::default())));
    }

    if in_code_block {
        lines.push(Line::from(Span::styled("  └─", CODE_BORDER_STYLE)));
    }

    if lines.is_empty() {
        lines.push(Line::default());
    }

    lines
}

fn strip_heading(trimmed: &str) -> Option<&str> {
    trimmed
        .strip_prefix("### ")
        .or_else(|| trimmed.strip_prefix("## "))
        .or_else(|| trimmed.strip_prefix("# "))
}

fn strip_bullet(raw: &str) -> Option<(&str, &str)> {
    let indent_len = raw.len() - raw.trim_start().len();
    let indent = &raw[..indent_len];
    let rest = &raw[indent_len..];
    rest.strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .map(|content| (indent, content))
}

fn parse_inline_spans(line: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut buf = String::new();
    let mut rest = line;
    let mut bold = false;

    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            flush_span(&mut spans, &mut buf, current_style(base, bold));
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
            flush_span(&mut spans, &mut buf, current_style(base, bold));
            bold = !bold;
            rest = after;
            continue;
        }

        let mut chars = rest.chars();
        if let Some(ch) = chars.next() {
            buf.push(ch);
            rest = chars.as_str();
        }
    }

    flush_span(&mut spans, &mut buf, current_style(base, bold));
    spans
}

fn current_style(base: Style, bold: bool) -> Style {
    if bold {
        base.add_modifier(Modifier::BOLD)
    } else {
        base
    }
}

fn flush_span(spans: &mut Vec<Span<'static>>, buf: &mut String, style: Style) {
    if !buf.is_empty() {
        spans.push(Span::styled(std::mem::take(buf), style));
    }
}

#[cfg(test)]
mod tests {
    use ratatui::style::{Color, Modifier};

    use super::render_markdown;

    #[test]
    fn renders_fenced_code_blocks_including_unclosed() {
        let lines = render_markdown("```rust\nlet x = 1;\n```");
        assert_eq!(lines.len(), 3);
        assert!(lines[0].to_string().contains("rust"));
        assert_eq!(lines[1].spans[0].content, "  │ ");
        assert_eq!(lines[1].spans[1].content, "let x = 1;");
        assert_eq!(lines[1].spans[1].style.fg, Some(Color::Cyan));
        assert!(lines[2].to_string().contains("└─"));

        let unclosed = render_markdown("```\nfn main() {}");
        assert_eq!(unclosed.len(), 3);
        assert!(unclosed[2].to_string().contains("└─"));
    }

    #[test]
    fn renders_headings_and_bullets() {
        let lines = render_markdown("# Title\n## Sub\n### Leaf\n- one\n  * two");
        assert_eq!(lines.len(), 5);
        for line in &lines[..3] {
            assert!(line.spans[0].style.add_modifier.contains(Modifier::BOLD));
        }
        assert_eq!(lines[0].to_string(), "Title");
        assert_eq!(lines[1].to_string(), "Sub");
        assert_eq!(lines[2].to_string(), "Leaf");
        assert_eq!(lines[3].to_string(), "• one");
        assert_eq!(lines[4].to_string(), "  • two");
    }

    #[test]
    fn renders_inline_code_and_bold_spans() {
        let lines = render_markdown("Use `cargo test` for **fast** checks.");
        assert_eq!(lines.len(), 1);
        let spans = &lines[0].spans;
        assert_eq!(spans[0].content, "Use ");
        assert_eq!(spans[1].content, "cargo test");
        assert_eq!(spans[1].style.fg, Some(Color::Cyan));
        assert_eq!(spans[2].content, " for ");
        assert_eq!(spans[3].content, "fast");
        assert!(spans[3].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(spans[4].content, " checks.");
    }

    #[test]
    fn handles_unclosed_delimiters_and_utf8() {
        let lines = render_markdown("Unclosed `tick and **bold — café");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].to_string(), "Unclosed `tick and **bold — café");
    }
}
