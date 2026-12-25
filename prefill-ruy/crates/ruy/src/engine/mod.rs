pub mod budget;
pub mod compaction;
pub mod permissions;
pub mod prompt;
pub mod state;
mod turn;

use std::path::Path;
use std::time::Instant;

use tokio::sync::mpsc;

use self::budget::{LoopDetector, TurnBudget};
use self::compaction::DEFAULT_CONTEXT_LIMIT;
use self::permissions::PermissionMode;
use self::state::{AgentEvent, AgentState, RunSummary, UserCommand};
use self::turn::{
    StreamTurnOutcome, emit_state, extract_text, extract_tool_calls, resolve_and_run_tools,
    stop_reason_label, stream_turn,
};
use crate::error::RuyError;
use crate::metrics::{RunMetrics, TurnMetrics};
use crate::provider::{ChatRequest, Provider};
use crate::session::{SessionRecord, SessionStore};
use crate::tools::{ToolDefinition, ToolRunner, tool_definitions};
use crate::types::{ContentBlock, Message, ReasoningEffort, Role};

/// Runtime configuration for `AgentEngine`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    pub max_turns: u32,
    pub max_tokens: u32,
    pub reasoning: ReasoningEffort,
    pub permission_mode: PermissionMode,
    pub context_limit_tokens: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            max_turns: 40,
            max_tokens: 8192,
            reasoning: ReasoningEffort::Low,
            permission_mode: PermissionMode::AutoApprove,
            context_limit_tokens: DEFAULT_CONTEXT_LIMIT,
        }
    }
}

/// Core coding-agent execution loop decoupled from CLI and TUI frontends.
pub struct AgentEngine {
    provider: Provider,
    tools: ToolRunner,
    system_prompt: String,
    tool_defs: Vec<ToolDefinition>,
    config: EngineConfig,
    messages: Vec<Message>,
    session: Option<SessionStore>,
    state: AgentState,
}

impl AgentEngine {
    pub fn new(
        provider: Provider,
        tools: ToolRunner,
        workspace_root: &Path,
        config: EngineConfig,
    ) -> Self {
        Self {
            provider,
            tools,
            system_prompt: prompt::system_prompt(workspace_root),
            tool_defs: tool_definitions(),
            config,
            messages: Vec::new(),
            session: None,
            state: AgentState::Idle,
        }
    }

    pub fn with_session(mut self, session: SessionStore) -> Self {
        self.session = Some(session);
        self
    }

    #[cfg(test)]
    pub fn state(&self) -> AgentState {
        self.state
    }

    #[cfg(test)]
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Runs one prompt headlessly with no interactive command channel.
    #[cfg(test)]
    pub async fn run_prompt(
        &mut self,
        prompt: &str,
        event_tx: &mpsc::Sender<AgentEvent>,
    ) -> Result<RunSummary, RuyError> {
        self.run_prompt_with_commands(prompt, None, event_tx).await
    }

