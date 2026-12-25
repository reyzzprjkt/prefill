use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::engine::compaction::DEFAULT_CONTEXT_LIMIT;
use crate::engine::permissions::{PermissionMode, RiskLevel};
use crate::metrics::{RunMetrics, TurnMetrics};
use crate::tools::ToolOutput;
use crate::tools::web::WebSearchConfig;
use crate::types::ReasoningEffort;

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
    Prompt(String),
    Steer(String),
    Approve {
        tool_use_id: String,
    },
    Deny {
        tool_use_id: String,
        reason: Option<String>,
    },
    SetConfig(Box<Config>),
    SetWebSearch(Option<WebSearchConfig>),
    SetReasoning(ReasoningEffort),
    Compact,
    Clear,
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
    SteerApplied(String),
    Error(String),
    Done(RunSummary),
}
