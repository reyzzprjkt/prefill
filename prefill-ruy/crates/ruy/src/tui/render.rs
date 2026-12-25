use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use crate::engine::state::AgentState;
use crate::tui::app::AppState;
use crate::tui::commands::matching_commands;
use crate::tui::render_feed::render_transcript;
use crate::tui::render_modal::render_modal;
use crate::tui::render_panels::{
    render_approval, render_command_popup, render_composer, render_queue_tray,
};
use crate::tui::theme::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_MINT, ACCENT_ROSE, ACCENT_VIOLET, BG_CANVAS, BG_PILL,
    BOLD_PRIMARY, DIM_STYLE, SECONDARY_STYLE, format_duration, format_tokens, pixel_meter,
    pixel_spinner,
};
use crate::types::ReasoningEffort;

const MAX_CONTENT_WIDTH: u16 = 104;
const HAIRLINE_COLOR: Color = Color::Rgb(30, 35, 48);

/// Draws the full-screen OpenCode-inspired, Prefill-pixelated `ruy` TUI frame.
pub fn draw(frame: &mut Frame<'_>, app: &AppState) {
    let area = frame.area();
    frame.render_widget(Block::default().style(Style::new().bg(BG_CANVAS)), area);

    let col = centered_column(area);
    let queue_h = if app.queue.is_empty() {
        0
    } else {
        (app.queue.len().min(3) + 1) as u16
    };
    let input_lines = app.input.split('\n').count().clamp(1, 5) as u16;
    let composer_h = input_lines + 2; // 1-row top & bottom inner breathing room

    let mut constraints = vec![
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(4),
    ];
    if queue_h > 0 {
        constraints.push(Constraint::Length(queue_h));
    }
    if app.pending_approval.is_some() {
        constraints.push(Constraint::Length(3));
    }
    constraints.extend([Constraint::Length(composer_h), Constraint::Length(1)]);

    let rows = Layout::vertical(constraints).split(col);
    render_header(frame, rows[0], app);
    render_hairline(frame, rows[1]);
    render_transcript(frame, rows[2], app);

    let mut next = 3;
    if queue_h > 0 {
        render_queue_tray(frame, rows[next], app);
        next += 1;
    }
    if let Some(approval) = &app.pending_approval {
        render_approval(frame, rows[next], approval);
        next += 1;
    }
    let composer_area = rows[next];
    render_composer(frame, composer_area, app);
    render_footer(frame, rows[next + 1], app);

    // Floating `/` autocomplete anchored cleanly above the composer (no layout jump).
    let cmd_matches = matching_commands(&app.input);
    if !cmd_matches.is_empty() && app.modal.is_none() {
        let h = (cmd_matches.len().min(7) + 2) as u16;
        let y = composer_area.y.saturating_sub(h);
        let popup_area = Rect::new(composer_area.x, y, composer_area.width, h);
        render_command_popup(frame, popup_area, &cmd_matches, app.cmd_selected);
    }

    if let Some(modal) = &app.modal {
        render_modal(frame, modal);
    }
}

fn centered_column(area: Rect) -> Rect {
    if area.width > MAX_CONTENT_WIDTH + 4 {
        let x = area.x + (area.width - MAX_CONTENT_WIDTH) / 2;
        Rect::new(x, area.y, MAX_CONTENT_WIDTH, area.height)
    } else if area.width > 4 {
        Rect::new(area.x + 1, area.y, area.width - 2, area.height)
    } else {
        area
    }
}

fn render_hairline(frame: &mut Frame<'_>, area: Rect) {
    let line = "─".repeat(area.width as usize);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            line,
            Style::new().fg(HAIRLINE_COLOR),
        ))),
        area,
    );
}

