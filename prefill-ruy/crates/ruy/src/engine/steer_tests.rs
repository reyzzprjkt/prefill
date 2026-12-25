use serde_json::json;
use tempfile::tempdir;
use tokio::sync::mpsc;

use super::state::{AgentEvent, UserCommand};
use super::{AgentEngine, EngineConfig};
use crate::provider::mock::MockProvider;
use crate::provider::{ChatResponse, Provider, StopReason, StreamEvent};
use crate::tools::ToolRunner;
use crate::tools::sandbox::WorkspaceRoot;
use crate::types::{ContentBlock, Message, ReasoningEffort, Role, TokenUsage};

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
            usage: TokenUsage {
                input: 20,
                output: 10,
                cache_read: 0,
                cache_write: 0,
            },
            stop_reason: StopReason::EndTurn,
        },
    )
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
            usage: TokenUsage {
                input: 30,
                output: 15,
                cache_read: 0,
                cache_write: 0,
            },
            stop_reason: StopReason::ToolUse,
        },
    )
}

#[tokio::test]
async fn steer_injects_user_guidance_and_continues_turn() {
    let dir = tempdir().unwrap();
    let provider = Provider::Mock(MockProvider::new(vec![
        Ok(text_turn("Initial answer.")),
        Ok(text_turn("Updated per steering.")),
    ]));
    let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());
    let mut engine = AgentEngine::new(provider, runner, dir.path(), EngineConfig::default());

    let (cmd_tx, mut cmd_rx) = mpsc::channel(8);
    let (ev_tx, mut ev_rx) = mpsc::channel(32);
    cmd_tx
        .send(UserCommand::Steer("Actually keep it concise".into()))
        .await
        .unwrap();

    let summary = engine
        .run_prompt_with_commands("Explain this", Some(&mut cmd_rx), &ev_tx)
        .await
        .unwrap();
    drop(ev_tx);

    assert_eq!(summary.final_text, "Updated per steering.");
    assert_eq!(summary.metrics.turns, 2);
    let mut applied = Vec::new();
    while let Some(ev) = ev_rx.recv().await {
        if let AgentEvent::SteerApplied(msg) = ev {
            applied.push(msg);
        }
    }
    assert_eq!(applied, vec!["Actually keep it concise"]);
}

#[tokio::test]
async fn steer_appends_to_tool_result_user_message_preserving_role_alternation() {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
    let provider = Provider::Mock(MockProvider::new(vec![
        Ok(tool_turn("t1", "read_file", json!({ "path": "a.txt" }))),
        Ok(text_turn("Done with steer.")),
    ]));
    let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());
    let mut engine = AgentEngine::new(provider, runner, dir.path(), EngineConfig::default());

    let (cmd_tx, mut cmd_rx) = mpsc::channel(8);
    let (ev_tx, _ev_rx) = mpsc::channel(32);
    cmd_tx
        .send(UserCommand::Steer("Focus on line 1".into()))
        .await
        .unwrap();

    let summary = engine
        .run_prompt_with_commands("Inspect a.txt", Some(&mut cmd_rx), &ev_tx)
        .await
        .unwrap();
    assert_eq!(summary.final_text, "Done with steer.");
    // Verify strict User -> Assistant -> User (tool_result + steer) -> Assistant alternation.
    let roles: Vec<Role> = engine.messages().iter().map(|m| m.role).collect();
    assert_eq!(
        roles,
        vec![Role::User, Role::Assistant, Role::User, Role::Assistant]
    );
}

#[tokio::test]
async fn run_loop_handles_clear_and_set_reasoning() {
    let dir = tempdir().unwrap();
    let provider = Provider::Mock(MockProvider::new(vec![Ok(text_turn("ok"))]));
    let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());
    let mut engine = AgentEngine::new(provider, runner, dir.path(), EngineConfig::default());

    let (cmd_tx, cmd_rx) = mpsc::channel(8);
    let (ev_tx, _ev_rx) = mpsc::channel(32);
    cmd_tx.send(UserCommand::Prompt("hi".into())).await.unwrap();
    cmd_tx
        .send(UserCommand::SetReasoning(ReasoningEffort::High))
        .await
        .unwrap();
    cmd_tx.send(UserCommand::Clear).await.unwrap();
    drop(cmd_tx);

    engine.run_loop(cmd_rx, ev_tx).await;
    assert!(engine.messages().is_empty());
}
