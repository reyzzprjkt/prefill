use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{AppState, FeedItem, UiAction};
use crate::engine::permissions::RiskLevel;
use crate::engine::state::{AgentEvent, AgentState, RunSummary, UserCommand};
use crate::metrics::{RunMetrics, TurnMetrics};
use crate::tools::ToolOutput;
use crate::types::{ReasoningEffort, TokenUsage};

fn new_app() -> AppState {
    AppState::new(
        "anthropic",
        "claude-sonnet-4-6",
        "prefill-ruy",
        ReasoningEffort::Medium,
    )
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(ch: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL)
}

#[test]
fn streaming_events_populate_feed_and_metrics_without_double_counting() {
    let mut app = new_app();
    app.handle_agent_event(AgentEvent::StateChanged(AgentState::Streaming));
    app.handle_agent_event(AgentEvent::ThinkingDelta("plan".into()));
    app.handle_agent_event(AgentEvent::TextDelta("Hello ".into()));
    app.handle_agent_event(AgentEvent::TextDelta("world".into()));
    assert_eq!(app.agent_state, AgentState::Streaming);
    assert_eq!(app.streaming_text, "Hello world");
    assert_eq!(app.feed, vec![FeedItem::Thinking("plan".into())]);

    app.handle_agent_event(AgentEvent::ToolStart {
        id: "t1".into(),
        name: "read_file".into(),
    });
    app.handle_agent_event(AgentEvent::ToolFinished(ToolOutput::ok(
        "t1",
        "line 1\nline 2",
    )));

    let usage = TokenUsage {
        input: 100,
        output: 50,
        cache_read: 400,
        cache_write: 0,
    };
    app.handle_agent_event(AgentEvent::TurnFinished(TurnMetrics {
        turn: 1,
        usage,
        tool_calls: 1,
        tool_errors: 0,
        ttft_ms: Some(12),
        duration_ms: 80,
    }));
    app.handle_agent_event(AgentEvent::Compacted {
        before_tokens: 5000,
        after_tokens: 2000,
    });
    app.handle_agent_event(AgentEvent::Done(RunSummary {
        final_text: "done".into(),
        metrics: RunMetrics {
            turns: 1,
            total_usage: usage,
            tool_calls: 1,
            tool_errors: 0,
            ..RunMetrics::default()
        },
    }));

    assert_eq!(app.agent_state, AgentState::Idle);
    assert_eq!(app.total_usage, usage);
    assert_eq!(app.tool_calls, 1);
    assert_eq!(app.tool_errors, 0);
    assert!(matches!(
        &app.feed[1],
        FeedItem::Assistant(text) if text == "Hello world"
    ));
    assert!(matches!(
        &app.feed[2],
        FeedItem::Tool { id, done: true, is_error: false, preview, .. }
            if id == "t1" && preview == "line 1"
    ));
    assert!(matches!(
        &app.feed[3],
        FeedItem::System(msg) if msg.contains("5000 -> 2000")
    ));
}

#[test]
fn approval_keys_approve_deny_and_cancel() {
    let mut app = new_app();
    let req = AgentEvent::ApprovalRequired {
        id: "call_9".into(),
        name: "edit_file".into(),
        risk: RiskLevel::Write,
        preview: "edit_file: src/main.rs".into(),
    };

    app.handle_agent_event(req.clone());
    assert_eq!(
        app.handle_key(key(KeyCode::Char('y'))),
        UiAction::Send(UserCommand::Approve {
            tool_use_id: "call_9".into(),
        })
    );
    assert!(app.pending_approval.is_none());

    app.handle_agent_event(req.clone());
    assert_eq!(
        app.handle_key(key(KeyCode::Char('N'))),
        UiAction::Send(UserCommand::Deny {
            tool_use_id: "call_9".into(),
            reason: Some("denied in TUI".into()),
        })
    );
    assert!(app.pending_approval.is_none());

    app.handle_agent_event(req);
    assert_eq!(
        app.handle_key(key(KeyCode::Esc)),
        UiAction::Send(UserCommand::Cancel)
    );
    assert!(app.pending_approval.is_none());
}

#[test]
fn typing_submit_slash_commands_and_history() {
    let mut app = new_app();
    for ch in "hi".chars() {
        assert_eq!(app.handle_key(key(KeyCode::Char(ch))), UiAction::None);
    }
    assert_eq!(
        app.handle_key(key(KeyCode::Enter)),
        UiAction::Send(UserCommand::Prompt("hi".into()))
    );
    assert!(app.input.is_empty());
    assert_eq!(app.feed, vec![FeedItem::User("hi".into())]);

    // History navigation restores previous prompt.
    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.input, "hi");
    app.handle_key(key(KeyCode::Down));
    assert!(app.input.is_empty());

    // Slash commands.
    for cmd in "/help".chars() {
        app.handle_key(key(KeyCode::Char(cmd)));
    }
    assert_eq!(app.handle_key(key(KeyCode::Enter)), UiAction::None);
    assert!(matches!(&app.feed[1], FeedItem::System(_)));

    for cmd in "/clear".chars() {
        app.handle_key(key(KeyCode::Char(cmd)));
    }
    assert_eq!(app.handle_key(key(KeyCode::Enter)), UiAction::None);
    assert!(app.feed.is_empty());

    for cmd in "/quit".chars() {
        app.handle_key(key(KeyCode::Char(cmd)));
    }
    assert_eq!(app.handle_key(key(KeyCode::Enter)), UiAction::Quit);
}

#[test]
fn ctrl_c_cancels_when_busy_and_quits_when_idle() {
    let mut app = new_app();
    assert_eq!(app.handle_key(ctrl('c')), UiAction::Quit);

    app.handle_agent_event(AgentEvent::StateChanged(AgentState::Streaming));
    assert_eq!(
        app.handle_key(ctrl('c')),
        UiAction::Send(UserCommand::Cancel)
    );
    assert_eq!(
        app.handle_key(key(KeyCode::Esc)),
        UiAction::Send(UserCommand::Cancel)
    );
}