fn render_header(frame: &mut Frame<'_>, area: Rect, app: &AppState) {
    let ratio = if app.context_limit == 0 {
        0.0
    } else {
        app.total_usage.total() as f64 / app.context_limit as f64
    };
    let mut left = vec![
        Span::styled(
            "▌",
            Style::new().fg(ACCENT_AMBER).add_modifier(Modifier::BOLD),
        ),
        Span::styled("ruy", BOLD_PRIMARY),
        Span::styled(format!("  {} ", app.workspace_name), DIM_STYLE),
    ];

    let tok = format_tokens(app.total_usage.total());
    let mut right = Vec::new();
    right.extend(pixel_meter(ratio, 6));
    right.push(Span::styled(
        format!(" {:>2.0}% · {tok} tok  ", (ratio * 100.0).min(100.0)),
        DIM_STYLE,
    ));
    right.push(Span::styled(
        " ^P ",
        Style::new().fg(ACCENT_CYAN).bg(BG_PILL),
    ));

    let left_w: usize = left.iter().map(Span::width).sum();
    let right_w: usize = right.iter().map(Span::width).sum();
    let pad = (area.width as usize).saturating_sub(left_w + right_w);
    if pad > 0 {
        left.push(Span::raw(" ".repeat(pad)));
    }
    left.extend(right);
    frame.render_widget(
        Paragraph::new(Line::from(left)).style(Style::new().bg(BG_CANVAS)),
        area,
    );
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, app: &AppState) {
    let spin = pixel_spinner(app.tick);
    let elapsed = app
        .run_started_at
        .map(|s| format!(" {}", format_duration(s.elapsed().as_millis() as u64)))
        .unwrap_or_default();

    let (state_text, state_color) = match app.agent_state {
        AgentState::Idle => ("▪ ready".to_string(), ACCENT_MINT),
        AgentState::Streaming => (format!("{spin} streaming{elapsed}"), ACCENT_AMBER),
        AgentState::AwaitingApproval => (format!("{spin} approval{elapsed}"), ACCENT_ROSE),
        AgentState::RunningTools => (format!("{spin} tools{elapsed}"), ACCENT_CYAN),
        AgentState::Compacting => (format!("{spin} compacting{elapsed}"), ACCENT_VIOLET),
        AgentState::Failed => ("✗ error".to_string(), ACCENT_ROSE),
    };

    let reasoning = match app.reasoning {
        ReasoningEffort::Off => "off",
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "med",
        ReasoningEffort::High => "high",
    };

    let mut spans = vec![Span::styled(
        state_text,
        Style::new().fg(state_color).add_modifier(Modifier::BOLD),
    )];

    spans.push(Span::styled("  ·  ", DIM_STYLE));
    spans.push(Span::styled(
        app.model.clone(),
        Style::new().fg(ACCENT_CYAN),
    ));
    spans.push(Span::styled(format!(" ({})", app.provider), DIM_STYLE));
    spans.push(Span::styled(
        format!("  ◈ {reasoning}"),
        Style::new().fg(ACCENT_VIOLET),
    ));
    if let Some(web) = &app.web_provider {
        spans.push(Span::styled(
            format!("  ◎ {web}"),
            Style::new().fg(ACCENT_MINT),
        ));
    }

    let right_span = if let Some((toast, _)) = &app.toast {
        Span::styled(format!("▪ {toast}"), Style::new().fg(ACCENT_AMBER))
    } else if !app.auto_scroll {
        Span::styled("↑ scrolled · ^G bottom", Style::new().fg(ACCENT_AMBER))
    } else if app.is_busy() {
        Span::styled("Enter queue · Alt+S steer · Esc stop", SECONDARY_STYLE)
    } else {
        Span::styled("Shift+Tab reason · / cmds · ^P palette", DIM_STYLE)
    };

    let left_w: usize = spans.iter().map(Span::width).sum();
    let pad = (area.width as usize).saturating_sub(left_w + right_span.width());
    if pad > 0 {
        spans.push(Span::raw(" ".repeat(pad)));
    }
    spans.push(right_span);
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::new().bg(BG_CANVAS)),
        area,
    );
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
        let mut terminal = Terminal::new(TestBackend::new(110, 32)).unwrap();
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
    fn renders_splash_streaming_queue_commands_and_approval() {
        let mut app = AppState::new(
            "anthropic",
            "claude-sonnet-4-6",
            "prefill-ruy",
            ReasoningEffort::Medium,
        );
        let idle = render_to_string(&app);
        assert!(idle.contains("claude-sonnet-4-6") && idle.contains("ready"));

        app.input = "/st".into();
        app.cursor = 3;
        let popup = render_to_string(&app);
        assert!(popup.contains("/steer"));

        app.input.clear();
        app.cursor = 0;
        app.queue.push_back("Next task".into());
        app.handle_agent_event(AgentEvent::StateChanged(AgentState::Streaming));
        app.handle_agent_event(AgentEvent::ThinkingDelta("thinking...".into()));
        app.handle_agent_event(AgentEvent::TextDelta("Use `cargo test`".into()));
        let streaming = render_to_string(&app);
        assert!(streaming.contains("streaming") && streaming.contains("queued (1)"));

        app.handle_agent_event(AgentEvent::ApprovalRequired {
            id: "c1".into(),
            name: "edit_file".into(),
            risk: RiskLevel::Destructive,
            preview: "bash: rm -rf tmp".into(),
        });
        let approval = render_to_string(&app);
        assert!(approval.contains("DESTRUCTIVE") && approval.contains("Approve"));

        app.open_command_palette();
        assert!(render_to_string(&app).contains("COMMANDS"));
        app.open_provider_modal();
        assert!(render_to_string(&app).contains("PROVIDERS"));
        app.open_model_modal();
        assert!(render_to_string(&app).contains("MODELS"));
        app.open_key_modal("anthropic");
        assert!(render_to_string(&app).contains("API KEY"));
    }
}
