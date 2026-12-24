use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::engine::permissions::RiskLevel;
use crate::engine::state::{AgentState, UserCommand};
use crate::types::{ReasoningEffort, TokenUsage};

const SCROLL_STEP: u16 = 8;
const HELP_TEXT: &str = "Commands: /help  /clear  /quit (/exit)  ·  Enter send · Alt+Enter newline · PgUp/Dn scroll · Esc/Ctrl+C cancel";

/// Single rendered entry in the TUI conversation feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedItem {
    User(String),
    Assistant(String),
    Thinking(String),
    Tool {
        id: String,
        name: String,
        done: bool,
        is_error: bool,
        preview: String,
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
    pub workspace_name: String,
    pub reasoning: ReasoningEffort,
    pub agent_state: AgentState,
    pub feed: Vec<FeedItem>,
    pub streaming_text: String,
    pub streaming_thinking: String,
    pub pending_approval: Option<PendingApproval>,
    pub input: String,
    pub history: Vec<String>,
    pub history_idx: Option<usize>,
    /// Lines scrolled up from the bottom (`0` = pinned to bottom).
    pub scroll_offset: u16,
    pub auto_scroll: bool,
    pub total_usage: TokenUsage,
    pub tool_calls: u32,
    pub tool_errors: u32,
    pub tick: u64,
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
            workspace_name: workspace_name.into(),
            reasoning,
            agent_state: AgentState::Idle,
            feed: Vec::new(),
            streaming_text: String::new(),
            streaming_thinking: String::new(),
            pending_approval: None,
            input: String::new(),
            history: Vec::new(),
            history_idx: None,
            scroll_offset: 0,
            auto_scroll: true,
            total_usage: TokenUsage::default(),
            tool_calls: 0,
            tool_errors: 0,
            tick: 0,
            saw_turn_metrics: false,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.agent_state != AgentState::Idle
    }

    /// Processes a terminal key event and returns the resulting `UiAction`.
    pub fn handle_key(&mut self, key: KeyEvent) -> UiAction {
        let (ctrl, alt, shift) = (
            key.modifiers.contains(KeyModifiers::CONTROL),
            key.modifiers.contains(KeyModifiers::ALT),
            key.modifiers.contains(KeyModifiers::SHIFT),
        );
        if key.code == KeyCode::PageUp || (ctrl && key.code == KeyCode::Char('u')) {
            self.auto_scroll = false;
            self.scroll_offset = self.scroll_offset.saturating_add(SCROLL_STEP);
            return UiAction::None;
        }
        if key.code == KeyCode::PageDown || (ctrl && key.code == KeyCode::Char('d')) {
            self.scroll_offset = self.scroll_offset.saturating_sub(SCROLL_STEP);
            self.auto_scroll = self.scroll_offset == 0;
            return UiAction::None;
        }
        if self.pending_approval.is_some() {
            return self.handle_approval_key(key, ctrl, alt);
        }
        if ctrl && key.code == KeyCode::Char('c') {
            return if self.is_busy() {
                UiAction::Send(UserCommand::Cancel)
            } else {
                UiAction::Quit
            };
        }
        match key.code {
            KeyCode::Esc if self.is_busy() => UiAction::Send(UserCommand::Cancel),
            KeyCode::Up if !self.input.contains('\n') => {
                self.cycle_history(true);
                UiAction::None
            }
            KeyCode::Down if !self.input.contains('\n') => {
                self.cycle_history(false);
                UiAction::None
            }
            KeyCode::Enter if alt || shift => {
                self.input.push('\n');
                self.history_idx = None;
                UiAction::None
            }
            KeyCode::Enter => self.submit_input(),
            KeyCode::Backspace => {
                self.input.pop();
                self.history_idx = None;
                UiAction::None
            }
            KeyCode::Char(ch) if !ctrl && !alt => {
                self.input.push(ch);
                self.history_idx = None;
                UiAction::None
            }
            _ => UiAction::None,
        }
    }

    fn handle_approval_key(&mut self, key: KeyEvent, ctrl: bool, alt: bool) -> UiAction {
        if key.code == KeyCode::Esc || (ctrl && key.code == KeyCode::Char('c')) {
            self.pending_approval = None;
            return UiAction::Send(UserCommand::Cancel);
        }
        match key.code {
            KeyCode::Char('y' | 'Y') if !ctrl && !alt => {
                self.pending_approval.take().map_or(UiAction::None, |a| {
                    UiAction::Send(UserCommand::Approve { tool_use_id: a.id })
                })
            }
            KeyCode::Char('n' | 'N') if !ctrl && !alt => {
                let reason = Some("denied in TUI".to_string());
                self.pending_approval.take().map_or(UiAction::None, |a| {
                    UiAction::Send(UserCommand::Deny {
                        tool_use_id: a.id,
                        reason,
                    })
                })
            }
            _ => UiAction::None,
        }
    }

    fn submit_input(&mut self) -> UiAction {
        let text = self.input.trim().to_string();
        if self.is_busy() || text.is_empty() {
            return UiAction::None;
        }
        self.input.clear();
        self.history_idx = None;
        match text.as_str() {
            "/help" => self.feed.push(FeedItem::System(HELP_TEXT.to_string())),
            "/clear" => {
                self.feed.clear();
                self.scroll_offset = 0;
                self.auto_scroll = true;
            }
            "/quit" | "/exit" => return UiAction::Quit,
            _ => {
                if self.history.last().map(String::as_str) != Some(text.as_str()) {
                    self.history.push(text.clone());
                }
                self.feed.push(FeedItem::User(text.clone()));
                self.scroll_offset = 0;
                self.auto_scroll = true;
                return UiAction::Send(UserCommand::Prompt(text));
            }
        }
        UiAction::None
    }

    fn cycle_history(&mut self, up: bool) {
        if up {
            if self.history.is_empty() {
                return;
            }
            let next = self
                .history_idx
                .map_or(self.history.len() - 1, |i| i.saturating_sub(1));
            self.history_idx = Some(next);
            self.input = self.history[next].clone();
        } else if let Some(idx) = self.history_idx {
            if idx + 1 < self.history.len() {
                self.history_idx = Some(idx + 1);
                self.input = self.history[idx + 1].clone();
            } else {
                self.history_idx = None;
                self.input.clear();
            }
        }
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
