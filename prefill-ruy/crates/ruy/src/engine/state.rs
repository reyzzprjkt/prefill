use serde::{Deserialize, Serialize};

use crate::engine::permissions::RiskLevel;
use crate::metrics::{RunMetrics, TurnMetrics};
use crate::tools::ToolOutput;

/// Explicit lifecycle state of `AgentEngine`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    #[default]
    Idle,
    Streaming,
    AwaitingApproval,
    RunningTools,
    Compacting,
    Failed,
}

/// Inbound commands accepted by the agent loop from CLI or TUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserCommand {
    #[allow(dead_code)]
    Prompt(String),
    #[allow(dead_code)]
    Approve {
        tool_use_id: String,
    },
    #[allow(dead_code)]
    Deny {
        tool_use_id: String,
        reason: Option<String>,
    },
    Cancel,
}

/// Final result emitted when a prompt run concludes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSummary {
    pub final_text: String,
    pub metrics: RunMetrics,
}

/// Outbound events emitted live by `AgentEngine`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentEvent {
    StateChanged(AgentState),
    TextDelta(String),
    ThinkingDelta(String),
    ToolStart {
        id: String,
        name: String,
    },
    ApprovalRequired {
        id: String,
        name: String,
        risk: RiskLevel,
        preview: String,
    },
    ToolFinished(ToolOutput),
    TurnFinished(TurnMetrics),
    Compacted {
        before_tokens: usize,
        after_tokens: usize,
    },
    Error(String),
    Done(RunSummary),
}
