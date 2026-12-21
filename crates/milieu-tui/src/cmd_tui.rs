//! Interactive `milieu tui` command runner wiring `MilieuApp` to `spawn_in_process_bridge`.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste, poll, read};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use milieu_bridge::BridgeConfig;
use milieu_bridge::vcr::VcrConfig;
use milieu_tui::{
    MilieuApp, fetch_work_items_from_daemon, resolve_daemon_socket_path, should_detach_on_event,
    spawn_in_process_bridge,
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
    let mut work_item: Option<String> = None;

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
                if val.trim().is_empty() {
                    return Err(String::from("--work-item requires a non-empty id"));
                }
                work_item = Some(val.trim().to_owned());
            }
            "--help" | "-h" => {
                println!("Usage: milieu [tui] [--socket <daemon.sock>] [--work-item <id>]");
                return Ok(());
            }
            other => return Err(format!("unknown flag for `tui`: {other}")),
        }
        i += 1;
    }

    let vcr_active = match VcrConfig::from_env() {
        Ok(Some(_)) => true,
        Ok(None) => false,
        Err(err) => return Err(err.to_string()),
    };

    let xdg_runtime = std::env::var_os("XDG_RUNTIME_DIR");
    let daemon_sock = if vcr_active && socket_path.is_none() && xdg_runtime.is_none() {
        PathBuf::from("vcr-replay.sock")
    } else {
        resolve_daemon_socket_path(
            socket_path.as_deref(),
            xdg_runtime.as_deref().map(Path::new),
        )
        .map_err(|e| e.to_string())?
    };

    let mut selected_work_item_id: Option<String> = None;
    let initial_items = if let Some(target) = &work_item {
        let items = fetch_work_items_from_daemon(&daemon_sock)?;
        let matched = items
            .iter()
            .find(|item| item.work_item_id == *target || item.name == *target)
            .ok_or_else(|| format!("unknown work item `{target}`"))?;
        selected_work_item_id = Some(matched.work_item_id.clone());
        Some(items)
    } else if !vcr_active {
        fetch_work_items_from_daemon(&daemon_sock).ok()
    } else {
        None
    };

    let handle = spawn_in_process_bridge(BridgeConfig {
        socket_path: daemon_sock,
        state_dir: resolve_xdg_state_dir(),
        client_kind: String::from("milieu-tui"),
    })
    .map_err(|e| e.to_string())?;

    let mut app = MilieuApp::new();
    app.attach_bridge(handle);
    if let Some(items) = initial_items {
        app.set_work_items(items);
    }
    if let Some(wid) = &selected_work_item_id {
        app.select_work_item(wid);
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
            if should_detach_on_event(&ev, &app, &mut last_ctrl_c) {
                break;
            }
            app.handle_terminal_event(ev);
            dirty = true;
        }
        if app.expire_status_notice(Instant::now()) {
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
