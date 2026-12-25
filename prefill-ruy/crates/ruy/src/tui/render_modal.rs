use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use crate::config_store::{load_env_map, preset_has_key};
use crate::tui::setup::{
    ActiveModal, filtered_models, filtered_palette, filtered_presets, filtered_search_presets,
};
use crate::tui::theme::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_MINT, ACCENT_VIOLET, BG_PILL, BG_SELECT, BG_SURFACE,
    BOLD_PRIMARY, BORDER_ACTIVE, BORDER_BUSY, DIM_STYLE, PROMPT_STYLE, SECONDARY_STYLE,
    TEXT_PRIMARY, keycap,
};

/// Renders the active floating modal with OpenCode's borderless `┃`-rail surface aesthetic.
pub(super) fn render_modal(frame: &mut Frame<'_>, modal: &ActiveModal) {
    match modal {
        ActiveModal::CommandPalette { query, selected } => {
            render_palette_modal(frame, query, *selected);
        }
        ActiveModal::ProviderPicker { query, selected } => {
            render_provider_modal(frame, query, *selected);
        }
        ActiveModal::WebSearchPicker { query, selected } => {
            render_web_modal(frame, query, *selected);
        }
        ActiveModal::ModelPicker {
            query,
            selected,
            suggestions,
        } => render_model_modal(frame, query, *selected, suggestions),
        ActiveModal::ApiKeyInput {
            provider_name,
            env_var,
            value,
            save_to_env,
            ..
        } => render_key_modal(frame, provider_name, env_var, value, *save_to_env),
    }
}

