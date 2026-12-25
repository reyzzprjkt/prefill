use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use crate::engine::permissions::RiskLevel;
use crate::tui::app::{AppState, PendingApproval};
use crate::tui::commands::SlashCommand;
use crate::tui::theme::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_ROSE, BG_CANVAS, BG_CARD, BG_PILL, BG_SELECT, BG_SURFACE,
    BOLD_PRIMARY, BORDER_ACTIVE, BORDER_BUSY, BORDER_DIM, BORDER_STEER, DIM_STYLE, PROMPT_STYLE,
    SECONDARY_STYLE, TEXT_PRIMARY, keycap,
};

/// Floating `/` command autocomplete rendered above the composer without shifting layout.
pub(super) fn render_command_popup(
    frame: &mut Frame<'_>,
    area: Rect,
    matches: &[&SlashCommand],
    selected: usize,
) {
    frame.render_widget(Clear, area);
    let chosen = selected.min(matches.len().saturating_sub(1));
    let mut lines = vec![Line::from(vec![
        Span::styled("┃ ", Style::new().fg(BORDER_ACTIVE).bg(BG_SURFACE)),
        Span::styled(
            "commands",
            Style::new()
                .fg(ACCENT_CYAN)
                .bg(BG_SURFACE)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "  ↑↓ select · Tab complete · Enter run",
            DIM_STYLE.bg(BG_SURFACE),
        ),
    ])];

    for (i, cmd) in matches.iter().take(7).enumerate() {
        let is_sel = i == chosen;
        let bg = if is_sel { BG_SELECT } else { BG_SURFACE };
        let marker = if is_sel { "▸ " } else { "  " };
        lines.push(Line::from(vec![
            Span::styled("┃ ", Style::new().fg(BORDER_ACTIVE).bg(bg)),
            Span::styled(marker, Style::new().fg(ACCENT_AMBER).bg(bg)),
            Span::styled(
                format!("{:<24}", cmd.usage),
                Style::new()
                    .fg(ACCENT_CYAN)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(cmd.description, Style::new().fg(TEXT_PRIMARY).bg(bg)),
        ]));
    }
    frame.render_widget(
        Paragraph::new(lines).style(Style::new().bg(BG_SURFACE)),
        area,
    );
}

/// Sleek left-accented queue tray rendered above the composer when follow-ups are queued.
pub(super) fn render_queue_tray(frame: &mut Frame<'_>, area: Rect, app: &AppState) {
    let mut lines = vec![Line::from(vec![
        Span::styled("┃ ", Style::new().fg(BORDER_BUSY).bg(BG_CARD)),
        Span::styled(
            format!("queued ({})", app.queue.len()),
            Style::new()
                .fg(ACCENT_AMBER)
                .bg(BG_CARD)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  Alt+↑ edit · /queue clear", DIM_STYLE.bg(BG_CARD)),
    ])];

    for (i, item) in app.queue.iter().take(3).enumerate() {
        let preview = item.lines().next().unwrap_or("");
        lines.push(Line::from(vec![
            Span::styled("┃ ", Style::new().fg(BORDER_BUSY).bg(BG_CARD)),
            Span::styled(
                format!(" {} ", i + 1),
                Style::new().fg(ACCENT_AMBER).bg(BG_PILL),
            ),
            Span::styled(format!(" {preview}"), SECONDARY_STYLE.bg(BG_CARD)),
        ]));
    }
    frame.render_widget(Paragraph::new(lines).style(Style::new().bg(BG_CARD)), area);
}

/// Crisp left-accented approval strip for Write / Destructive tool calls.
pub(super) fn render_approval(frame: &mut Frame<'_>, area: Rect, approval: &PendingApproval) {
    let (badge, color) = match approval.risk {
        RiskLevel::Destructive => ("DESTRUCTIVE", ACCENT_ROSE),
        RiskLevel::Write => ("WRITE", ACCENT_AMBER),
        RiskLevel::ReadOnly => ("READ", ACCENT_CYAN),
    };
    let mut row2 = vec![Span::styled("┃   ", Style::new().fg(color).bg(BG_SURFACE))];
    row2.extend(keycap("y", "Approve"));
    row2.extend(keycap("n", "Deny"));
    row2.extend(keycap("Esc", "Cancel"));

    let lines = vec![
        Line::from(vec![
            Span::styled("┃ ", Style::new().fg(color).bg(BG_SURFACE)),
            Span::styled(
                format!(" {badge} "),
                Style::new()
                    .fg(BG_CANVAS)
                    .bg(color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  {}", approval.preview),
                BOLD_PRIMARY.bg(BG_SURFACE),
            ),
        ]),
        Line::from(row2),
        Line::from(Span::styled("┃", Style::new().fg(color).bg(BG_SURFACE))),
    ];
    frame.render_widget(
        Paragraph::new(lines).style(Style::new().bg(BG_SURFACE)),
        area,
    );
}

/// Borderless OpenCode-style surface composer with left `┃` accent rail and blinking pixel cursor.
pub(super) fn render_composer(frame: &mut Frame<'_>, area: Rect, app: &AppState) {
    let rail_color = if app.pending_approval.is_some() {
        BORDER_DIM
    } else if app.is_busy() {
        if app.pending_steers > 0 {
            BORDER_STEER
        } else {
            BORDER_BUSY
        }
    } else {
        BORDER_ACTIVE
    };
    let rail = Span::styled("┃ ", Style::new().fg(rail_color).bg(BG_SURFACE));
    let cursor_glyph = if (app.tick / 12).is_multiple_of(2) {
        "█"
    } else {
        "▌"
    };

    let mut lines = vec![Line::from(rail.clone())];
    if app.input.is_empty() {
        let placeholder = if app.is_busy() {
            "Queue next prompt (Enter) or steer active run (Alt+S)…"
        } else {
            "Ask anything, or press / for commands…"
        };
        lines.push(Line::from(vec![
            rail.clone(),
            Span::styled("› ", PROMPT_STYLE.bg(BG_SURFACE)),
            Span::styled(cursor_glyph, Style::new().fg(rail_color).bg(BG_SURFACE)),
            Span::styled(format!(" {placeholder}"), DIM_STYLE.bg(BG_SURFACE)),
        ]));
    } else {
        for line in build_cursor_lines(&app.input, app.cursor, rail_color, cursor_glyph) {
            let mut spans = vec![rail.clone()];
            spans.extend(line.spans);
            lines.push(Line::from(spans));
        }
    }
    lines.push(Line::from(rail));

    frame.render_widget(
        Paragraph::new(lines).style(Style::new().bg(BG_SURFACE)),
        area,
    );
}

fn build_cursor_lines(
    input: &str,
    cursor: usize,
    cursor_color: Color,
    cursor_glyph: &'static str,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut offset = 0usize;
    let clamped = cursor.min(input.len());

    for (i, part) in input.split('\n').enumerate() {
        let prefix = if i == 0 { "› " } else { "  " };
        let line_end = offset + part.len();
        let mut spans = vec![Span::styled(prefix, PROMPT_STYLE.bg(BG_SURFACE))];

        if clamped >= offset && clamped <= line_end {
            let rel = clamped - offset;
            let before = &part[..rel];
            let after = &part[rel..];
            if !before.is_empty() {
                spans.push(Span::styled(
                    before.to_string(),
                    Style::new().fg(TEXT_PRIMARY).bg(BG_SURFACE),
                ));
            }
            let mut chars = after.chars();
            if let Some(ch) = chars.next() {
                spans.push(Span::styled(
                    ch.to_string(),
                    Style::new().fg(BG_CANVAS).bg(cursor_color),
                ));
                let rest = chars.as_str();
                if !rest.is_empty() {
                    spans.push(Span::styled(
                        rest.to_string(),
                        Style::new().fg(TEXT_PRIMARY).bg(BG_SURFACE),
                    ));
                }
            } else {
                spans.push(Span::styled(
                    cursor_glyph,
                    Style::new().fg(cursor_color).bg(BG_SURFACE),
                ));
            }
        } else {
            spans.push(Span::styled(
                part.to_string(),
                Style::new().fg(TEXT_PRIMARY).bg(BG_SURFACE),
            ));
        }

        lines.push(Line::from(spans));
        offset = line_end + 1;
    }
    lines
}
