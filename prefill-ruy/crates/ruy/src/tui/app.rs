use std::cell::Cell;
use std::collections::VecDeque;
use std::time::Instant;

use crate::engine::compaction::DEFAULT_CONTEXT_LIMIT;
use crate::engine::permissions::RiskLevel;
use crate::engine::state::{AgentState, UserCommand};
use crate::tui::setup::ActiveModal;
use crate::types::{ReasoningEffort, TokenUsage};

const MOUSE_SCROLL_STEP: u16 = 3;
const TOAST_TICKS: u64 = 90;

/// Single rendered entry in the TUI conversation feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedItem {
    User(String),
    Steer(String),
    Assistant(String),
    Thinking(String),
    Tool {
        id: String,
        name: String,
        done: bool,
        is_error: bool,
        preview: String,
        started_at: Option<Instant>,
        duration_ms: Option<u64>,
    },
    System(String),
}

/// Interactive tool approval request waiting for `[y]` / `[n]` / `[Esc]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApproval {
    pub id: String,
    pub name: String,
    pub risk: RiskLevel,
    pub preview: String,
}

/// Action returned to the outer event loop from `AppState::handle_key`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    None,
    Send(UserCommand),
    Quit,
}

/// Pure, TTY-free UI state for the interactive TUI.
pub struct AppState {
    pub provider: String,
    pub model: String,
    pub web_provider: Option<String>,
    pub workspace_name: String,
    pub reasoning: ReasoningEffort,
    pub agent_state: AgentState,
    pub feed: Vec<FeedItem>,
    pub streaming_text: String,
    pub streaming_thinking: String,
    pub pending_approval: Option<PendingApproval>,
    pub modal: Option<ActiveModal>,
    pub configured: bool,
    pub input: String,
    pub cursor: usize,
    pub history: Vec<String>,
    pub history_idx: Option<usize>,
    pub queue: VecDeque<String>,
    pub pending_steers: usize,
    pub show_thinking: bool,
    pub cmd_selected: usize,
    pub scroll_offset: u16,
    pub max_scroll: Cell<u16>,
    pub auto_scroll: bool,
    pub total_usage: TokenUsage,
    pub context_limit: usize,
    pub tool_calls: u32,
    pub tool_errors: u32,
    pub tick: u64,
    pub run_started_at: Option<Instant>,
    pub last_run_cancelled: bool,
    pub toast: Option<(String, u64)>,
    pub(super) saw_turn_metrics: bool,
}

impl AppState {
    pub fn new(
        provider: impl Into<String>,
        model: impl Into<String>,
        workspace_name: impl Into<String>,
        reasoning: ReasoningEffort,
    ) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
            web_provider: None,
            workspace_name: workspace_name.into(),
            reasoning,
            agent_state: AgentState::Idle,
            feed: Vec::new(),
            streaming_text: String::new(),
            streaming_thinking: String::new(),
            pending_approval: None,
            modal: None,
            configured: true,
            input: String::new(),
            cursor: 0,
            history: Vec::new(),
            history_idx: None,
            queue: VecDeque::new(),
            pending_steers: 0,
            show_thinking: false,
            cmd_selected: 0,
            scroll_offset: 0,
            max_scroll: Cell::new(0),
            auto_scroll: true,
            total_usage: TokenUsage::default(),
            context_limit: DEFAULT_CONTEXT_LIMIT,
            tool_calls: 0,
            tool_errors: 0,
            tick: 0,
            run_started_at: None,
            last_run_cancelled: false,
            toast: None,
            saw_turn_metrics: false,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.agent_state != AgentState::Idle
    }

    pub fn advance_tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        if let Some((_, expires)) = &self.toast
            && self.tick >= *expires
        {
            self.toast = None;
        }
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), self.tick.saturating_add(TOAST_TICKS)));
    }

    pub fn toggle_thinking(&mut self) {
        self.show_thinking = !self.show_thinking;
        let label = if self.show_thinking {
            "Thinking blocks: expanded"
        } else {
            "Thinking blocks: collapsed"
        };
        self.set_toast(label);
    }

    pub fn cycle_reasoning(&mut self) -> UiAction {
        self.reasoning = match self.reasoning {
            ReasoningEffort::Off => ReasoningEffort::Low,
            ReasoningEffort::Low => ReasoningEffort::Medium,
            ReasoningEffort::Medium => ReasoningEffort::High,
            ReasoningEffort::High => ReasoningEffort::Off,
        };
        let label = match self.reasoning {
            ReasoningEffort::Off => "off",
            ReasoningEffort::Low => "low",
            ReasoningEffort::Medium => "medium",
            ReasoningEffort::High => "high",
        };
        self.set_toast(format!("Reasoning: {label}"));
        UiAction::Send(UserCommand::SetReasoning(self.reasoning))
    }

    pub fn scroll_lines(&mut self, up: bool, lines: u16) {
        let cap = self.max_scroll.get();
        if up {
            if cap == 0 {
                return;
            }
            self.auto_scroll = false;
            self.scroll_offset = self.scroll_offset.saturating_add(lines).min(cap);
        } else {
            self.scroll_offset = self.scroll_offset.saturating_sub(lines).min(cap);
            self.auto_scroll = self.scroll_offset == 0;
        }
    }

    pub fn handle_mouse_scroll(&mut self, up: bool) {
        self.scroll_lines(up, MOUSE_SCROLL_STEP);
    }

    pub fn paste_text(&mut self, text: &str) {
        let single = text.replace(['\r', '\n'], "");
        match &mut self.modal {
            Some(ActiveModal::ApiKeyInput { value, .. }) => {
                value.push_str(single.trim());
                return;
            }
            Some(
                ActiveModal::ModelPicker {
                    query, selected, ..
                }
                | ActiveModal::ProviderPicker { query, selected }
                | ActiveModal::WebSearchPicker { query, selected }
                | ActiveModal::CommandPalette { query, selected },
            ) => {
                query.push_str(single.trim());
                *selected = 0;
                return;
            }
            None => {}
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        self.input.insert_str(self.cursor, &normalized);
        self.cursor += normalized.len();
        self.history_idx = None;
    }

    /// Pops the next queued prompt when idle (unless the previous run was cancelled).
    pub fn pop_next_queued(&mut self) -> Option<UserCommand> {
        if self.is_busy() || self.last_run_cancelled {
            return None;
        }
        let next = self.queue.pop_front()?;
        self.record_history(&next);
        self.feed.push(FeedItem::User(next.clone()));
        self.scroll_offset = 0;
        self.auto_scroll = true;
        self.run_started_at = Some(Instant::now());
        Some(UserCommand::Prompt(next))
    }

    pub(crate) fn dispatch_steer(&mut self, text: String) -> UiAction {
        if self.is_busy() {
            self.pending_steers = self.pending_steers.saturating_add(1);
            self.set_toast("↳ Steer sent to active run");
            UiAction::Send(UserCommand::Steer(text))
        } else {
            self.record_history(&text);
            self.feed.push(FeedItem::User(text.clone()));
            self.scroll_offset = 0;
            self.auto_scroll = true;
            self.run_started_at = Some(Instant::now());
            self.last_run_cancelled = false;
            UiAction::Send(UserCommand::Prompt(text))
        }
    }

    pub(super) fn record_history(&mut self, text: &str) {
        if self.history.last().map(String::as_str) != Some(text) {
            self.history.push(text.to_string());
        }
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
