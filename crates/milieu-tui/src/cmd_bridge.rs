//! `milieu bridge` subcommand serving Tau JSON-lines over UDS or stdio.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use milieu_bridge::{
    BridgeConfig, BridgeError, HexCoreBridge, bind_tau_listener, default_daemon_socket_path,
};
use milieu_core::{BoundedJsonlReader, DEFAULT_MAX_REQUEST_BYTES};

pub(crate) fn run_bridge(args: &[String]) -> Result<(), String> {
    let mut socket_path: Option<PathBuf> = None;
    let mut tau_socket: Option<PathBuf> = None;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                let val = args.get(i).ok_or("--socket requires a path argument")?;
                socket_path = Some(PathBuf::from(val));
            }
            "--tau-socket" => {
                i += 1;
                let val = args.get(i).ok_or("--tau-socket requires a path argument")?;
                tau_socket = Some(PathBuf::from(val));
            }
            "--help" | "-h" => {
                println!("Usage: milieu bridge [--socket <daemon.sock>] [--tau-socket <tau.sock>]");
                return Ok(());
            }
            other => return Err(format!("unknown flag for `bridge`: {other}")),
        }
        i += 1;
    }

    let daemon_sock = match socket_path {
        Some(p) => p,
        None => default_daemon_socket_path().map_err(|e| e.to_string())?,
    };

    smol::block_on(async move {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: daemon_sock,
            state_dir: None,
            client_kind: String::from("milieu-bridge"),
        })
        .await
        .map_err(|e| e.to_string())?;

        if let Some(tau_path) = tau_socket {
            let listener = bind_tau_listener(&tau_path).map_err(|e| e.to_string())?;
            eprintln!("milieu bridge listening on {}", tau_path.display());
            loop {
                match listener.accept() {
                    Ok((stream, _addr)) => {
                        if let Err(err) = bridge.serve_tau_stream(stream).await {
                            eprintln!("tau client stream ended with error: {err}");
                            if matches!(err, BridgeError::Io(_)) {
                                continue;
                            }
                        }
                    }
                    Err(err) => {
                        return Err(format!("tau accept failed: {err}"));
                    }
                }
            }
        } else {
            serve_stdio(&mut bridge).await
        }
    })
}

async fn serve_stdio(bridge: &mut HexCoreBridge) -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut reader = BoundedJsonlReader::new(DEFAULT_MAX_REQUEST_BYTES, false);

    for line_res in stdin.lock().lines() {
        let raw = line_res.map_err(|e| format!("stdin read error: {e}"))?;
        let mut chunk = raw.into_bytes();
        chunk.push(b'\n');
        let lines = reader.push_chunk(&chunk).map_err(|e| e.to_string())?;
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let replies = bridge.handle_tau_line(&line).await;
            for reply in replies {
                writeln!(out, "{reply}").map_err(|e| format!("stdout write error: {e}"))?;
            }
            out.flush()
                .map_err(|e| format!("stdout flush error: {e}"))?;
        }
    }
    reader.finish().map_err(|e| e.to_string())?;
    Ok(())
}
