use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use crate::engine::permissions::RiskLevel;
use crate::engine::state::AgentState;
use crate::tui::app::{AppState, FeedItem, PendingApproval};
use crate::tui::markdown::render_markdown;
use crate::types::ReasoningEffort;

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const HEADER_STYLE: Style = Style::new()
    .fg(Color::White)
    .bg(Color::Rgb(28, 34, 48))
    .add_modifier(Modifier::BOLD);
const STATUS_STYLE: Style = Style::new().fg(Color::Gray).bg(Color::Rgb(24, 26, 32));
const THINK_STYLE: Style = Style::new()
    .fg(Color::DarkGray)
    .add_modifier(Modifier::ITALIC);
const PROMPT_STYLE: Style = Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD);
const BOLD_WHITE: Style = Style::new().fg(Color::White).add_modifier(Modifier::BOLD);
const DIM_GRAY: Style = Style::new().fg(Color::DarkGray);

/// Draws the full-screen `ruy` TUI frame from immutable `AppState`.
pub fn draw(frame: &mut Frame<'_>, app: &AppState) {
    let ch = ((app.input.split('\n').count().clamp(1, 3)) + 2) as u16;
    let mut constraints = vec![Constraint::Length(1), Constraint::Min(4)];
    if app.pending_approval.is_some() {
        constraints.push(Constraint::Length(3));
    }
    constraints.extend([Constraint::Length(ch), Constraint::Length(1)]);

    let areas = Layout::vertical(constraints).split(frame.area());
    render_header(frame, areas[0], app);
    render_transcript(frame, areas[1], app);
    let mut next = 2;
    if let Some(approval) = &app.pending_approval {
        render_approval(frame, areas[next], approval);
        next += 1;
    }
    render_composer(frame, areas[next], app);
    render_status(frame, areas[next + 1], app);
}

fn render_header(frame: &mut Frame<'_>, area: Rect, app: &AppState) {
    let reasoning = match app.reasoning {
        ReasoningEffort::Off => "off",
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "medium",
        ReasoningEffort::High => "high",
    };
    let text = format!(
        " ruy {} · {}/{} · reasoning: {} · {}",
        env!("CARGO_PKG_VERSION"),
        app.provider,
        app.model,
        reasoning,
        app.workspace_name,
    );
    frame.render_widget(Paragraph::new(text).style(HEADER_STYLE), area);
}

fn render_transcript(frame: &mut Frame<'_>, area: Rect, app: &AppState) {
    let mut lines = Vec::new();
    if app.feed.is_empty() && app.streaming_text.is_empty() && app.streaming_thinking.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            "  Ready. Ask a question or describe a coding task.",
            DIM_GRAY,
        )));
    } else {
        for item in &app.feed {
            push_feed_item(&mut lines, item);
        }
        for line in app.streaming_thinking.lines() {
            lines.push(Line::from(Span::styled(format!("  ⋯ {line}"), THINK_STYLE)));
        }
        if !app.streaming_text.is_empty() {
            lines.extend(render_markdown(&app.streaming_text));
        }
    }

    let max_scroll =
        estimate_wrapped_lines(&lines, area.width.max(1) as usize).saturating_sub(area.height);
    let scroll_y = if app.auto_scroll {
        max_scroll
    } else {
        max_scroll.saturating_sub(app.scroll_offset)
    };
    let widget = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((scroll_y, 0));
    frame.render_widget(widget, area);
}

fn push_feed_item(lines: &mut Vec<Line<'static>>, item: &FeedItem) {
    match item {
        FeedItem::User(text) => {
            lines.push(Line::default());
            for (i, part) in text.lines().enumerate() {
                let prefix = if i == 0 { "› " } else { "  " };
                lines.push(Line::from(vec![
                    Span::styled(prefix, PROMPT_STYLE),
                    Span::styled(part.to_string(), BOLD_WHITE),
                ]));
            }
        }
        FeedItem::Assistant(text) => {
            lines.push(Line::default());
            lines.extend(render_markdown(text));
        }
        FeedItem::Thinking(text) => {
            for part in text.lines() {
                lines.push(Line::from(Span::styled(format!("  ⋯ {part}"), THINK_STYLE)));
            }
        }
        FeedItem::Tool {
            name,
            done,
            is_error,
            preview,
            ..
        } => {
            let (badge, color) = if !done {
                ("●", Color::Yellow)
            } else if *is_error {
                ("✗", Color::Red)
            } else {
                ("✓", Color::Green)
            };
            let mut spans = vec![
                Span::styled(format!("  {badge} "), Style::new().fg(color)),
                Span::styled(name.clone(), BOLD_WHITE),
            ];
            if !preview.is_empty() {
                spans.push(Span::styled(
                    format!("  {preview}"),
                    Style::new().fg(Color::Gray),
                ));
            }
            lines.push(Line::from(spans));
        }
        FeedItem::System(msg) => {
            lines.push(Line::from(Span::styled(format!("  [sys] {msg}"), DIM_GRAY)));
        }
    }
}

