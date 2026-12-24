#![allow(dead_code)]

use serde::{Deserialize, Serialize};

use crate::types::TokenUsage;

/// Telemetry captured for a single assistant turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnMetrics {
    pub turn: u32,
    pub usage: TokenUsage,
    pub tool_calls: u32,
    pub tool_errors: u32,
    pub ttft_ms: Option<u64>,
    pub duration_ms: u64,
}

/// Aggregated telemetry across an entire agent run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunMetrics {
    pub turns: u32,
    pub total_usage: TokenUsage,
    pub tool_calls: u32,
    pub tool_errors: u32,
    pub ttft_ms: Option<u64>,
    pub duration_ms: u64,
    pub compactions: u32,
    pub stop_reason: String,
}

impl RunMetrics {
    /// Accumulates a finished turn into the run totals.
    pub fn record_turn(&mut self, turn: &TurnMetrics) {
        self.turns = self.turns.saturating_add(1);
        self.total_usage.add(turn.usage);
        self.tool_calls = self.tool_calls.saturating_add(turn.tool_calls);
        self.tool_errors = self.tool_errors.saturating_add(turn.tool_errors);
        if self.ttft_ms.is_none() {
            self.ttft_ms = turn.ttft_ms;
        }
        self.duration_ms = self.duration_ms.saturating_add(turn.duration_ms);
    }

    /// Fraction of tool calls that returned errors (`0.0` if no calls ran).
    pub fn tool_error_rate(&self) -> f64 {
        if self.tool_calls == 0 {
            return 0.0;
        }
        self.tool_errors as f64 / self.tool_calls as f64
    }

    /// Fraction of input tokens served from prompt cache.
    pub fn cache_hit_ratio(&self) -> f64 {
        self.total_usage.cache_hit_ratio()
    }
}

#[cfg(test)]
mod tests {
    use super::{RunMetrics, TurnMetrics};
    use crate::types::TokenUsage;

    #[test]
    fn run_metrics_accumulates_turns_and_ratios() {
        let mut run = RunMetrics::default();
        assert_eq!(run.tool_error_rate(), 0.0);
        assert_eq!(run.cache_hit_ratio(), 0.0);

        run.record_turn(&TurnMetrics {
            turn: 1,
            usage: TokenUsage {
                input: 200,
                output: 50,
                cache_read: 600,
                cache_write: 200,
            },
            tool_calls: 2,
            tool_errors: 1,
            ttft_ms: Some(120),
            duration_ms: 400,
        });
        run.record_turn(&TurnMetrics {
            turn: 2,
            usage: TokenUsage {
                input: 100,
                output: 40,
                cache_read: 900,
                cache_write: 0,
            },
            tool_calls: 2,
            tool_errors: 0,
            ttft_ms: Some(80),
            duration_ms: 300,
        });

        assert_eq!(run.turns, 2);
        assert_eq!(run.tool_calls, 4);
        assert_eq!(run.tool_errors, 1);
        assert_eq!(run.ttft_ms, Some(120));
        assert_eq!(run.duration_ms, 700);
        assert!((run.tool_error_rate() - 0.25).abs() < 1e-9);
        assert!((run.cache_hit_ratio() - 0.75).abs() < 1e-9);
    }

    #[test]
    fn run_metrics_round_trips_through_json() {
        let mut run = RunMetrics {
            compactions: 1,
            stop_reason: "end_turn".to_string(),
            ..RunMetrics::default()
        };
        run.record_turn(&TurnMetrics {
            turn: 1,
            usage: TokenUsage {
                input: 10,
                output: 5,
                cache_read: 0,
                cache_write: 0,
            },
            tool_calls: 1,
            tool_errors: 0,
            ttft_ms: Some(50),
            duration_ms: 100,
        });

        let json = serde_json::to_string(&run).unwrap();
        let decoded: RunMetrics = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, run);
    }
}
