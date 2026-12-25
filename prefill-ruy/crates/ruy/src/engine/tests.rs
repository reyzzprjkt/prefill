use std::fs;

use serde_json::json;
use tempfile::tempdir;
use tokio::sync::mpsc;

use super::permissions::PermissionMode;
use super::state::{AgentEvent, AgentState, UserCommand};
use super::{AgentEngine, EngineConfig};
use crate::provider::mock::MockProvider;
use crate::provider::{ChatResponse, Provider, StopReason, StreamEvent};
use crate::session::{SessionRecord, SessionStore};
use crate::tools::ToolRunner;
use crate::tools::sandbox::WorkspaceRoot;
use crate::types::{ContentBlock, Message, Role, TokenUsage};

fn usage(input: u64, output: u64) -> TokenUsage {
    TokenUsage {
        input,
        output,
        cache_read: 0,
        cache_write: 0,
    }
}

fn tool_turn(id: &str, name: &str, input: serde_json::Value) -> (Vec<StreamEvent>, ChatResponse) {
    (
        vec![StreamEvent::ToolCallStart {
            id: id.to_string(),
            name: name.to_string(),
        }],
        ChatResponse {
            message: Message {
                role: Role::Assistant,
                content: vec![ContentBlock::ToolUse {
                    id: id.to_string(),
                    name: name.to_string(),
                    input,
                }],
            },
            usage: usage(50, 20),
            stop_reason: StopReason::ToolUse,
        },
    )
}

fn text_turn(text: &str) -> (Vec<StreamEvent>, ChatResponse) {
    (
        vec![StreamEvent::TextDelta(text.to_string())],
        ChatResponse {
            message: Message {
                role: Role::Assistant,
                content: vec![ContentBlock::Text {
                    text: text.to_string(),
                }],
            },
            usage: usage(40, 10),
            stop_reason: StopReason::EndTurn,
        },
    )
}

#[tokio::test]
async fn multi_turn_read_edit_finish_updates_disk_metrics_and_session() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("hello.txt");
    fs::write(&file_path, "hello world\n").unwrap();
    let session_path = dir.path().join("session.jsonl");
    let store = SessionStore::open(&session_path).unwrap();

    let provider = Provider::Mock(MockProvider::new(vec![
        Ok(tool_turn("t1", "read_file", json!({ "path": "hello.txt" }))),
        Ok(tool_turn(
            "t2",
            "edit_file",
            json!({
                "path": "hello.txt",
                "old_str": "world",
                "new_str": "ruy"
            }),
        )),
        Ok(text_turn("Updated hello.txt.")),
    ]));
    let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());
    let mut engine =
        AgentEngine::new(provider, runner, dir.path(), EngineConfig::default()).with_session(store);

    let (tx, mut rx) = mpsc::channel(64);
    let summary = engine
        .run_prompt("Replace world with ruy", &tx)
        .await
        .unwrap();
    drop(tx);

    assert_eq!(fs::read_to_string(&file_path).unwrap(), "hello ruy\n");
    assert_eq!(summary.final_text, "Updated hello.txt.");
    assert_eq!(summary.metrics.turns, 3);
    assert_eq!(summary.metrics.tool_calls, 2);
    assert_eq!(summary.metrics.tool_errors, 0);
    assert_eq!(summary.metrics.total_usage.input, 140);
    assert_eq!(summary.metrics.total_usage.output, 50);
    assert_eq!(summary.metrics.stop_reason, "end_turn");
    assert_eq!(engine.state(), AgentState::Idle);

    let mut events = Vec::new();
    while let Some(ev) = rx.recv().await {
        events.push(ev);
    }
    assert!(events.iter().any(|e| matches!(e, AgentEvent::Done(_))));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta(t) if t == "Updated hello.txt."))
    );

    let records = SessionStore::load(&session_path).unwrap();
    assert_eq!(records.len(), 7);
    assert!(matches!(
        records.last(),
        Some(SessionRecord::Metrics { .. })
    ));
}

