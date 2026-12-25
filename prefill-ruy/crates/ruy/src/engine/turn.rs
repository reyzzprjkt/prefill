use std::time::Instant;

use tokio::sync::mpsc;

use crate::engine::budget::{LoopAction, LoopDetector};
use crate::engine::permissions::{self, PermissionMode};
use crate::engine::state::{AgentEvent, AgentState, UserCommand};
use crate::error::RuyError;
use crate::provider::{ChatRequest, ChatResponse, Provider, StopReason, StreamEvent};
use crate::tools::{ToolCall, ToolOutput, ToolRunner};
use crate::types::{ContentBlock, Message};

pub(super) enum StreamTurnOutcome {
    Finished {
        response: ChatResponse,
        ttft_ms: Option<u64>,
    },
    Cancelled,
}

pub(super) struct ToolBatchOutcome {
    pub outputs: Vec<ToolOutput>,
    pub cancelled: bool,
    pub doom_aborted: bool,
}

pub(super) async fn emit_state(
    state: &mut AgentState,
    next: AgentState,
    event_tx: &mpsc::Sender<AgentEvent>,
) {
    if *state != next {
        *state = next;
        let _ = event_tx.send(AgentEvent::StateChanged(next)).await;
    }
}

pub(super) async fn stream_turn(
    provider: &Provider,
    req: ChatRequest,
    cmd_rx: &mut Option<&mut mpsc::Receiver<UserCommand>>,
    event_tx: &mpsc::Sender<AgentEvent>,
) -> Result<StreamTurnOutcome, RuyError> {
    let (stream_tx, mut stream_rx) = mpsc::channel::<StreamEvent>(64);
    let provider = provider.clone();
    let handle = tokio::spawn(async move { provider.stream_chat(&req, &stream_tx).await });

    let start = Instant::now();
    let mut ttft_ms: Option<u64> = None;

    loop {
        tokio::select! {
            maybe_ev = stream_rx.recv() => {
                match maybe_ev {
                    Some(ev) => {
                        record_and_forward_event(ev, start, &mut ttft_ms, event_tx).await;
                    }
                    None => break,
                }
            }
            maybe_cmd = recv_command(cmd_rx) => {
                if matches!(maybe_cmd, Some(UserCommand::Cancel)) {
                    handle.abort();
                    return Ok(StreamTurnOutcome::Cancelled);
                }
            }
        }
    }

    let response = handle
        .await
        .map_err(|err| RuyError::Provider(format!("stream task failed: {err}")))??;
    Ok(StreamTurnOutcome::Finished { response, ttft_ms })
}

async fn record_and_forward_event(
    ev: StreamEvent,
    start: Instant,
    ttft_ms: &mut Option<u64>,
    event_tx: &mpsc::Sender<AgentEvent>,
) {
    let agent_ev = match ev {
        StreamEvent::TextDelta(text) => {
            ttft_ms.get_or_insert_with(|| start.elapsed().as_millis() as u64);
            AgentEvent::TextDelta(text)
        }
        StreamEvent::ThinkingDelta(thinking) => {
            ttft_ms.get_or_insert_with(|| start.elapsed().as_millis() as u64);
            AgentEvent::ThinkingDelta(thinking)
        }
        StreamEvent::ToolCallStart { id, name } => {
            ttft_ms.get_or_insert_with(|| start.elapsed().as_millis() as u64);
            AgentEvent::ToolStart { id, name }
        }
        StreamEvent::Usage(_) => return,
    };
    let _ = event_tx.send(agent_ev).await;
}