fn render_approval(frame: &mut Frame<'_>, area: Rect, approval: &PendingApproval) {
    let (badge, color) = match approval.risk {
        RiskLevel::Destructive => ("DESTRUCTIVE", Color::Red),
        RiskLevel::Write => ("WRITE", Color::Yellow),
        RiskLevel::ReadOnly => ("READ", Color::Cyan),
    };
    let line = Line::from(vec![
        Span::styled(
            format!("[{badge}] "),
            Style::new().fg(color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{}  ", approval.preview),
            Style::new().fg(Color::White),
        ),
        Span::styled(
            "[y] Approve  [n] Deny  [Esc] Cancel",
            Style::new().fg(Color::Gray),
        ),
    ]);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(color));
    frame.render_widget(Paragraph::new(line).block(block), area);
}

fn render_composer(frame: &mut Frame<'_>, area: Rect, app: &AppState) {
    let color = if app.pending_approval.is_some() {
        Color::DarkGray
    } else if app.is_busy() {
        Color::Yellow
    } else {
        Color::Cyan
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(color));
    let lines = if app.input.is_empty() {
        vec![Line::from(vec![
            Span::styled("› ", PROMPT_STYLE),
            Span::styled("Type a prompt… (/help, /clear, /quit)", DIM_GRAY),
        ])]
    } else {
        app.input
            .split('\n')
            .enumerate()
            .map(|(i, part)| {
                let prefix = if i == 0 { "› " } else { "  " };
                Line::from(vec![
                    Span::styled(prefix, PROMPT_STYLE),
                    Span::raw(part.to_string()),
                ])
            })
            .collect()
    };
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn render_status(frame: &mut Frame<'_>, area: Rect, app: &AppState) {
    let spin = SPINNER[(app.tick as usize) % SPINNER.len()];
    let state = match app.agent_state {
        AgentState::Idle => "Idle".to_string(),
        AgentState::Streaming => format!("{spin} Streaming"),
        AgentState::AwaitingApproval => format!("{spin} Awaiting approval"),
        AgentState::RunningTools => format!("{spin} Running tools"),
        AgentState::Compacting => format!("{spin} Compacting"),
        AgentState::Failed => "Failed".to_string(),
    };
    let count = app.total_usage.total();
    let tok = if count >= 1_000 {
        format!("{:.1}k", count as f64 / 1_000.0)
    } else {
        count.to_string()
    };
    let cache = app.total_usage.cache_hit_ratio() * 100.0;
    let tools = if app.tool_errors > 0 {
        format!("{} tools ({} err)", app.tool_calls, app.tool_errors)
    } else {
        format!("{} tools", app.tool_calls)
    };
    let scroll = if app.auto_scroll {
        "PgUp/Dn scroll"
    } else {
        "↑ scrolled (PgDn)"
    };
    let line = format!(
        " {state} · {tok} tok ({cache:.0}% cache) · {tools} · Enter send · {scroll} · Ctrl+C quit"
    );
    frame.render_widget(Paragraph::new(line).style(STATUS_STYLE), area);
}

fn estimate_wrapped_lines(lines: &[Line<'_>], width: usize) -> u16 {
    let total = lines.iter().fold(0usize, |acc, l| {
        let len = l.width();
        acc.saturating_add(if len == 0 { 1 } else { len.div_ceil(width) })
    });
    u16::try_from(total).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::draw;
    use crate::engine::permissions::RiskLevel;
    use crate::engine::state::{AgentEvent, AgentState};
    use crate::tui::app::AppState;
    use crate::types::ReasoningEffort;

    fn render_to_string(app: &AppState) -> String {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buf = terminal.backend().buffer();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn renders_idle_streaming_and_approval_without_panicking() {
        let mut app = AppState::new(
            "anthropic",
            "claude-sonnet-4-6",
            "prefill-ruy",
            ReasoningEffort::Medium,
        );
        let idle = render_to_string(&app);
        assert!(idle.contains("anthropic/claude-sonnet-4-6") && idle.contains("Idle"));

        app.handle_agent_event(AgentEvent::StateChanged(AgentState::Streaming));
        app.handle_agent_event(AgentEvent::ThinkingDelta("thinking...".into()));
        app.handle_agent_event(AgentEvent::TextDelta("Use `cargo test`".into()));
        let streaming = render_to_string(&app);
        assert!(streaming.contains("Streaming") && streaming.contains("cargo test"));

        app.handle_agent_event(AgentEvent::ApprovalRequired {
            id: "c1".into(),
            name: "edit_file".into(),
            risk: RiskLevel::Destructive,
            preview: "bash: rm -rf tmp".into(),
        });
        let approval = render_to_string(&app);
        assert!(approval.contains("DESTRUCTIVE") && approval.contains("[y] Approve"));
    }
}
