mod app;
mod app_events;
mod markdown;
mod render;

use std::io;
use std::time::Duration;

use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use crate::cli::CliArgs;
use crate::config::Config;
use crate::engine::permissions::PermissionMode;
use crate::engine::state::{AgentEvent, UserCommand};
use crate::engine::{AgentEngine, EngineConfig};
use crate::error::RuyError;
use crate::provider::Provider;
use crate::session::{SessionRecord, SessionStore};
use crate::tools::ToolRunner;
use crate::tools::sandbox::WorkspaceRoot;
use crate::tui::app::{AppState, FeedItem, UiAction};

const POLL_INTERVAL: Duration = Duration::from_millis(33);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(200);

/// RAII guard that always restores raw mode and the alternate screen on drop.
struct TerminalGuard;

impl TerminalGuard {
    fn new() -> Result<Self, RuyError> {
        enable_raw_mode()
            .map_err(|err| RuyError::Config(format!("failed to enable raw mode: {err}")))?;
        if let Err(err) = execute!(io::stdout(), EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(RuyError::Config(format!(
                "failed to enter alternate screen: {err}"
            )));
        }
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        let _ = disable_raw_mode();
    }
}

/// Launches the full-screen interactive TUI wired to `AgentEngine::run_loop`.
pub fn run_tui(args: &CliArgs, config: &Config) -> Result<u8, RuyError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|err| RuyError::Config(format!("failed to start async runtime: {err}")))?;

    let cwd = std::env::current_dir()
        .map_err(|err| RuyError::Config(format!("failed to read current directory: {err}")))?;
    let workspace_name = cwd
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("workspace")
        .to_string();

    let ws = WorkspaceRoot::new(&cwd).map_err(RuyError::Config)?;
    let tools = ToolRunner::new(ws);
    let provider = Provider::from_config(config)?;
    let engine_config = EngineConfig {
        max_turns: u32::try_from(args.max_turns).unwrap_or(u32::MAX),
        reasoning: args.reasoning,
        permission_mode: PermissionMode::Interactive,
        ..EngineConfig::default()
    };
    let mut engine = AgentEngine::new(provider, tools, &cwd, engine_config);

    if let Some(session_path) = &args.session {
        let store = SessionStore::open(session_path).map_err(RuyError::Config)?;
        store
            .append(&SessionRecord::Header {
                version: 2,
                model: config.model.clone(),
                workspace: cwd.display().to_string(),
            })
            .map_err(RuyError::Config)?;
        engine = engine.with_session(store);
    }

    let (cmd_tx, cmd_rx) = mpsc::channel::<UserCommand>(32);
    let (event_tx, mut event_rx) = mpsc::channel::<AgentEvent>(256);
    let engine_task = runtime.spawn(async move {
        engine.run_loop(cmd_rx, event_tx).await;
    });

    let mut app = AppState::new(
        config.provider_name.clone(),
        config.model.clone(),
        workspace_name,
        args.reasoning,
    );

    let loop_result = run_event_loop(&mut app, &cmd_tx, &mut event_rx);

    // Drop command channel so `run_loop` exits promptly, then stop runtime cleanly.
    drop(cmd_tx);
    engine_task.abort();
    runtime.shutdown_timeout(SHUTDOWN_TIMEOUT);

    loop_result?;
    Ok(0)
}

fn run_event_loop(
    app: &mut AppState,
    cmd_tx: &mpsc::Sender<UserCommand>,
    event_rx: &mut mpsc::Receiver<AgentEvent>,
) -> Result<(), RuyError> {
    let _guard = TerminalGuard::new()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)
        .map_err(|err| RuyError::Config(format!("failed to initialize terminal: {err}")))?;

    loop {
        while let Ok(ev) = event_rx.try_recv() {
            app.handle_agent_event(ev);
        }

        terminal
            .draw(|frame| render::draw(frame, app))
            .map_err(|err| RuyError::Config(format!("terminal draw failed: {err}")))?;

        let ready = event::poll(POLL_INTERVAL)
            .map_err(|err| RuyError::Config(format!("terminal event poll failed: {err}")))?;
        if ready {
            let ev = event::read()
                .map_err(|err| RuyError::Config(format!("terminal event read failed: {err}")))?;
            if let Event::Key(key) = ev
                && key.kind == KeyEventKind::Press
            {
                match app.handle_key(key) {
                    UiAction::None => {}
                    UiAction::Send(cmd) => {
                        if let Err(err) = cmd_tx.try_send(cmd) {
                            app.feed
                                .push(FeedItem::System(format!("command queue error: {err}")));
                        }
                    }
                    UiAction::Quit => break,
                }
            }
        }

        app.tick = app.tick.wrapping_add(1);
    }

    Ok(())
}
