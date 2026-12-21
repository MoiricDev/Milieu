#![forbid(unsafe_code)]

//! Temporary M2 CLI composition root (`bridge`, `tail`, `approve`).

mod cmd_approve;
mod cmd_bridge;
mod cmd_tail;

#[cfg(test)]
mod tests;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("bridge") => cmd_bridge::run_bridge(&args[2..]),
        Some("tail") => cmd_tail::run_tail(&args[2..]),
        Some("approve") => cmd_approve::run_approve(&args[2..]),
        Some("--help" | "-h") | None => {
            print_usage();
            Ok(())
        }
        Some(other) => Err(format!("unknown subcommand `{other}`")),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    println!("Usage: milieu <bridge|tail|approve> [options]");
    println!("  bridge   Serve Tau JSON-lines over UDS (--tau-socket) or stdio");
    println!("  tail     Stream HexCore events or inspect --from-file <events.jsonl>");
    println!("  approve  Verify confirm digest & scope and submit resolve_park");
}