#[tokio::test]
async fn interactive_denial_blocks_write_and_pairs_error_tool_result() {
    let dir = tempdir().unwrap();
    let target = dir.path().join("blocked.txt");

    let provider = Provider::Mock(MockProvider::new(vec![
        Ok(tool_turn(
            "w1",
            "write_file",
            json!({ "path": "blocked.txt", "content": "nope" }),
        )),
        Ok(text_turn("Okay, skipped writing blocked.txt.")),
    ]));
    let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());
    let config = EngineConfig {
        permission_mode: PermissionMode::Interactive,
        ..EngineConfig::default()
    };
    let mut engine = AgentEngine::new(provider, runner, dir.path(), config);

    let (cmd_tx, mut cmd_rx) = mpsc::channel(8);
    let (ev_tx, mut ev_rx) = mpsc::channel(32);

    let responder = tokio::spawn(async move {
        while let Some(ev) = ev_rx.recv().await {
            if let AgentEvent::ApprovalRequired { id, .. } = ev {
                let _ = cmd_tx
                    .send(UserCommand::Deny {
                        tool_use_id: id,
                        reason: Some("do not create".to_string()),
                    })
                    .await;
            }
        }
    });

    let summary = engine
        .run_prompt_with_commands("Write blocked.txt", Some(&mut cmd_rx), &ev_tx)
        .await
        .unwrap();
    drop(ev_tx);
    responder.await.unwrap();

    assert!(!target.exists());
    assert_eq!(summary.metrics.tool_calls, 1);
    assert_eq!(summary.metrics.tool_errors, 1);
    assert_eq!(summary.metrics.stop_reason, "end_turn");

    let tool_result = &engine.messages()[2];
    assert_eq!(tool_result.role, Role::User);
    assert!(matches!(
        &tool_result.content[0],
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error: true,
        } if tool_use_id == "w1" && content.contains("do not create")
    ));
}

#[tokio::test]
async fn doom_loop_redirects_at_three_and_aborts_at_five() {
    let dir = tempdir().unwrap();
    let turns = (1..=6)
        .map(|i| {
            Ok(tool_turn(
                &format!("f{i}"),
                "read_file",
                json!({ "path": "missing.txt" }),
            ))
        })
        .collect();

    let provider = Provider::Mock(MockProvider::new(turns));
    let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());
    let mut engine = AgentEngine::new(provider, runner, dir.path(), EngineConfig::default());

    let (ev_tx, mut ev_rx) = mpsc::channel(64);
    let summary = engine
        .run_prompt("Keep reading missing.txt", &ev_tx)
        .await
        .unwrap();
    drop(ev_tx);

    assert_eq!(summary.metrics.turns, 5);
    assert_eq!(summary.metrics.tool_calls, 5);
    assert_eq!(summary.metrics.tool_errors, 5);
    assert_eq!(summary.metrics.stop_reason, "doom_loop");

    let mut finished = Vec::new();
    while let Some(ev) = ev_rx.recv().await {
        if let AgentEvent::ToolFinished(out) = ev {
            finished.push(out);
        }
    }
    assert_eq!(finished.len(), 5);
    assert!(!finished[1].content.contains("Repeated identical failure"));
    assert!(finished[2].content.contains("Repeated identical failure"));
    assert!(
        finished[4]
            .content
            .contains("Aborting: repeated identical failure")
    );
}

#[tokio::test]
async fn max_turns_exhaustion_stops_cleanly() {
    let dir = tempdir().unwrap();
    let provider = Provider::Mock(MockProvider::new(vec![
        Ok(tool_turn("t1", "list_dir", json!({}))),
        Ok(tool_turn("t2", "list_dir", json!({}))),
    ]));
    let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());
    let config = EngineConfig {
        max_turns: 2,
        ..EngineConfig::default()
    };
    let mut engine = AgentEngine::new(provider, runner, dir.path(), config);

    let (ev_tx, _ev_rx) = mpsc::channel(32);
    let summary = engine.run_prompt("Loop", &ev_tx).await.unwrap();
    assert_eq!(summary.metrics.turns, 2);
    assert_eq!(summary.metrics.stop_reason, "max_turns");
}

