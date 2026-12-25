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

fn alt(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::ALT)
}

fn type_str(app: &mut AppState, text: &str) {
    for ch in text.chars() {
        app.handle_key(key(KeyCode::Char(ch)));
    }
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
    app.handle_agent_event(AgentEvent::SteerApplied("keep it short".into()));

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
    assert!(matches!(&app.feed[1], FeedItem::Assistant(t) if t == "Hello world"));
    assert!(matches!(
        &app.feed[2],
        FeedItem::Tool { id, done: true, is_error: false, preview, .. }
            if id == "t1" && preview == "line 1"
    ));
    assert_eq!(app.feed[3], FeedItem::Steer("keep it short".into()));
    assert!(matches!(&app.feed[4], FeedItem::System(msg) if msg.contains("5000")));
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

    app.handle_agent_event(req);
    assert_eq!(
        app.handle_key(key(KeyCode::Esc)),
        UiAction::Send(UserCommand::Cancel)
    );
}

#[test]
fn queueing_steering_and_auto_dispatch_when_idle() {
    let mut app = new_app();
    app.handle_agent_event(AgentEvent::StateChanged(AgentState::Streaming));

    // Enter while busy queues the prompt instead of dropping it.
    type_str(&mut app, "second task");
    assert_eq!(app.handle_key(key(KeyCode::Enter)), UiAction::None);
    assert_eq!(app.queue.len(), 1);

    // Alt+S while busy dispatches a live Steer command.
    type_str(&mut app, "use zero alloc");
    assert_eq!(
        app.handle_key(alt(KeyCode::Char('s'))),
        UiAction::Send(UserCommand::Steer("use zero alloc".into()))
    );
    assert_eq!(app.pending_steers, 1);

    // Alt+Up pops queued item back into composer for editing, then re-queue it.
    app.handle_key(alt(KeyCode::Up));
    assert_eq!(app.input, "second task");
    assert!(app.queue.is_empty());
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.queue.len(), 1);

    // When engine returns to Idle, pop_next_queued dispatches the queued prompt.
    app.handle_agent_event(AgentEvent::Done(RunSummary {
        final_text: "ok".into(),
        metrics: RunMetrics {
            stop_reason: "end_turn".into(),
            ..RunMetrics::default()
        },
    }));
    assert_eq!(
        app.pop_next_queued(),
        Some(UserCommand::Prompt("second task".into()))
    );
    assert!(app.queue.is_empty());
}

#[test]
fn cursor_editing_slash_autocomplete_and_commands() {
    let mut app = new_app();
    type_str(&mut app, "hllo");
    app.handle_key(key(KeyCode::Left));
    app.handle_key(key(KeyCode::Left));
    app.handle_key(key(KeyCode::Left));
    app.handle_key(key(KeyCode::Char('e')));
    assert_eq!(app.input, "hello");

    app.handle_key(key(KeyCode::End));
    app.handle_key(ctrl('w'));
    assert!(app.input.is_empty());

    // Slash command Tab completion and execution.
    type_str(&mut app, "/reas");
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.input, "/reasoning ");
    type_str(&mut app, "high");
    assert_eq!(
        app.handle_key(key(KeyCode::Enter)),
        UiAction::Send(UserCommand::SetReasoning(ReasoningEffort::High))
    );
    assert_eq!(app.reasoning, ReasoningEffort::High);

    // Ctrl+T toggles thinking visibility.
    assert!(!app.show_thinking);
    app.handle_key(ctrl('t'));
    assert!(app.show_thinking);

    // /clear sends UserCommand::Clear and clears feed.
    app.feed.push(FeedItem::User("old".into()));
    type_str(&mut app, "/clear");
    assert_eq!(
        app.handle_key(key(KeyCode::Enter)),
        UiAction::Send(UserCommand::Clear)
    );
    assert!(app.feed.is_empty());

    // /quit exits cleanly.
    type_str(&mut app, "/quit");
    assert_eq!(app.handle_key(key(KeyCode::Enter)), UiAction::Quit);
}

#[test]
fn provider_model_and_key_modals_work_end_to_end() {
    let mut app = new_app();

    // /provider opens provider picker; selecting ollama (local, no key required) switches live.
    type_str(&mut app, "/provider");
    assert_eq!(app.handle_key(key(KeyCode::Enter)), UiAction::None);
    assert!(app.modal.is_some());
    for _ in 0..20 {
        app.handle_key(key(KeyCode::Down));
    }
    let action = app.handle_key(key(KeyCode::Enter));
    assert!(matches!(action, UiAction::Send(UserCommand::SetConfig(_))));
    assert_eq!(app.provider, "ollama");
    assert!(app.modal.is_none());

    // /model opens model picker, arrowing picks a preset, Enter applies it.
    type_str(&mut app, "/model");
    app.handle_key(key(KeyCode::Enter));
    assert!(app.modal.is_some());
    app.handle_key(key(KeyCode::Down));
    let action = app.handle_key(key(KeyCode::Enter));
    assert!(matches!(action, UiAction::Send(UserCommand::SetConfig(_))));
    assert_eq!(app.model, "llama3.3");

    // /key opens masked key modal; Tab toggles save off (session-only) and paste fills key.
    type_str(&mut app, "/key");
    app.handle_key(key(KeyCode::Enter));
    assert!(app.modal.is_some());
    app.handle_key(key(KeyCode::Tab));
    app.paste_text("sk-session-only\n");
    let action = app.handle_key(key(KeyCode::Enter));
    assert!(matches!(action, UiAction::Send(UserCommand::SetConfig(_))));
    assert!(app.modal.is_none());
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
