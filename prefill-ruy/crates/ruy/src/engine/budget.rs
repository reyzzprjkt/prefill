use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::tools::ToolCall;

/// Consecutive identical error count that triggers a strategy-redirect message.
pub const DOOM_LOOP_REDIRECT: u32 = 3;

/// Consecutive identical error count that aborts the run cleanly.
pub const DOOM_LOOP_ABORT: u32 = 5;

/// Guard action returned by `LoopDetector` after a failing tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopAction {
    Continue,
    Redirect,
    Abort,
}

/// Caps the maximum number of assistant turns in a single run.
#[derive(Debug, Clone, Copy)]
pub struct TurnBudget {
    max_turns: u32,
    current_turn: u32,
}

impl TurnBudget {
    pub fn new(max_turns: u32) -> Self {
        Self {
            max_turns,
            current_turn: 0,
        }
    }

    /// Advances the budget and returns the 1-based turn number, or `None` when exhausted.
    pub fn next_turn(&mut self) -> Option<u32> {
        if self.current_turn >= self.max_turns {
            return None;
        }
        self.current_turn = self.current_turn.saturating_add(1);
        Some(self.current_turn)
    }

    #[cfg(test)]
    pub fn turns_used(&self) -> u32 {
        self.current_turn
    }
}

/// Detects repeated identical failing tool calls to prevent runaway token burn.
#[derive(Debug, Default)]
pub struct LoopDetector {
    counts: HashMap<(String, u64), u32>,
}

impl LoopDetector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a failing tool call and returns whether to continue, redirect, or abort.
    pub fn record_error(&mut self, call: &ToolCall, error: &str) -> LoopAction {
        let sig = error_signature(call, error);
        let key = (call.name.clone(), sig);
        let count = self.counts.entry(key).or_insert(0);
        *count = count.saturating_add(1);

        if *count >= DOOM_LOOP_ABORT {
            LoopAction::Abort
        } else if *count >= DOOM_LOOP_REDIRECT {
            LoopAction::Redirect
        } else {
            LoopAction::Continue
        }
    }

    /// Clears recorded failure streaks for `tool_name` after a successful execution.
    pub fn record_success(&mut self, tool_name: &str) {
        self.counts.retain(|(name, _), _| name != tool_name);
    }
}

fn error_signature(call: &ToolCall, error: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    call.name.hash(&mut hasher);
    call.input.to_string().hash(&mut hasher);
    let prefix: String = error.chars().take(120).collect();
    prefix.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{LoopAction, LoopDetector, TurnBudget};
    use crate::tools::ToolCall;

    fn tc(name: &str, path: &str) -> ToolCall {
        ToolCall {
            id: "c1".to_string(),
            name: name.to_string(),
            input: json!({ "path": path }),
        }
    }

    #[test]
    fn turn_budget_enforces_cap() {
        let mut budget = TurnBudget::new(2);
        assert_eq!(budget.next_turn(), Some(1));
        assert_eq!(budget.next_turn(), Some(2));
        assert_eq!(budget.next_turn(), None);
        assert_eq!(budget.turns_used(), 2);

        let mut empty = TurnBudget::new(0);
        assert_eq!(empty.next_turn(), None);
    }

    #[test]
    fn loop_detector_redirects_at_three_aborts_at_five_and_resets_on_success() {
        let mut detector = LoopDetector::new();
        let call = tc("edit_file", "src/lib.rs");

        assert_eq!(
            detector.record_error(&call, "old_str not found"),
            LoopAction::Continue
        );
        assert_eq!(
            detector.record_error(&call, "old_str not found"),
            LoopAction::Continue
        );
        assert_eq!(
            detector.record_error(&call, "old_str not found"),
            LoopAction::Redirect
        );
        assert_eq!(
            detector.record_error(&call, "old_str not found"),
            LoopAction::Redirect
        );
        assert_eq!(
            detector.record_error(&call, "old_str not found"),
            LoopAction::Abort
        );

        detector.record_success("edit_file");
        assert_eq!(
            detector.record_error(&call, "old_str not found"),
            LoopAction::Continue
        );
    }

    #[test]
    fn loop_detector_distinguishes_distinct_errors_and_args() {
        let mut detector = LoopDetector::new();
        let a = tc("read_file", "a.rs");
        let b = tc("read_file", "b.rs");

        assert_eq!(detector.record_error(&a, "not found"), LoopAction::Continue);
        assert_eq!(detector.record_error(&b, "not found"), LoopAction::Continue);
        assert_eq!(
            detector.record_error(&a, "permission denied"),
            LoopAction::Continue
        );
    }
}