async fn recv_command(
    cmd_rx: &mut Option<&mut mpsc::Receiver<UserCommand>>,
) -> Option<UserCommand> {
    match cmd_rx.as_mut() {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn wait_for_cancel(cmd_rx: &mut Option<&mut mpsc::Receiver<UserCommand>>) {
    let Some(rx) = cmd_rx.as_mut() else {
        std::future::pending::<()>().await;
        return;
    };
    while let Some(cmd) = rx.recv().await {
        if matches!(cmd, UserCommand::Cancel) {
            return;
        }
    }
    std::future::pending::<()>().await;
}

pub(super) async fn resolve_and_run_tools(
    tools: &ToolRunner,
    calls: &[ToolCall],
    mode: PermissionMode,
    state: &mut AgentState,
    cmd_rx: &mut Option<&mut mpsc::Receiver<UserCommand>>,
    event_tx: &mpsc::Sender<AgentEvent>,
    loop_detector: &mut LoopDetector,
) -> ToolBatchOutcome {
    let mut slots: Vec<Option<(ToolOutput, bool)>> = vec![None; calls.len()];
    let mut approved_indices = Vec::new();
    let mut approved_calls = Vec::new();
    let mut cancelled = false;

    for (idx, call) in calls.iter().enumerate() {
        if cancelled {
            slots[idx] = Some((ToolOutput::err(&call.id, "cancelled by user"), false));
            continue;
        }
        let risk = permissions::classify_tool(call);
        if !permissions::needs_approval(mode, risk) {
            approved_indices.push(idx);
            approved_calls.push(call.clone());
            continue;
        }

        emit_state(state, AgentState::AwaitingApproval, event_tx).await;
        let _ = event_tx
            .send(AgentEvent::ApprovalRequired {
                id: call.id.clone(),
                name: call.name.clone(),
                risk,
                preview: permissions::tool_preview(call),
            })
            .await;

        match wait_for_approval(&call.id, cmd_rx).await {
            ApprovalDecision::Approve => {
                approved_indices.push(idx);
                approved_calls.push(call.clone());
            }
            ApprovalDecision::Deny(reason) => {
                slots[idx] = Some((ToolOutput::err(&call.id, reason), false));
            }
            ApprovalDecision::Cancel => {
                cancelled = true;
                slots[idx] = Some((ToolOutput::err(&call.id, "cancelled by user"), false));
            }
        }
    }

    if !approved_calls.is_empty() {
        emit_state(state, AgentState::RunningTools, event_tx).await;
        let batch_result = tokio::select! {
            outputs = tools.execute_batch(&approved_calls) => Some(outputs),
            _ = wait_for_cancel(cmd_rx) => None,
        };
        match batch_result {
            Some(batch_outputs) => {
                for (orig_idx, out) in approved_indices.into_iter().zip(batch_outputs) {
                    slots[orig_idx] = Some((out, true));
                }
            }
            None => {
                cancelled = true;
                for (orig_idx, call) in approved_indices.into_iter().zip(&approved_calls) {
                    slots[orig_idx] = Some((ToolOutput::err(&call.id, "cancelled by user"), false));
                }
            }
        }
    }

    let mut outputs = Vec::with_capacity(calls.len());
    let mut doom_aborted = false;
    for (call, slot) in calls.iter().zip(slots) {
        let (mut out, executed) = slot.unwrap_or_else(|| {
            (
                ToolOutput::err(&call.id, "internal error: missing tool output"),
                false,
            )
        });
        if executed {
            if out.is_error {
                match loop_detector.record_error(call, &out.content) {
                    LoopAction::Continue => {}
                    LoopAction::Redirect => {
                        out.content.push_str(
                            "\n[ruy] Repeated identical failure detected. Try a different approach.",
                        );
                    }
                    LoopAction::Abort => {
                        out.content.push_str(
                            "\n[ruy] Aborting: repeated identical failure threshold reached.",
                        );
                        doom_aborted = true;
                    }
                }
            } else {
                loop_detector.record_success(&call.name);
            }
        }
        let _ = event_tx.send(AgentEvent::ToolFinished(out.clone())).await;
        outputs.push(out);
    }

    ToolBatchOutcome {
        outputs,
        cancelled,
        doom_aborted,
    }
}

enum ApprovalDecision {
    Approve,
    Deny(String),
    Cancel,
}

async fn wait_for_approval(
    tool_use_id: &str,
    cmd_rx: &mut Option<&mut mpsc::Receiver<UserCommand>>,
) -> ApprovalDecision {
    let Some(rx) = cmd_rx.as_mut() else {
        return ApprovalDecision::Deny(
            "tool call denied: approval channel unavailable".to_string(),
        );
    };
    while let Some(cmd) = rx.recv().await {
        match cmd {
            UserCommand::Approve { tool_use_id: id } if id == tool_use_id => {
                return ApprovalDecision::Approve;
            }
            UserCommand::Deny {
                tool_use_id: id,
                reason,
            } if id == tool_use_id => {
                let msg = match reason {
                    Some(r) if !r.trim().is_empty() => format!("tool call denied by user: {r}"),
                    _ => "tool call denied by user".to_string(),
                };
                return ApprovalDecision::Deny(msg);
            }
            UserCommand::Cancel => return ApprovalDecision::Cancel,
            _ => {}
        }
    }
    ApprovalDecision::Deny("tool call denied: approval channel closed".to_string())
}

pub(super) fn extract_tool_calls(message: &Message) -> Vec<ToolCall> {
    message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::ToolUse { id, name, input } => Some(ToolCall {
                id: id.clone(),
                name: name.clone(),
                input: input.clone(),
            }),
            _ => None,
        })
        .collect()
}

pub(super) fn extract_text(message: &Message) -> String {
    message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("")
}

pub(super) fn stop_reason_label(reason: StopReason) -> &'static str {
    match reason {
        StopReason::EndTurn => "end_turn",
        StopReason::ToolUse => "tool_use",
        StopReason::MaxTokens => "max_tokens",
        StopReason::Other => "other",
    }
}