#[tokio::test]
async fn cancel_during_running_bash_tool_stops_promptly_and_pairs_tool_result() {
    use std::time::{Duration, Instant};

    let dir = tempdir().unwrap();
    let provider = Provider::Mock(MockProvider::new(vec![Ok(tool_turn(
        "b1",
        "bash",
        json!({ "command": "sleep 30" }),
    ))]));
    let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());
    let mut engine = AgentEngine::new(provider, runner, dir.path(), EngineConfig::default());

    let (cmd_tx, mut cmd_rx) = mpsc::channel(8);
    let (ev_tx, mut ev_rx) = mpsc::channel(32);

    let canceller = tokio::spawn(async move {
        while let Some(ev) = ev_rx.recv().await {
            if matches!(ev, AgentEvent::StateChanged(AgentState::RunningTools)) {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let _ = cmd_tx.send(UserCommand::Cancel).await;
                break;
            }
        }
    });

    let start = Instant::now();
    let summary = engine
        .run_prompt_with_commands("Sleep forever", Some(&mut cmd_rx), &ev_tx)
        .await
        .unwrap();
    let elapsed = start.elapsed();
    drop(ev_tx);
    canceller.await.unwrap();

    assert!(
        elapsed < Duration::from_secs(2),
        "expected prompt cancel during bash execution, took {elapsed:?}"
    );
    assert_eq!(summary.metrics.stop_reason, "cancelled");
    assert_eq!(summary.metrics.tool_calls, 1);
    assert_eq!(summary.metrics.tool_errors, 1);
    assert_eq!(engine.state(), AgentState::Idle);

    let tool_result = &engine.messages()[2];
    assert_eq!(tool_result.role, Role::User);
    assert!(matches!(
        &tool_result.content[0],
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error: true,
        } if tool_use_id == "b1" && content == "cancelled by user"
    ));
}

fn has_nudge(messages: &[Message]) -> bool {
    messages.iter().flat_map(|m| &m.content).any(|b| {
        matches!(b, ContentBlock::ToolResult { content, .. } if content.contains("turns exploring without editing"))
    })
}

async fn run_exploration_case(turns: usize, edit_first: bool) -> Vec<Message> {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), "x\n").unwrap();
    let script = (0..turns)
        .map(|i| {
            let (name, args) = if edit_first && i == 0 {
                (
                    "edit_file",
                    json!({ "path": "a.txt", "old_str": "x", "new_str": "y" }),
                )
            } else {
                ("list_dir", json!({}))
            };
            Ok(tool_turn(&format!("t{i}"), name, args))
        })
        .chain(std::iter::once(Ok(text_turn("done"))))
        .collect();
    let mut engine = AgentEngine::new(
        Provider::Mock(MockProvider::new(script)),
        ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap()),
        dir.path(),
        EngineConfig::default(),
    );
    let (tx, _) = mpsc::channel(16);
    engine.run_prompt("explore", &tx).await.unwrap();
    engine.messages().to_vec()
}

#[tokio::test]
async fn exploration_nudge_fires_only_at_turn_12_without_edits() {
    assert!(!has_nudge(&run_exploration_case(11, false).await));
    assert!(!has_nudge(&run_exploration_case(12, true).await));
    let nudged = run_exploration_case(12, false).await;
    assert!(has_nudge(&nudged));
    assert!(matches!(
        nudged[nudged.len() - 2].content.last(),
        Some(ContentBlock::ToolResult { content, .. }) if content.contains("12 turns exploring without editing")
    ));
}
