use std::fs;

use serde_json::json;
use tempfile::tempdir;

use super::{HeadlessOutput, HeadlessRunOptions, execute_with_engine};
use crate::engine::state::RunSummary;
use crate::engine::{AgentEngine, EngineConfig};
use crate::metrics::RunMetrics;
use crate::provider::mock::MockProvider;
use crate::provider::{ChatResponse, Provider, StopReason, StreamEvent};
use crate::tools::ToolRunner;
use crate::tools::sandbox::WorkspaceRoot;
use crate::types::{ContentBlock, Message, Role, TokenUsage};

#[test]
fn headless_output_round_trips_json_with_ratios() {
    let summary = RunSummary {
        final_text: "All done.".to_string(),
        metrics: RunMetrics {
            turns: 2,
            total_usage: TokenUsage {
                input: 200,
                output: 50,
                cache_read: 800,
                cache_write: 0,
            },
            tool_calls: 4,
            tool_errors: 1,
            ttft_ms: Some(110),
            duration_ms: 950,
            compactions: 0,
            stop_reason: "end_turn".to_string(),
        },
    };

    let output = HeadlessOutput::from_summary("anthropic", "claude-sonnet-4-6", summary);
    let json = serde_json::to_string(&output).unwrap();
    let decoded: HeadlessOutput = serde_json::from_str(&json).unwrap();

    assert_eq!(decoded.provider, "anthropic");
    assert_eq!(decoded.model, "claude-sonnet-4-6");
    assert_eq!(decoded.final_text, "All done.");
    assert!((decoded.metrics.cache_hit_ratio - 0.8).abs() < 1e-9);
    assert!((decoded.metrics.tool_error_rate - 0.25).abs() < 1e-9);
    assert_eq!(decoded.metrics.stop_reason, "end_turn");
}

fn scripted_provider() -> Provider {
    Provider::Mock(MockProvider::new(vec![
        Ok((
            vec![StreamEvent::ToolCallStart {
                id: "c1".to_string(),
                name: "read_file".to_string(),
            }],
            ChatResponse {
                message: Message {
                    role: Role::Assistant,
                    content: vec![ContentBlock::ToolUse {
                        id: "c1".to_string(),
                        name: "read_file".to_string(),
                        input: json!({ "path": "note.txt" }),
                    }],
                },
                usage: TokenUsage {
                    input: 50,
                    output: 20,
                    cache_read: 50,
                    cache_write: 0,
                },
                stop_reason: StopReason::ToolUse,
            },
        )),
        Ok((
            vec![StreamEvent::TextDelta("Read note.txt OK.".to_string())],
            ChatResponse {
                message: Message {
                    role: Role::Assistant,
                    content: vec![ContentBlock::Text {
                        text: "Read note.txt OK.".to_string(),
                    }],
                },
                usage: TokenUsage {
                    input: 40,
                    output: 10,
                    cache_read: 60,
                    cache_write: 0,
                },
                stop_reason: StopReason::EndTurn,
            },
        )),
    ]))
}

#[tokio::test]
async fn execute_with_engine_supports_plain_and_json_modes() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("note.txt"), "hello ruy").unwrap();

    let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());
    let mut engine_plain = AgentEngine::new(
        scripted_provider(),
        runner.clone(),
        dir.path(),
        EngineConfig::default(),
    );
    let (mut plain_out, mut plain_err) = (Vec::new(), Vec::new());
    execute_with_engine(
        &mut engine_plain,
        &HeadlessRunOptions {
            prompt: "Read note.txt",
            provider_name: "mock",
            model: "mock-1",
            json_mode: false,
        },
        None,
        &mut plain_out,
        &mut plain_err,
    )
    .await
    .unwrap();

    let plain_stdout = String::from_utf8(plain_out).unwrap();
    let plain_stderr = String::from_utf8(plain_err).unwrap();
    assert_eq!(plain_stdout, "Read note.txt OK.\n");
    assert!(plain_stderr.contains("[tool] read_file"));
    assert!(plain_stderr.contains("[ruy] turns=2"));

    let mut engine_json = AgentEngine::new(
        scripted_provider(),
        runner,
        dir.path(),
        EngineConfig::default(),
    );
    let (mut json_out, mut json_err) = (Vec::new(), Vec::new());
    execute_with_engine(
        &mut engine_json,
        &HeadlessRunOptions {
            prompt: "Read note.txt",
            provider_name: "mock",
            model: "mock-1",
            json_mode: true,
        },
        None,
        &mut json_out,
        &mut json_err,
    )
    .await
    .unwrap();

    assert!(json_err.is_empty());
    let line = String::from_utf8(json_out).unwrap();
    assert_eq!(line.lines().count(), 1);
    let parsed: HeadlessOutput = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(parsed.final_text, "Read note.txt OK.");
    assert_eq!(parsed.metrics.turns, 2);
    assert_eq!(parsed.metrics.tool_calls, 1);
    assert_eq!(parsed.metrics.tool_errors, 0);
    assert!((parsed.metrics.cache_hit_ratio - 0.55).abs() < 1e-9);
}
