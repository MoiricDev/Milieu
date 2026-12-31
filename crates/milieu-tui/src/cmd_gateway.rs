//! `milieu {gateway, pair, devices}` CLI subcommands.

use std::path::PathBuf;
use std::time::Duration;

use milieu_gateway::{
    GatewayConfig, default_daemon_socket_path, default_gateway_control_socket_path,
    list_devices_via_control, mint_pair_via_control, render_terminal_qr, resolve_gateway_state_dir,
    resolve_spindle_socket, revoke_device_via_control, spawn_gateway,
};

pub(crate) fn run_gateway(args: &[String]) -> Result<(), String> {
    let mut bind_addr = String::from("127.0.0.1:7420");
    let mut socket_path: Option<PathBuf> = None;
    let mut control_socket: Option<PathBuf> = None;
    let mut spindle_socket: Option<PathBuf> = None;
    let mut allow_hosts = env_hosts("MILIEU_GATEWAY_HOSTS");
    let mut public_origin = non_empty_env("MILIEU_GATEWAY_PUBLIC_ORIGIN");

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--bind" => {
                i += 1;
                bind_addr = args
                    .get(i)
                    .ok_or("--bind requires an <ip:port> argument")?
                    .clone();
            }
            "--socket" => {
                i += 1;
                let val = args.get(i).ok_or("--socket requires a path argument")?;
                socket_path = Some(PathBuf::from(val));
            }
            "--control-socket" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("--control-socket requires a path argument")?;
                control_socket = Some(PathBuf::from(val));
            }
            "--allow-host" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("--allow-host requires a host[:port] argument")?;
                for part in val.split(',') {
                    let trimmed = part.trim();
                    if !trimmed.is_empty() {
                        allow_hosts.push(trimmed.to_owned());
                    }
                }
            }
            "--public-origin" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("--public-origin requires an origin URL argument")?;
                public_origin = Some(val.clone());
            }
            "--spindle-socket" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("--spindle-socket requires a path argument")?;
                spindle_socket = Some(PathBuf::from(val));
            }
            "--help" | "-h" => {
                println!(
                    "Usage: milieu gateway [--bind 127.0.0.1:7420] [--socket <daemon.sock>] [--control-socket <gateway.sock>] [--spindle-socket <spindle.sock>] [--allow-host <host[:port]>]... [--public-origin <https://...>]"
                );
                return Ok(());
            }
            other => return Err(format!("unknown flag for `gateway`: {other}")),
        }
        i += 1;
    }

    let xdg_runtime = env_path("XDG_RUNTIME_DIR");
    let daemon_sock = match socket_path {
        Some(p) => p,
        None => default_daemon_socket_path(xdg_runtime.as_deref()).map_err(|e| e.to_string())?,
    };
    let ctrl_sock = match control_socket {
        Some(p) => p,
        None => default_gateway_control_socket_path(xdg_runtime.as_deref())
            .map_err(|e| e.to_string())?,
    };
    let state_dir = resolve_gateway_state_dir(
        env_path("MILIEU_STATE_DIR").as_deref(),
        env_path("XDG_STATE_HOME").as_deref(),
        env_path("HOME").as_deref(),
    )
    .map_err(|e| e.to_string())?;

    let mut cfg = GatewayConfig::new(daemon_sock, ctrl_sock, state_dir);
    cfg.bind_addr = bind_addr;
    cfg.allow_hosts = allow_hosts;
    cfg.public_origin = public_origin;
    cfg.spindle_socket_path = resolve_spindle_socket(spindle_socket.as_deref());

    let handle = spawn_gateway(cfg).map_err(|e| e.to_string())?;
    println!(
        "milieu gateway listening on http://{} (control={}, client_id={})",
        handle.bound_addr(),
        handle.control_socket_path().display(),
        handle.daemon_client_id()
    );
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

