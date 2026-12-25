mod app;
mod app_events;
mod commands;
mod input;
mod markdown;
mod render;
mod render_feed;
mod render_modal;
mod render_panels;
mod setup;
mod setup_filters;
mod theme;

use std::io;
use std::time::Duration;

use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyEventKind, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use crate::cli::CliArgs;
use crate::config::Config;
use crate::config_store::load_env_map;
use crate::engine::permissions::PermissionMode;
use crate::engine::state::{AgentEvent, UserCommand};
use crate::engine::{AgentEngine, EngineConfig};
use crate::error::RuyError;
use crate::provider::Provider;
use crate::session::{SessionRecord, SessionStore};
use crate::tools::ToolRunner;
use crate::tools::sandbox::WorkspaceRoot;
use crate::tools::web::WebSearchConfig;
use crate::tui::app::{AppState, FeedItem, UiAction};

const POLL_INTERVAL: Duration = Duration::from_millis(33);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(200);

/// RAII guard that always restores raw mode, mouse capture, paste mode, and alternate screen.
struct TerminalGuard;

impl TerminalGuard {
    fn new() -> Result<Self, RuyError> {
        enable_raw_mode()
            .map_err(|err| RuyError::Config(format!("failed to enable raw mode: {err}")))?;
        if let Err(err) = execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        ) {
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
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            DisableMouseCapture,
            LeaveAlternateScreen
        );
        let _ = disable_raw_mode();
    }
}

/// Launches the full-screen interactive TUI wired to `AgentEngine::run_loop`.
/// When `config` is `None`, opens directly in the interactive provider/key setup modal.
pub fn run_tui(args: &CliArgs, config: Option<&Config>) -> Result<u8, RuyError> {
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
    let web_cfg = WebSearchConfig::from_env_map(&load_env_map());
    let web_name = web_cfg.as_ref().map(|w| w.provider_name.clone());
    let tools = ToolRunner::new(ws).with_web_search(web_cfg);
    let provider = config.map(Provider::from_config).transpose()?;
    let engine_config = EngineConfig {
        max_turns: u32::try_from(args.max_turns).unwrap_or(u32::MAX),
        reasoning: args.reasoning,
        permission_mode: PermissionMode::Interactive,
        ..EngineConfig::default()
    };
    let mut engine = AgentEngine::with_optional_provider(provider, tools, &cwd, engine_config);

    let (provider_name, model_name) = match config {
        Some(cfg) => (cfg.provider_name.clone(), cfg.model.clone()),
        None => ("unconfigured".to_string(), "select-model".to_string()),
    };

    if let Some(session_path) = &args.session {
        let store = SessionStore::open(session_path).map_err(RuyError::Config)?;
        store
            .append(&SessionRecord::Header {
                version: 2,
                model: model_name.clone(),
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

    let mut app = AppState::new(provider_name, model_name, workspace_name, args.reasoning);
    app.web_provider = web_name;
    if config.is_none() {
        app.configured = false;
        app.open_provider_modal();
        app.set_toast("No API key found · select a provider to get started");
    }

    let loop_result = run_event_loop(&mut app, &cmd_tx, &mut event_rx);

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

        if let Some(cmd) = app.pop_next_queued() {
            send_cmd(app, cmd_tx, cmd);
        }

        terminal
            .draw(|frame| render::draw(frame, app))
            .map_err(|err| RuyError::Config(format!("terminal draw failed: {err}")))?;

        let ready = event::poll(POLL_INTERVAL)
            .map_err(|err| RuyError::Config(format!("terminal event poll failed: {err}")))?;
        if ready {
            let ev = event::read()
                .map_err(|err| RuyError::Config(format!("terminal event read failed: {err}")))?;
            match ev {
                Event::Key(key) if key.kind == KeyEventKind::Press => match app.handle_key(key) {
                    UiAction::None => {}
                    UiAction::Send(cmd) => send_cmd(app, cmd_tx, cmd),
                    UiAction::Quit => break,
                },
                Event::Mouse(mouse) => match mouse.kind {
                    MouseEventKind::ScrollUp => app.handle_mouse_scroll(true),
                    MouseEventKind::ScrollDown => app.handle_mouse_scroll(false),
                    _ => {}
                },
                Event::Paste(text) => app.paste_text(&text),
                _ => {}
            }
        }

        app.advance_tick();
    }

    Ok(())
}

fn send_cmd(app: &mut AppState, cmd_tx: &mpsc::Sender<UserCommand>, cmd: UserCommand) {
    if let Err(err) = cmd_tx.try_send(cmd) {
        app.feed
            .push(FeedItem::System(format!("command queue error: {err}")));
    }
}
