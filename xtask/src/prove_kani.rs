//! Kani bounded model-checking stage and runner invoked by `cargo xtask prove`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::prove::{find_tool, missing_tool};
use crate::util::{CheckResult, CheckStatus};

pub(crate) const MIN_KANI_HARNESSES: usize = 12;
const DEFAULT_KANI_TOOLCHAIN: &str = "nightly-2026-08-21-x86_64-unknown-linux-gnu";

struct StageGuard(PathBuf);

impl Drop for StageGuard {
    fn drop(&mut self) {
        if self.0.exists()
            && let Err(err) = fs::remove_dir_all(&self.0)
        {
            eprintln!("xtask prove: clean {}: {err}", self.0.display());
        }
    }
}

pub(crate) fn run_kani(root: &Path, strict: bool) -> CheckResult {
    let Some(_kani_bin) = find_tool("cargo-kani", ".cargo/bin/cargo-kani") else {
        return missing_tool("prove-kani", "cargo-kani", strict);
    };
    let guard = match stage_kani_workspace(root) {
        Ok(g) => g,
        Err(e) => return CheckResult::new("prove-kani", CheckStatus::Failed, e),
    };
    let mut cmd = Command::new("cargo");
    cmd.current_dir(&guard.0)
        .args(["kani", "-p", "milieu-core"])
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("RUSTC_WRAPPER")
        .env_remove("CARGO_BUILD_RUSTC_WRAPPER")
        .env("TMPDIR", &guard.0);
    if let Some(nix_ld) = env::var_os("NIX_LD_LIBRARY_PATH") {
        let mut ld_paths = Vec::new();
        if let Some(cur_ld) = env::var_os("LD_LIBRARY_PATH") {
            ld_paths.extend(env::split_paths(&cur_ld));
        }
        ld_paths.extend(env::split_paths(&nix_ld));
        if let Ok(joined) = env::join_paths(ld_paths) {
            cmd.env("LD_LIBRARY_PATH", joined);
        }
    }
    if let Ok(home) = env::var("HOME") {
        let mut paths = vec![PathBuf::from(home).join(".cargo/bin")];
        if let Some(cur_path) = env::var_os("PATH") {
            paths.extend(env::split_paths(&cur_path));
        }
        if let Ok(joined) = env::join_paths(paths) {
            cmd.env("PATH", joined);
        }
    }
    if env::var_os("RUSTUP_TOOLCHAIN").is_none() {
        cmd.env("RUSTUP_TOOLCHAIN", DEFAULT_KANI_TOOLCHAIN);
    }
    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => {
            return CheckResult::new(
                "prove-kani",
                CheckStatus::Failed,
                format!("spawn cargo kani: {e}"),
            );
        }
    };
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() {
        return CheckResult::new(
            "prove-kani",
            CheckStatus::Failed,
            extract_kani_failure_tail(&text),
        );
    }
    match parse_kani_verified(&text) {
        Some((v, 0)) if v >= MIN_KANI_HARNESSES => CheckResult::new(
            "prove-kani",
            CheckStatus::Passed,
            format!("{v} harnesses verified, 0 failures"),
        ),
        Some((v, f)) => CheckResult::new(
            "prove-kani",
            CheckStatus::Failed,
            format!("{v} verified (min {MIN_KANI_HARNESSES}), {f} failed"),
        ),
        None => CheckResult::new(
            "prove-kani",
            CheckStatus::Failed,
            "missing Kani summary line",
        ),
    }
}

fn extract_kani_failure_tail(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let hits: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| {
            ["error", "FAILED", "VERIFICATION:-", "Unwinding"]
                .iter()
                .any(|k| l.contains(k))
        })
        .collect();
    let pool = if hits.is_empty() { &lines } else { &hits };
    let tail = &pool[pool.len().saturating_sub(4)..];
    if tail.is_empty() {
        "non-zero exit".to_string()
    } else {
        tail.join(" | ")
    }
}

fn parse_kani_verified(text: &str) -> Option<(usize, usize)> {
    let line = text.lines().find(|l| l.contains("Complete - "))?;
    let rest = line.split_once("Complete - ")?.1;
    let verified = rest
        .split_once(" successfully verified harnesses")?
        .0
        .trim()
        .parse()
        .ok()?;
    let failed = match rest
        .split_once(", ")
        .and_then(|(_, r)| r.split_once(" failed"))
    {
        Some((n, _)) => n.trim().parse::<usize>().ok()?,
        None => 0,
    };
    Some((verified, failed))
}

fn locate_hexcore_protocol_src(root: &Path) -> Result<PathBuf, String> {
    let out = Command::new("cargo")
        .current_dir(root)
        .args(["metadata", "--format-version", "1", "--locked"])
        .output()
        .map_err(|e| format!("spawn cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let json = String::from_utf8_lossy(&out.stdout);
    let pos = json
        .find("\"name\":\"hexcore-protocol\"")
        .ok_or_else(|| "hexcore-protocol missing from metadata".to_string())?;
    let window = &json[pos..];
    let mkey = "\"manifest_path\":\"";
    let start = window
        .find(mkey)
        .ok_or_else(|| "manifest_path missing".to_string())?
        + mkey.len();
    let end = window[start..]
        .find('"')
        .ok_or_else(|| "unterminated manifest_path".to_string())?;
    let manifest = PathBuf::from(&window[start..start + end]);
    Ok(manifest
        .parent()
        .ok_or_else(|| "invalid manifest_path".to_string())?
        .join("src"))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read_dir {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| format!("entry {}: {e}", src.display()))?;
        let (from, to) = (entry.path(), dst.join(entry.file_name()));
        let ft = entry
            .file_type()
            .map_err(|e| format!("file_type {}: {e}", from.display()))?;
        if ft.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if ft.is_file() {
            fs::copy(&from, &to).map_err(|e| format!("copy {}: {e}", from.display()))?;
        }
    }
    Ok(())
}

fn stage_kani_workspace(root: &Path) -> Result<StageGuard, String> {
    let base = match env::var("MILIEU_SCRATCH_DIR") {
        Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
        _ if Path::new("/data/tmp").is_dir() => PathBuf::from("/data/tmp"),
        _ => env::temp_dir(),
    };
    let stage = base.join(format!("milieu-kani-stage-{}", std::process::id()));
    if stage.exists() {
        fs::remove_dir_all(&stage).map_err(|e| format!("clean stage dir: {e}"))?;
    }
    let guard = StageGuard(stage.clone());
    copy_dir_recursive(
        &locate_hexcore_protocol_src(root)?,
        &stage.join("hexcore-protocol/src"),
    )?;
    copy_dir_recursive(
        &root.join("crates/milieu-core/src"),
        &stage.join("milieu-core/src"),
    )?;
    fs::write(
        stage.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = [\"hexcore-protocol\", \"milieu-core\"]\n",
    )
    .map_err(|e| format!("write workspace Cargo.toml: {e}"))?;
    fs::write(
        stage.join("hexcore-protocol/Cargo.toml"),
        "[package]\nname = \"hexcore-protocol\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\npath = \"src/lib.rs\"\n",
    )
    .map_err(|e| format!("write hexcore-protocol Cargo.toml: {e}"))?;
    fs::write(
        stage.join("milieu-core/Cargo.toml"),
        "[package]\nname = \"milieu-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nhexcore-protocol = { path = \"../hexcore-protocol\" }\n[lints.rust]\nunexpected_cfgs = { level = \"warn\", check-cfg = ['cfg(kani)'] }\n",
    )
    .map_err(|e| format!("write milieu-core Cargo.toml: {e}"))?;
    Ok(guard)
}
