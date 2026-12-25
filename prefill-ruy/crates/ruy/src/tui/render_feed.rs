use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use crate::tui::app::{AppState, FeedItem};
use crate::tui::markdown::render_markdown;
use crate::tui::theme::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_MINT, ACCENT_ROSE, ACCENT_VIOLET, BG_CANVAS, BG_CARD,
    BG_PILL, BOLD_PRIMARY, BORDER_DIM, DIM_STYLE, PROMPT_STYLE, SECONDARY_STYLE, TEXT_PRIMARY,
    THINK_STYLE, format_duration, keycap, pixel_logo_lines, pixel_spinner, pixel_wave,
    streaming_cursor,
};

/// Renders either the Prefill pixel splash screen or the scrollable conversation feed.
pub fn render_transcript(frame: &mut Frame<'_>, area: Rect, app: &AppState) {
    if app.feed.is_empty() && app.streaming_text.is_empty() && app.streaming_thinking.is_empty() {
        app.max_scroll.set(0);
        render_welcome(frame, area, app);
        return;
    }

    let content_w = area.width.saturating_sub(2).max(1);
    let mut lines: Vec<Line<'static>> = Vec::new();
    for item in &app.feed {
        push_feed_item(&mut lines, item, app, content_w as usize);
    }

    if !app.streaming_thinking.is_empty() {
        push_streaming_thinking(&mut lines, app);
    }

    if !app.streaming_text.is_empty() {
        lines.push(Line::default());
        let mut md = render_markdown(&app.streaming_text);
        let cursor = streaming_cursor(app.tick);
        if let Some(last) = md.last_mut() {
            last.spans.push(cursor);
        } else {
            md.push(Line::from(cursor));
        }
        for mut line in md {
            line.spans.insert(0, Span::raw("  "));
            lines.push(line);
        }
    } else if app.is_busy() && app.streaming_thinking.is_empty() {
        lines.push(Line::default());
        let mut spans = vec![Span::raw("  ")];
        spans.extend(pixel_wave(app.tick, 8));
        spans.push(Span::styled("  working", DIM_STYLE));
        lines.push(Line::from(spans));
    }

    lines.push(Line::default());

    let total_rows = estimate_wrapped_lines(&lines, content_w as usize);
    let max_scroll = total_rows.saturating_sub(area.height);
    app.max_scroll.set(max_scroll);

    let scroll_y = if app.auto_scroll {
        max_scroll
    } else {
        max_scroll.saturating_sub(app.scroll_offset.min(max_scroll))
    };

    let feed_area = Rect::new(area.x, area.y, content_w, area.height);
    let widget = Paragraph::new(lines)
        .style(Style::new().bg(BG_CANVAS))
        .wrap(Wrap { trim: false })
        .scroll((scroll_y, 0));
    frame.render_widget(widget, feed_area);

    if max_scroll > 0 && area.width >= 4 {
        render_scrollbar(
            frame,
            Rect::new(area.x + area.width - 1, area.y, 1, area.height),
            scroll_y,
            max_scroll,
            total_rows,
        );
    }
}