    /// Runs one prompt, optionally pausing on interactive tool approvals or cancel commands.
    pub async fn run_prompt_with_commands(
        &mut self,
        prompt: &str,
        mut cmd_rx: Option<&mut mpsc::Receiver<UserCommand>>,
        event_tx: &mpsc::Sender<AgentEvent>,
    ) -> Result<RunSummary, RuyError> {
        let user_msg = Message::user_text(prompt);
        self.push_message(user_msg, event_tx).await;

        let mut budget = TurnBudget::new(self.config.max_turns);
        let mut loop_detector = LoopDetector::new();
        let mut metrics = RunMetrics::default();
        let mut final_text = String::new();
        let mut made_edit = false;

        while let Some(turn_num) = budget.next_turn() {
            if let Some((before_tokens, after_tokens)) =
                compaction::compact_if_needed(&mut self.messages, self.config.context_limit_tokens)
            {
                emit_state(&mut self.state, AgentState::Compacting, event_tx).await;
                metrics.compactions = metrics.compactions.saturating_add(1);
                let _ = event_tx
                    .send(AgentEvent::Compacted {
                        before_tokens,
                        after_tokens,
                    })
                    .await;
            }

            emit_state(&mut self.state, AgentState::Streaming, event_tx).await;
            let turn_start = Instant::now();
            let req = ChatRequest {
                system: self.system_prompt.clone(),
                messages: self.messages.clone(),
                tools: self.tool_defs.clone(),
                reasoning: self.config.reasoning,
                max_tokens: self.config.max_tokens,
            };

            let (response, ttft_ms) =
                match stream_turn(&self.provider, req, &mut cmd_rx, event_tx).await {
                    Ok(StreamTurnOutcome::Finished { response, ttft_ms }) => (response, ttft_ms),
                    Ok(StreamTurnOutcome::Cancelled) => {
                        metrics.stop_reason = "cancelled".to_string();
                        return Ok(self.finish_run(final_text, metrics, event_tx).await);
                    }
                    Err(err) => {
                        emit_state(&mut self.state, AgentState::Failed, event_tx).await;
                        let _ = event_tx.send(AgentEvent::Error(err.to_string())).await;
                        return Err(err);
                    }
                };

            let tool_calls = extract_tool_calls(&response.message);
            final_text = extract_text(&response.message);
            self.push_message(response.message, event_tx).await;

            if tool_calls.is_empty() {
                let turn_metrics = TurnMetrics {
                    turn: turn_num,
                    usage: response.usage,
                    tool_calls: 0,
                    tool_errors: 0,
                    ttft_ms,
                    duration_ms: turn_start.elapsed().as_millis() as u64,
                };
                metrics.record_turn(&turn_metrics);
                metrics.stop_reason = stop_reason_label(response.stop_reason).to_string();
                let _ = event_tx.send(AgentEvent::TurnFinished(turn_metrics)).await;
                return Ok(self.finish_run(final_text, metrics, event_tx).await);
            }

            if tool_calls
                .iter()
                .any(|tc| matches!(tc.name.as_str(), "edit_file" | "write_file"))
            {
                made_edit = true;
            }

            let batch = resolve_and_run_tools(
                &self.tools,
                &tool_calls,
                self.config.permission_mode,
                &mut self.state,
                &mut cmd_rx,
                event_tx,
                &mut loop_detector,
            )
            .await;

            let tool_errors = batch.outputs.iter().filter(|o| o.is_error).count() as u32;
            let mut result_blocks: Vec<ContentBlock> = batch
                .outputs
                .into_iter()
                .map(|o| ContentBlock::ToolResult {
                    tool_use_id: o.tool_use_id,
                    content: o.content,
                    is_error: o.is_error,
                })
                .collect();
            if !made_edit
                && !batch.cancelled
                && !batch.doom_aborted
                && (turn_num == 12 || turn_num == 20)
                && let Some(ContentBlock::ToolResult { content, .. }) = result_blocks.last_mut()
            {
                content.push_str(&format!(
                    "\n\n[note: You have spent {turn_num} turns exploring without editing. Apply your minimal fix with edit_file now, or finish if no edit is needed.]"
                ));
            }
            self.push_message(
                Message {
                    role: Role::User,
                    content: result_blocks,
                },
                event_tx,
            )
            .await;

            let turn_metrics = TurnMetrics {
                turn: turn_num,
                usage: response.usage,
                tool_calls: tool_calls.len() as u32,
                tool_errors,
                ttft_ms,
                duration_ms: turn_start.elapsed().as_millis() as u64,
            };
            metrics.record_turn(&turn_metrics);
            let _ = event_tx.send(AgentEvent::TurnFinished(turn_metrics)).await;

            if batch.cancelled || batch.doom_aborted {
                metrics.stop_reason = if batch.cancelled {
                    "cancelled"
                } else {
                    "doom_loop"
                }
                .to_string();
                return Ok(self.finish_run(final_text, metrics, event_tx).await);
            }
        }

        metrics.stop_reason = "max_turns".to_string();
        Ok(self.finish_run(final_text, metrics, event_tx).await)
    }

    /// Long-lived command loop serving interactive frontends (e.g. Phase 2 TUI).
    pub async fn run_loop(
        &mut self,
        mut cmd_rx: mpsc::Receiver<UserCommand>,
        event_tx: mpsc::Sender<AgentEvent>,
    ) {
        while let Some(cmd) = cmd_rx.recv().await {
            if let UserCommand::Prompt(text) = cmd {
                let _ = self
                    .run_prompt_with_commands(&text, Some(&mut cmd_rx), &event_tx)
                    .await;
            }
        }
    }

    async fn push_message(&mut self, message: Message, event_tx: &mpsc::Sender<AgentEvent>) {
        if let Some(store) = &self.session
            && let Err(err) = store.append(&SessionRecord::Message {
                message: message.clone(),
            })
        {
            let _ = event_tx
                .send(AgentEvent::Error(format!("session log failed: {err}")))
                .await;
        }
        self.messages.push(message);
    }

    async fn finish_run(
        &mut self,
        final_text: String,
        metrics: RunMetrics,
        event_tx: &mpsc::Sender<AgentEvent>,
    ) -> RunSummary {
        if let Some(store) = &self.session
            && let Err(err) = store.append(&SessionRecord::Metrics {
                metrics: metrics.clone(),
            })
        {
            let _ = event_tx
                .send(AgentEvent::Error(format!("session log failed: {err}")))
                .await;
        }
        emit_state(&mut self.state, AgentState::Idle, event_tx).await;
        let summary = RunSummary {
            final_text,
            metrics,
        };
        let _ = event_tx.send(AgentEvent::Done(summary.clone())).await;
        summary
    }
}

#[cfg(test)]
mod tests;