pub(crate) fn run_pair(args: &[String]) -> Result<(), String> {
    let mut control_socket: Option<PathBuf> = None;
    let mut public_origin = non_empty_env("MILIEU_GATEWAY_PUBLIC_ORIGIN");

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--control-socket" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("--control-socket requires a path argument")?;
                control_socket = Some(PathBuf::from(val));
            }
            "--public-origin" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("--public-origin requires an origin URL argument")?;
                public_origin = Some(val.clone());
            }
            "--help" | "-h" => {
                println!(
                    "Usage: milieu pair [--public-origin <https://...>] [--control-socket <gateway.sock>]"
                );
                return Ok(());
            }
            other => return Err(format!("unknown flag for `pair`: {other}")),
        }
        i += 1;
    }

    let ctrl_sock = resolve_control_socket(control_socket)?;
    let info =
        mint_pair_via_control(&ctrl_sock, public_origin.as_deref()).map_err(|e| e.to_string())?;
    println!(
        "Pair code (single-use, expires in {}s): {}",
        info.expires_in_secs, info.pair_code
    );
    println!("Pair URL: {}", info.pair_url);
    if let Some(qr) = render_terminal_qr(&info.pair_url) {
        println!("\n{qr}");
    }
    Ok(())
}

pub(crate) fn run_devices(args: &[String]) -> Result<(), String> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err(String::from(
            "Usage: milieu devices {list|revoke <subject>} [--control-socket <gateway.sock>]",
        ));
    };
    if matches!(action, "--help" | "-h") {
        println!(
            "Usage: milieu devices {{list|revoke <subject>}} [--control-socket <gateway.sock>]"
        );
        return Ok(());
    }

    let mut control_socket: Option<PathBuf> = None;
    let mut subject: Option<String> = None;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--control-socket" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("--control-socket requires a path argument")?;
                control_socket = Some(PathBuf::from(val));
            }
            "--help" | "-h" => {
                println!(
                    "Usage: milieu devices {{list|revoke <subject>}} [--control-socket <gateway.sock>]"
                );
                return Ok(());
            }
            other if !other.starts_with('-') && action == "revoke" && subject.is_none() => {
                subject = Some(other.to_owned());
            }
            other => return Err(format!("unknown argument for `devices {action}`: {other}")),
        }
        i += 1;
    }

    match action {
        "list" => {
            let ctrl_sock = resolve_control_socket(control_socket)?;
            let devices = list_devices_via_control(&ctrl_sock).map_err(|e| e.to_string())?;
            if devices.is_empty() {
                println!("No paired devices.");
            } else {
                for d in devices {
                    println!(
                        "{}\t{}\texpires_epoch_s={}",
                        d.subject, d.label, d.expires_epoch_s
                    );
                }
            }
            Ok(())
        }
        "revoke" => {
            let subj = subject.ok_or("`milieu devices revoke <subject>` requires <subject>")?;
            let ctrl_sock = resolve_control_socket(control_socket)?;
            let revoked =
                revoke_device_via_control(&ctrl_sock, &subj).map_err(|e| e.to_string())?;
            if revoked {
                println!("revoked device `{subj}`");
            } else {
                println!("device `{subj}` not found");
            }
            Ok(())
        }
        other => Err(format!(
            "unknown `devices` subcommand `{other}` (expected `list` or `revoke`)"
        )),
    }
}

fn resolve_control_socket(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    match explicit {
        Some(p) => Ok(p),
        None => default_gateway_control_socket_path(env_path("XDG_RUNTIME_DIR").as_deref())
            .map_err(|e| e.to_string()),
    }
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn non_empty_env(key: &str) -> Option<String> {
    match std::env::var(key) {
        Ok(v) if !v.trim().is_empty() => Some(v.trim().to_owned()),
        _ => None,
    }
}

fn env_hosts(key: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    if let Ok(raw) = std::env::var(key) {
        for part in raw.split(',') {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                hosts.push(trimmed.to_owned());
            }
        }
    }
    hosts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_gateway_pair_and_devices_validate_flags() {
        assert!(run_gateway(&[String::from("--help")]).is_ok());
        assert!(run_pair(&[String::from("--help")]).is_ok());
        assert!(run_devices(&[String::from("--help")]).is_ok());
        let err = run_devices(&[String::from("revoke")]).expect_err("missing subject");
        assert!(err.contains("requires <subject>"));
        let err_unknown = run_gateway(&[String::from("--bogus")]).expect_err("unknown flag");
        assert!(err_unknown.contains("unknown flag"));
    }
}