fn render_scrollbar(
    frame: &mut Frame<'_>,
    area: Rect,
    scroll_y: u16,
    max_scroll: u16,
    total_rows: u16,
) {
    let h = area.height as usize;
    if h == 0 || max_scroll == 0 {
        return;
    }
    let thumb_h = ((h * h) / (total_rows.max(1) as usize)).clamp(1, h);
    let track_span = h.saturating_sub(thumb_h);
    let thumb_top = if track_span == 0 {
        0
    } else {
        ((scroll_y as usize) * track_span) / (max_scroll as usize)
    };
    let lines: Vec<Line<'static>> = (0..h)
        .map(|row| {
            if row >= thumb_top && row < thumb_top + thumb_h {
                Line::from(Span::styled("┃", Style::new().fg(ACCENT_CYAN)))
            } else {
                Line::from(Span::styled("│", Style::new().fg(Color::Rgb(28, 33, 44))))
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_welcome(frame: &mut Frame<'_>, area: Rect, app: &AppState) {
    let mut lines = Vec::new();
    let content_height: u16 = 13;
    let top_pad = area.height.saturating_sub(content_height) / 2;
    for _ in 0..top_pad {
        lines.push(Line::default());
    }

    lines.extend(pixel_logo_lines(app.tick));
    lines.push(Line::default());

    lines.push(Line::from(pixel_wave(app.tick, 10)));

    lines.push(Line::from(vec![
        Span::styled(
            format!(" {}/{} ", app.provider, app.model),
            Style::new().fg(ACCENT_CYAN).bg(BG_PILL),
        ),
        Span::raw("  "),
        Span::styled(
            format!(" {} ", app.workspace_name),
            Style::new().fg(TEXT_PRIMARY).bg(BG_PILL),
        ),
    ]));
    lines.push(Line::default());

    let mut row1 = Vec::new();
    row1.extend(keycap("^P", "palette"));
    row1.extend(keycap("Enter", "send / queue"));
    row1.extend(keycap("Alt+S", "steer"));
    lines.push(Line::from(row1));

    let mut row2 = Vec::new();
    row2.extend(keycap("/provider", "switch"));
    row2.extend(keycap("/model", "model"));
    row2.extend(keycap("/key", "API key"));
    lines.push(Line::from(row2));

    let widget = Paragraph::new(lines)
        .style(Style::new().bg(BG_CANVAS))
        .alignment(Alignment::Center);
    frame.render_widget(widget, area);
}

fn push_feed_item(
    lines: &mut Vec<Line<'static>>,
    item: &FeedItem,
    app: &AppState,
    content_w: usize,
) {
    match item {
        FeedItem::User(text) => {
            lines.push(Line::default());
            for (i, part) in text.lines().enumerate() {
                let prefix = if i == 0 { "› " } else { "  " };
                let used = 4 + part.chars().count();
                let pad = content_w.saturating_sub(used);
                lines.push(Line::from(vec![
                    Span::styled("┃ ", Style::new().fg(ACCENT_CYAN).bg(BG_CARD)),
                    Span::styled(prefix, PROMPT_STYLE.bg(BG_CARD)),
                    Span::styled(part.to_string(), BOLD_PRIMARY.bg(BG_CARD)),
                    Span::styled(" ".repeat(pad), Style::new().bg(BG_CARD)),
                ]));
            }
        }
        FeedItem::Steer(text) => {
            let used = 12 + text.chars().count();
            let pad = content_w.saturating_sub(used);
            lines.push(Line::from(vec![
                Span::styled("┃ ", Style::new().fg(ACCENT_VIOLET).bg(BG_CARD)),
                Span::styled(
                    " ↳ steer ",
                    Style::new()
                        .fg(ACCENT_VIOLET)
                        .bg(BG_PILL)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(" {text}"),
                    Style::new().fg(TEXT_PRIMARY).bg(BG_CARD),
                ),
                Span::styled(" ".repeat(pad), Style::new().bg(BG_CARD)),
            ]));
        }
        FeedItem::Assistant(text) => {
            lines.push(Line::default());
            for mut line in render_markdown(text) {
                line.spans.insert(0, Span::raw("  "));
                lines.push(line);
            }
        }
        FeedItem::Thinking(text) => {
            if app.show_thinking {
                lines.push(Line::from(Span::styled("  ▾ thought", THINK_STYLE)));
                for part in text.lines() {
                    lines.push(Line::from(Span::styled(format!("  ┊ {part}"), THINK_STYLE)));
                }
            } else {
                let chars = text.chars().count();
                lines.push(Line::from(vec![
                    Span::styled("  ▸ thought", Style::new().fg(ACCENT_VIOLET)),
                    Span::styled(format!(" · {chars} chars  (^T)"), DIM_STYLE),
                ]));
            }
        }
        FeedItem::Tool {
            name,
            done,
            is_error,
            preview,
            started_at,
            duration_ms,
            ..
        } => {
            let (badge, color) = if !done {
                (pixel_spinner(app.tick), ACCENT_AMBER)
            } else if *is_error {
                ("✗", ACCENT_ROSE)
            } else {
                ("✓", ACCENT_MINT)
            };
            let mut spans = vec![
                Span::styled("  │ ", Style::new().fg(BORDER_DIM)),
                Span::styled(format!("{badge} "), Style::new().fg(color)),
                Span::styled(name.clone(), BOLD_PRIMARY),
            ];
            if !preview.is_empty() {
                spans.push(Span::styled(format!("  {preview}"), SECONDARY_STYLE));
            }
            let elapsed =
                duration_ms.or_else(|| started_at.map(|s| s.elapsed().as_millis() as u64));
            if let Some(ms) = elapsed {
                spans.push(Span::styled(
                    format!("  {}", format_duration(ms)),
                    DIM_STYLE,
                ));
            }
            lines.push(Line::from(spans));
        }
        FeedItem::System(msg) => {
            for part in msg.lines() {
                lines.push(Line::from(vec![
                    Span::styled("  ▪ ", Style::new().fg(ACCENT_AMBER)),
                    Span::styled(part.to_string(), SECONDARY_STYLE),
                ]));
            }
        }
    }
}

fn push_streaming_thinking(lines: &mut Vec<Line<'static>>, app: &AppState) {
    let spin = pixel_spinner(app.tick);
    if app.show_thinking {
        lines.push(Line::from(Span::styled(
            format!("  {spin} thinking…"),
            Style::new().fg(ACCENT_VIOLET),
        )));
        for part in app.streaming_thinking.lines() {
            lines.push(Line::from(Span::styled(format!("  ┊ {part}"), THINK_STYLE)));
        }
    } else {
        let chars = app.streaming_thinking.chars().count();
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {spin} thinking…"),
                Style::new().fg(ACCENT_VIOLET),
            ),
            Span::styled(format!(" ({chars} chars · ^T)"), DIM_STYLE),
        ]));
    }
}

fn estimate_wrapped_lines(lines: &[Line<'_>], width: usize) -> u16 {
    let total = lines.iter().fold(0usize, |acc, l| {
        let len = l.width();
        acc.saturating_add(if len == 0 { 1 } else { len.div_ceil(width) })
    });
    u16::try_from(total).unwrap_or(u16::MAX)
}
