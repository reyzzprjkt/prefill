use std::time::Instant;

use crate::engine::permissions::RiskLevel;
use crate::engine::state::{AgentEvent, AgentState};
use crate::tui::app::{AppState, FeedItem, PendingApproval};
use crate::types::TokenUsage;

const MAX_TOOL_PREVIEW_CHARS: usize = 80;

impl AppState {
    /// Applies an outbound `AgentEvent` from `AgentEngine` to the UI state.
    pub fn handle_agent_event(&mut self, event: AgentEvent) {
        match event {
            AgentEvent::StateChanged(state) => {
                self.agent_state = state;
                if state == AgentState::Idle {
                    self.pending_approval = None;
                    self.run_started_at = None;
                    self.flush_streaming();
                } else if self.run_started_at.is_none() {
                    self.run_started_at = Some(Instant::now());
                }
            }
            AgentEvent::TextDelta(delta) => {
                self.flush_thinking();
                self.streaming_text.push_str(&delta);
            }
            AgentEvent::ThinkingDelta(delta) => self.streaming_thinking.push_str(&delta),
            AgentEvent::ToolStart { id, name } => {
                self.flush_streaming();
                self.feed.push(FeedItem::Tool {
                    id,
                    name,
                    done: false,
                    is_error: false,
                    preview: String::new(),
                    started_at: Some(Instant::now()),
                    duration_ms: None,
                });
            }
            AgentEvent::ApprovalRequired {
                id,
                name,
                risk,
                preview,
            } => {
                self.on_approval_required(id, name, risk, preview);
            }
            AgentEvent::ToolFinished(out) => {
                self.on_tool_finished(out.tool_use_id, out.is_error, &out.content);
            }
            AgentEvent::TurnFinished(m) => {
                self.flush_streaming();
                self.add_metrics(m.usage, m.tool_calls, m.tool_errors);
                self.saw_turn_metrics = true;
            }
            AgentEvent::Compacted {
                before_tokens,
                after_tokens,
            } => {
                self.feed.push(FeedItem::System(format!(
                    "context compacted: {before_tokens} → {after_tokens} tok"
                )));
            }
            AgentEvent::SteerApplied(msg) => {
                self.flush_streaming();
                self.pending_steers = self.pending_steers.saturating_sub(1);
                self.feed.push(FeedItem::Steer(msg));
            }
            AgentEvent::Error(msg) => {
                self.flush_streaming();
                self.pending_approval = None;
                self.run_started_at = None;
                self.feed.push(FeedItem::System(format!("error: {msg}")));
                if self.agent_state == AgentState::Failed {
                    self.agent_state = AgentState::Idle;
                }
            }
            AgentEvent::Done(summary) => {
                self.flush_streaming();
                self.pending_approval = None;
                self.pending_steers = 0;
                self.run_started_at = None;
                self.agent_state = AgentState::Idle;
                self.last_run_cancelled = summary.metrics.stop_reason == "cancelled";
                if !self.saw_turn_metrics {
                    let m = summary.metrics;
                    self.add_metrics(m.total_usage, m.tool_calls, m.tool_errors);
                }
                self.saw_turn_metrics = false;
            }
        }
    }

    fn on_approval_required(&mut self, id: String, name: String, risk: RiskLevel, preview: String) {
        self.flush_streaming();
        if let Some(FeedItem::Tool { preview: old, .. }) = self.find_tool_mut(&id)
            && old.is_empty()
        {
            *old = preview.clone();
        }
        self.pending_approval = Some(PendingApproval {
            id,
            name,
            risk,
            preview,
        });
    }

    fn on_tool_finished(&mut self, id: String, is_error: bool, content: &str) {
        self.flush_streaming();
        if self.pending_approval.as_ref().is_some_and(|p| p.id == id) {
            self.pending_approval = None;
        }
        let short = first_line_preview(content, MAX_TOOL_PREVIEW_CHARS);
        if let Some(FeedItem::Tool {
            done,
            is_error: err,
            preview,
            started_at,
            duration_ms,
            ..
        }) = self.find_tool_mut(&id)
        {
            *done = true;
            *err = is_error;
            if let Some(start) = started_at.take() {
                *duration_ms = Some(start.elapsed().as_millis() as u64);
            }
            if preview.is_empty() {
                *preview = short;
            }
        } else {
            self.feed.push(FeedItem::Tool {
                id,
                name: "tool".to_string(),
                done: true,
                is_error,
                preview: short,
                started_at: None,
                duration_ms: None,
            });
        }
    }

    fn find_tool_mut(&mut self, target_id: &str) -> Option<&mut FeedItem> {
        self.feed
            .iter_mut()
            .rev()
            .find(|item| matches!(item, FeedItem::Tool { id, .. } if id == target_id))
    }

    fn add_metrics(&mut self, usage: TokenUsage, calls: u32, errors: u32) {
        self.total_usage.add(usage);
        self.tool_calls = self.tool_calls.saturating_add(calls);
        self.tool_errors = self.tool_errors.saturating_add(errors);
    }

    fn flush_thinking(&mut self) {
        if !self.streaming_thinking.is_empty() {
            self.feed.push(FeedItem::Thinking(std::mem::take(
                &mut self.streaming_thinking,
            )));
        }
    }

    fn flush_streaming(&mut self) {
        self.flush_thinking();
        if !self.streaming_text.is_empty() {
            self.feed.push(FeedItem::Assistant(std::mem::take(
                &mut self.streaming_text,
            )));
        }
    }
}

fn first_line_preview(text: &str, max_chars: usize) -> String {
    let first = text.lines().next().unwrap_or("").trim();
    if first.chars().count() <= max_chars {
        return first.to_string();
    }
    let mut out: String = first.chars().take(max_chars).collect();
    out.push('…');
    out
}
