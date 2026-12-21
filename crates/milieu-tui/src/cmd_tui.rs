//! Interactive `milieu tui` command runner wiring `MilieuApp` to `spawn_in_process_bridge`.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, Event as TerminalEvent, KeyCode, KeyModifiers,
    poll, read,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use milieu_bridge::BridgeConfig;
use milieu_tui::{
    ActiveView, MilieuApp, fetch_work_items_from_daemon, resolve_daemon_socket_path,
    spawn_in_process_bridge, submit_approval_to_daemon,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        if let Err(err) = execute!(stdout, DisableBracketedPaste, LeaveAlternateScreen) {
            eprintln!("terminal restore failed: {err}");
        }
        if let Err(err) = disable_raw_mode() {
            eprintln!("disable raw mode failed: {err}");
        }
    }
}

pub(crate) fn run_tui(args: &[String]) -> Result<(), String> {
    let mut socket_path: Option<PathBuf> = None;
    let mut _work_item: Option<String> = None;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                let val = args.get(i).ok_or("--socket requires a path argument")?;
                socket_path = Some(PathBuf::from(val));
            }
            "--work-item" => {
                i += 1;
                let val = args.get(i).ok_or("--work-item requires an id")?;
                _work_item = Some(val.clone());
            }
            "--help" | "-h" => {
                println!("Usage: milieu [tui] [--socket <daemon.sock>] [--work-item <id>]");
                return Ok(());
            }
            other => return Err(format!("unknown flag for `tui`: {other}")),
        }
        i += 1;
    }

    let xdg_runtime = std::env::var_os("XDG_RUNTIME_DIR");
    let daemon_sock = resolve_daemon_socket_path(
        socket_path.as_deref(),
        xdg_runtime.as_deref().map(Path::new),
    )
    .map_err(|e| e.to_string())?;

    let handle = spawn_in_process_bridge(BridgeConfig {
        socket_path: daemon_sock.clone(),
        state_dir: resolve_xdg_state_dir(),
        client_kind: String::from("milieu-tui"),
    })
    .map_err(|e| e.to_string())?;

    let mut app = MilieuApp::new();
    app.attach_bridge(handle).map_err(|e| e.to_string())?;
    if let Ok(items) = fetch_work_items_from_daemon(&daemon_sock) {
        app.set_work_items(items);
    }

    enable_raw_mode().map_err(|e| format!("enable raw mode failed: {e}"))?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)
        .map_err(|e| format!("enter alternate screen failed: {e}"))?;
    let _guard = TerminalGuard;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend).map_err(|e| format!("terminal init failed: {e}"))?;
    terminal
        .draw(|f| app.draw(f))
        .map_err(|e| format!("initial draw failed: {e}"))?;

    let mut last_ctrl_c: Option<Instant> = None;
    loop {
        let mut dirty = false;
        if poll(Duration::from_millis(25)).map_err(|e| format!("event poll failed: {e}"))? {
            let ev = read().map_err(|e| format!("event read failed: {e}"))?;
            if should_quit_on_event(&ev, &app, &mut last_ctrl_c) {
                break;
            }
            app.handle_terminal_event(ev);
            if let Some(decision) = app.take_pending_approval_decision()
                && let Err((code, detail)) = submit_approval_to_daemon(&daemon_sock, &decision)
            {
                app.handle_resolve_park_error(&code, &detail);
            }
            dirty = true;
        }
        let pumped = app.pump_bridge_once()?;
        if pumped > 0 {
            dirty = true;
        }
        if dirty {
            terminal
                .draw(|f| app.draw(f))
                .map_err(|e| format!("draw failed: {e}"))?;
        }
    }

    Ok(())
}

fn should_quit_on_event(
    ev: &TerminalEvent,
    app: &MilieuApp,
    last_ctrl_c: &mut Option<Instant>,
) -> bool {
    let TerminalEvent::Key(key) = ev else {
        return false;
    };
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('d') {
        return app.active_view() == ActiveView::Chat && app.composer_text().is_empty();
    }
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        let now = Instant::now();
        if let Some(prev) = *last_ctrl_c
            && now.duration_since(prev) <= Duration::from_millis(800)
        {
            return true;
        }
        *last_ctrl_c = Some(now);
    }
    false
}

fn resolve_xdg_state_dir() -> Option<PathBuf> {
    if let Ok(state) = std::env::var("XDG_STATE_HOME")
        && !state.trim().is_empty()
    {
        return Some(PathBuf::from(state).join("milieu"));
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return Some(PathBuf::from(home).join(".local/state/milieu"));
    }
    None
}
