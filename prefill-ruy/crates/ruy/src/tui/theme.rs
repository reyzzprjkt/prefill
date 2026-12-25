use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// Prefill pixelated dark palette inspired by OpenCode's crisp visual hierarchy.
pub const BG_CANVAS: Color = Color::Rgb(12, 14, 19);
pub const BG_SURFACE: Color = Color::Rgb(20, 23, 31);
pub const BG_CARD: Color = Color::Rgb(17, 20, 27);
pub const BG_PILL: Color = Color::Rgb(30, 35, 48);
pub const BG_CODE: Color = Color::Rgb(16, 19, 26);
pub const BG_SELECT: Color = Color::Rgb(34, 42, 58);

pub const BORDER_DIM: Color = Color::Rgb(42, 49, 64);
pub const BORDER_ACTIVE: Color = Color::Rgb(86, 211, 224);
pub const BORDER_BUSY: Color = Color::Rgb(255, 176, 72);
pub const BORDER_STEER: Color = Color::Rgb(192, 132, 252);

pub const ACCENT_AMBER: Color = Color::Rgb(255, 176, 72);
pub const ACCENT_CYAN: Color = Color::Rgb(86, 211, 224);
pub const ACCENT_MINT: Color = Color::Rgb(110, 231, 160);
pub const ACCENT_ROSE: Color = Color::Rgb(255, 107, 129);
pub const ACCENT_VIOLET: Color = Color::Rgb(192, 132, 252);

pub const TEXT_PRIMARY: Color = Color::Rgb(235, 240, 248);
pub const TEXT_SECONDARY: Color = Color::Rgb(156, 168, 188);
pub const TEXT_DIM: Color = Color::Rgb(96, 108, 128);

pub const THINK_STYLE: Style = Style::new().fg(TEXT_DIM).add_modifier(Modifier::ITALIC);
pub const PROMPT_STYLE: Style = Style::new().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD);
pub const BOLD_PRIMARY: Style = Style::new().fg(TEXT_PRIMARY).add_modifier(Modifier::BOLD);
pub const DIM_STYLE: Style = Style::new().fg(TEXT_DIM);
pub const SECONDARY_STYLE: Style = Style::new().fg(TEXT_SECONDARY);
pub const KEYCAP_STYLE: Style = Style::new()
    .fg(TEXT_PRIMARY)
    .bg(BG_PILL)
    .add_modifier(Modifier::BOLD);

const PIXEL_SPIN: &[&str] = &["▖", "▘", "▝", "▗"];

const LOGO_ROWS: &[&str] = &[
    "██████╗  ██╗   ██╗ ██╗   ██╗",
    "██╔══██╗ ██║   ██║ ╚██╗ ██╔╝",
    "██████╔╝ ██║   ██║  ╚████╔╝ ",
    "██╔══██╗ ██║   ██║   ╚██╔╝  ",
    "██║  ██║ ╚██████╔╝    ██║   ",
    "╚═╝  ╚═╝  ╚═════╝     ╚═╝   ",
];

/// Smooth symmetric 4-frame quadrant pixel spinner (~8 FPS).
pub fn pixel_spinner(tick: u64) -> &'static str {
    PIXEL_SPIN[((tick / 4) as usize) % PIXEL_SPIN.len()]
}

/// Sleek OpenCode-style ping-pong pixel scanner (`■■■■■■`) with smooth RGB luminance trail.
pub fn pixel_wave(tick: u64, width: usize) -> Vec<Span<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let span = width.saturating_sub(1).max(1);
    let cycle = span * 2;
    let step = ((tick / 2) as usize) % cycle;
    let head = if step <= span { step } else { cycle - step };

    (0..width)
        .map(|i| {
            let color = match head.abs_diff(i) {
                0 => Color::Rgb(255, 196, 108),
                1 => Color::Rgb(186, 134, 72),
                2 => Color::Rgb(96, 78, 58),
                _ => Color::Rgb(40, 46, 60),
            };
            Span::styled("■", Style::new().fg(color))
        })
        .collect()
}

/// Subtle streaming cursor span that pulses softly in RGB without glyph jitter.
pub fn streaming_cursor(tick: u64) -> Span<'static> {
    let color = match ((tick / 4) as usize) % 4 {
        0 | 1 => ACCENT_CYAN,
        2 => Color::Rgb(54, 130, 146),
        _ => Color::Rgb(36, 68, 82),
    };
    Span::styled("▎", Style::new().fg(color))
}

/// Chunky pixel progress meter (`▓▓▓░░░`) for context window utilization.
pub fn pixel_meter(ratio: f64, width: usize) -> Vec<Span<'static>> {
    let clamped = ratio.clamp(0.0, 1.0);
    let filled = ((clamped * width as f64).round() as usize).min(width);
    let fill_color = if clamped >= 0.85 {
        ACCENT_ROSE
    } else if clamped >= 0.65 {
        ACCENT_AMBER
    } else {
        ACCENT_MINT
    };
    let mut spans = Vec::with_capacity(2);
    if filled > 0 {
        spans.push(Span::styled(
            "▓".repeat(filled),
            Style::new().fg(fill_color),
        ));
    }
    if filled < width {
        spans.push(Span::styled(
            "░".repeat(width - filled),
            Style::new().fg(BORDER_DIM),
        ));
    }
    spans
}

/// Pixel-block `RUY` welcome wordmark with a slow diagonal pixel shimmer.
pub fn pixel_logo_lines(tick: u64) -> Vec<Line<'static>> {
    let sweep = ((tick / 2) as usize) % 44;
    LOGO_ROWS
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let spans: Vec<Span<'static>> = row
                .chars()
                .enumerate()
                .map(|(col_idx, ch)| {
                    if ch == ' ' {
                        return Span::raw(" ");
                    }
                    let diag = col_idx + row_idx * 2;
                    let color = if diag.abs_diff(sweep) <= 1 {
                        Color::Rgb(255, 220, 150)
                    } else if diag.abs_diff(sweep) <= 3 {
                        ACCENT_AMBER
                    } else if ch == '█' {
                        ACCENT_CYAN
                    } else {
                        Color::Rgb(62, 118, 146)
                    };
                    Span::styled(ch.to_string(), Style::new().fg(color))
                })
                .collect();
            Line::from(spans)
        })
        .collect()
}

/// Renders a pixel keycap + muted description pair: `[key] label`.
pub fn keycap(key: &'static str, label: &'static str) -> Vec<Span<'static>> {
    vec![
        Span::styled(format!(" {key} "), KEYCAP_STYLE),
        Span::styled(format!(" {label}  "), DIM_STYLE),
    ]
}

/// Compact token formatter (`940`, `1.4k`, `1.2M`).
pub fn format_tokens(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}k", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

/// Compact duration formatter (`42ms`, `1.8s`, `1m 12s`).
pub fn format_duration(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1_000.0)
    } else {
        let secs = ms / 1_000;
        format!("{}m {:02}s", secs / 60, secs % 60)
    }
}