fn render_palette_modal(frame: &mut Frame<'_>, query: &str, selected: usize) {
    let list = filtered_palette(query);
    let mut lines = modal_search_header("COMMANDS", query, "Filter commands…", BORDER_ACTIVE);
    if list.is_empty() {
        lines.push(Line::from(vec![
            rail(BORDER_ACTIVE, BG_SURFACE),
            Span::styled("  No matching commands", DIM_STYLE.bg(BG_SURFACE)),
        ]));
    } else {
        for (i, cmd) in list.iter().take(10).enumerate() {
            let bg = if i == selected { BG_SELECT } else { BG_SURFACE };
            let marker = if i == selected { "▸ " } else { "  " };
            lines.push(Line::from(vec![
                rail(BORDER_ACTIVE, bg),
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
    }
    lines.push(modal_footer(
        BORDER_ACTIVE,
        &[("↑↓", "move"), ("Enter", "run"), ("Esc", "close")],
    ));
    render_box(frame, 68, list.len().clamp(1, 10) as u16 + 5, lines);
}

fn render_provider_modal(frame: &mut Frame<'_>, query: &str, selected: usize) {
    let env = load_env_map();
    let list = filtered_presets(query);
    let mut lines = modal_search_header(
        "PROVIDERS",
        query,
        "Type to filter providers…",
        BORDER_ACTIVE,
    );
    if list.is_empty() {
        lines.push(Line::from(vec![
            rail(BORDER_ACTIVE, BG_SURFACE),
            Span::styled("  No matching providers", DIM_STYLE.bg(BG_SURFACE)),
        ]));
    } else {
        for (i, p) in list.iter().take(11).enumerate() {
            let is_sel = i == selected;
            let bg = if is_sel { BG_SELECT } else { BG_SURFACE };
            let marker = if is_sel { "▸ " } else { "  " };
            let (badge, color) = if !p.key_required {
                ("local", ACCENT_CYAN)
            } else if preset_has_key(&env, p) {
                ("✓ ready", ACCENT_MINT)
            } else {
                ("▪ key", ACCENT_AMBER)
            };
            lines.push(Line::from(vec![
                rail(BORDER_ACTIVE, bg),
                Span::styled(marker, Style::new().fg(ACCENT_AMBER).bg(bg)),
                Span::styled(
                    format!("{:<14}", p.name),
                    Style::new()
                        .fg(ACCENT_CYAN)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("{:<28}", p.default_model), SECONDARY_STYLE.bg(bg)),
                Span::styled(format!(" {badge} "), Style::new().fg(color).bg(bg)),
            ]));
        }
    }
    lines.push(modal_footer(
        BORDER_ACTIVE,
        &[("↑↓", "move"), ("Enter", "select"), ("Esc", "close")],
    ));
    render_box(frame, 66, list.len().clamp(1, 11) as u16 + 5, lines);
}

fn render_web_modal(frame: &mut Frame<'_>, query: &str, selected: usize) {
    let env = load_env_map();
    let list = filtered_search_presets(query);
    let height = (list.len().clamp(1, 6) as u16 + 5).min(frame.area().height.saturating_sub(2));
    let width = 68u16.min(frame.area().width.saturating_sub(4));
    let area = centered_rect(frame.area(), width, height);
    frame.render_widget(Clear, area);

    let mut lines = modal_search_header(
        "INTERNET SEARCH",
        query,
        "Pick search API (/web off to disable)…",
        BORDER_ACTIVE,
    );
    for (i, p) in list.iter().enumerate() {
        let bg = if i == selected { BG_SELECT } else { BG_SURFACE };
        let marker = if i == selected { "▸ " } else { "  " };
        let has_key = env.get(p.env_var).is_some_and(|v| !v.trim().is_empty());
        let (badge, color) = if has_key {
            ("✓ ready", ACCENT_MINT)
        } else {
            ("▪ key", ACCENT_AMBER)
        };
        lines.push(Line::from(vec![
            rail(BORDER_ACTIVE, bg),
            Span::styled(marker, Style::new().fg(ACCENT_AMBER).bg(bg)),
            Span::styled(
                format!("{:<10}", p.name),
                Style::new()
                    .fg(ACCENT_CYAN)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{:<40}", p.description), SECONDARY_STYLE.bg(bg)),
            Span::styled(format!(" {badge} "), Style::new().fg(color).bg(bg)),
        ]));
    }
    lines.push(modal_footer(
        BORDER_ACTIVE,
        &[("↑↓", "move"), ("Enter", "select"), ("Esc", "close")],
    ));
    frame.render_widget(
        Paragraph::new(lines).style(Style::new().bg(BG_SURFACE)),
        area,
    );
}

fn render_model_modal(frame: &mut Frame<'_>, query: &str, selected: usize, suggestions: &[&str]) {
    let list = filtered_models(query, suggestions);
    let rows = list.len().max(1);
    let height = (rows as u16 + 5).min(frame.area().height.saturating_sub(2));
    let width = 62u16.min(frame.area().width.saturating_sub(4));
    let area = centered_rect(frame.area(), width, height);
    frame.render_widget(Clear, area);

    let mut lines = modal_search_header(
        "MODELS",
        query,
        "Filter or type any model ID…",
        BORDER_ACTIVE,
    );
    if list.is_empty() {
        lines.push(Line::from(vec![
            rail(BORDER_ACTIVE, BG_SELECT),
            Span::styled("▸ ", Style::new().fg(ACCENT_AMBER).bg(BG_SELECT)),
            Span::styled(
                format!("Use custom model: {query}"),
                Style::new().fg(ACCENT_CYAN).bg(BG_SELECT),
            ),
        ]));
    } else {
        for (i, model) in list.iter().enumerate() {
            let is_sel = i == selected;
            let bg = if is_sel { BG_SELECT } else { BG_SURFACE };
            let marker = if is_sel { "▸ " } else { "  " };
            lines.push(Line::from(vec![
                rail(BORDER_ACTIVE, bg),
                Span::styled(marker, Style::new().fg(ACCENT_AMBER).bg(bg)),
                Span::styled((*model).to_string(), Style::new().fg(TEXT_PRIMARY).bg(bg)),
            ]));
        }
    }
    lines.push(modal_footer(
        BORDER_ACTIVE,
        &[("↑↓", "move"), ("Enter", "apply"), ("Esc", "close")],
    ));
    frame.render_widget(
        Paragraph::new(lines).style(Style::new().bg(BG_SURFACE)),
        area,
    );
}

fn render_key_modal(
    frame: &mut Frame<'_>,
    provider_name: &str,
    env_var: &str,
    value: &str,
    save_to_env: bool,
) {
    let width = 64u16.min(frame.area().width.saturating_sub(4));
    let height = 7u16.min(frame.area().height.saturating_sub(2));
    let area = centered_rect(frame.area(), width, height);
    frame.render_widget(Clear, area);

    let masked = if value.is_empty() {
        "Paste or type API key…".to_string()
    } else {
        "•".repeat(value.chars().count().min(36))
    };
    let mask_style = if value.is_empty() {
        DIM_STYLE.bg(BG_SURFACE)
    } else {
        Style::new().fg(ACCENT_AMBER).bg(BG_SURFACE)
    };
    let save_box = if save_to_env {
        "[✓] Save to ~/.config/ruy/.env (chmod 0600)"
    } else {
        "[ ] Session only (not written to disk)"
    };

    let lines = vec![
        Line::from(vec![
            rail(BORDER_BUSY, BG_SURFACE),
            Span::styled("API KEY", BOLD_PRIMARY.bg(BG_SURFACE)),
            Span::raw("  "),
            Span::styled(
                format!(" {provider_name} "),
                Style::new()
                    .fg(ACCENT_CYAN)
                    .bg(BG_PILL)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("  {env_var}"), DIM_STYLE.bg(BG_SURFACE)),
        ]),
        Line::from(rail(BORDER_BUSY, BG_SURFACE)),
        Line::from(vec![
            rail(BORDER_BUSY, BG_SURFACE),
            Span::styled("› ", PROMPT_STYLE.bg(BG_SURFACE)),
            Span::styled(masked, mask_style),
            Span::styled("█", Style::new().fg(ACCENT_AMBER).bg(BG_SURFACE)),
        ]),
        Line::from(vec![
            rail(BORDER_BUSY, BG_SURFACE),
            Span::styled(save_box, Style::new().fg(ACCENT_VIOLET).bg(BG_SURFACE)),
        ]),
        Line::from(rail(BORDER_BUSY, BG_SURFACE)),
        modal_footer(
            BORDER_BUSY,
            &[
                ("Enter", "activate"),
                ("Tab", "toggle save"),
                ("Esc", "cancel"),
            ],
        ),
    ];
    frame.render_widget(
        Paragraph::new(lines).style(Style::new().bg(BG_SURFACE)),
        area,
    );
}

fn rail(color: ratatui::style::Color, bg: ratatui::style::Color) -> Span<'static> {
    Span::styled("┃ ", Style::new().fg(color).bg(bg))
}

fn modal_search_header(
    title: &'static str,
    query: &str,
    placeholder: &'static str,
    color: ratatui::style::Color,
) -> Vec<Line<'static>> {
    let input_span = if query.is_empty() {
        Span::styled(placeholder, DIM_STYLE.bg(BG_SURFACE))
    } else {
        Span::styled(query.to_string(), BOLD_PRIMARY.bg(BG_SURFACE))
    };
    vec![
        Line::from(vec![
            rail(color, BG_SURFACE),
            Span::styled(title, BOLD_PRIMARY.bg(BG_SURFACE)),
        ]),
        Line::from(vec![
            rail(color, BG_SURFACE),
            Span::styled("› ", PROMPT_STYLE.bg(BG_SURFACE)),
            input_span,
            Span::styled("█", Style::new().fg(color).bg(BG_SURFACE)),
        ]),
        Line::from(vec![
            rail(color, BG_SURFACE),
            Span::styled(
                "────────────────────────────────────────────────────────",
                DIM_STYLE.bg(BG_SURFACE),
            ),
        ]),
    ]
}

fn modal_footer(
    color: ratatui::style::Color,
    hints: &[(&'static str, &'static str)],
) -> Line<'static> {
    let mut spans = vec![rail(color, BG_SURFACE)];
    for &(k, label) in hints {
        spans.extend(keycap(k, label));
    }
    Line::from(spans)
}

fn render_box(frame: &mut Frame<'_>, max_w: u16, desired_h: u16, lines: Vec<Line<'static>>) {
    let w = max_w.min(frame.area().width.saturating_sub(4));
    let h = desired_h.min(frame.area().height.saturating_sub(2));
    let area = centered_rect(frame.area(), w, h);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines).style(Style::new().bg(BG_SURFACE)),
        area,
    );
}

fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    Rect::new(x, y, width.min(area.width), height.min(area.height))
}
