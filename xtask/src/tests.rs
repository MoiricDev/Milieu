//! Negative-probe unit tests verifying `xtask` guardrails fire on concrete bypasses.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::checks::{Layer, classify_layer, contains_std_import};
use crate::manifest::parse_normal_deps_toml;
use crate::policy::check_repo_hygiene;
use crate::ratchet::{
    check_ratchet, contains_boundary_token, contains_drop_call_mask, mask_comments_and_cfg_test,
};
use crate::scan::{scrub_comments_and_strings, strip_cfg_test_items};
use crate::should_fail;
use crate::trust::check_trust_boundary;
use crate::util::CheckStatus;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create(prefix: &str) -> Self {
        let base = env::var_os("RUNNER_TEMP")
            .or_else(|| env::var_os("CARGO_TARGET_DIR"))
            .map(PathBuf::from)
            .unwrap_or_else(env::temp_dir);
        let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!("{prefix}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create test temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn normal_dep_parser_catches_target_tables_subtables_and_package_aliases() {
    let manifest = r#"
[package]
name = "demo-kernel"

[dependencies]
plain = "0.1"
aliased = { package = "tokio", version = "1" }
dotted.package = "reqwest"

[dependencies.sub_alias]
package = "ureq"
version = "3"

[target.'cfg(unix)'.dependencies]
nix_hidden = { package = "nix", version = "0.29" }

[target.'cfg(unix)'.dependencies.libc]
version = "0.2"

[dev-dependencies]
fake-only = { path = "../../adapters/fake" }
"#;
    let deps = parse_normal_deps_toml(manifest);
    for expected in ["plain", "tokio", "reqwest", "ureq", "nix", "libc"] {
        assert!(
            deps.iter().any(|d| d == expected),
            "expected `{expected}` in {deps:?}"
        );
    }
    assert!(
        !deps.iter().any(|d| d == "fake-only"),
        "dev-dependencies must stay excluded: {deps:?}"
    );
}

#[test]
fn cfg_test_stripper_retains_cfg_any_production_code_and_trailing_items() {
    let src = r#"
// std::fs and let _ = in comments must be ignored
pub const NOTE: &str = "std::fs and .ok(); in strings must be ignored";

#[cfg(test)]
mod unit_tests {
    pub fn ok_in_test() {
        let _ = std::fs::read("x");
    }
}

#[cfg(all(target_os = "linux", test))]
mod linux_tests {
    pub fn ignored() { let _ = 1; }
}

#[cfg(any(kani, test))]
fn verification_only() {
    let _ = 2;
}

#[cfg(any(unix, test))]
pub fn smuggled_prod() {
    let _ = std::fs::read("secret");
}

pub fn trailing_prod_after_tests() {
    let _ = 42;
}
"#;
    let scrubbed = scrub_comments_and_strings(src);
    let non_test = strip_cfg_test_items(&scrubbed);

    assert!(non_test.contains("smuggled_prod"));
    assert!(non_test.contains("trailing_prod_after_tests"));
    assert!(contains_std_import(&non_test));
    assert!(!non_test.contains("ok_in_test"));
    assert!(!non_test.contains("linux_tests"));
    assert!(!non_test.contains("verification_only"));
}

#[test]
fn drop_call_mask_rejects_fallible_calls_but_allows_raii_guard_drop() {
    let allowed = scrub_comments_and_strings(
        r#"
pub fn release_lock(guard: Guard) {
    // drop(foo()) in a comment does not count
    drop(guard);
}
"#,
    );
    assert!(!contains_drop_call_mask(&allowed));

    let masked = scrub_comments_and_strings("pub fn hide() { drop(send_frame()); }\n");
    assert!(contains_drop_call_mask(&masked));

    let qualified = scrub_comments_and_strings("pub fn hide2() { core::mem::drop(tx.send(1)); }\n");
    assert!(contains_drop_call_mask(&qualified));
}

#[test]
fn std_import_scanner_catches_extern_crate_and_use_std_only_outside_strings() {
    let clean = scrub_comments_and_strings(
        "pub fn ok<'a>(s: &'a str) -> &'a str { let _c = 'x'; \"extern crate std;\" }\n",
    );
    assert!(!contains_std_import(&clean));

    assert!(contains_std_import(&scrub_comments_and_strings(
        "extern crate std;\n"
    )));
    assert!(contains_std_import(&scrub_comments_and_strings(
        "use std;\n"
    )));
    assert!(contains_std_import(&scrub_comments_and_strings(
        "fn f() { let _ = std::env::args(); }\n"
    )));
}

#[test]
fn repo_hygiene_rejects_missing_overflow_checks_and_scripts() {
    let tmp = TempDirGuard::create("moiric-hygiene");
    fs::write(tmp.path().join("AGENTS.md"), "# Agents\n").unwrap();
    fs::write(tmp.path().join("CLAUDE.md"), "@AGENTS.md\n").unwrap();
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[profile.release]\noverflow-checks = true\n",
    )
    .unwrap();
    assert_eq!(check_repo_hygiene(tmp.path()).status, CheckStatus::Passed);

    fs::write(tmp.path().join("Cargo.toml"), "[profile.release]\n").unwrap();
    assert_eq!(check_repo_hygiene(tmp.path()).status, CheckStatus::Failed);

    fs::write(
        tmp.path().join("Cargo.toml"),
        "[profile.release]\noverflow-checks = true\n",
    )
    .unwrap();
    fs::write(tmp.path().join("helper.sh"), "#!/bin/sh\n").unwrap();
    assert_eq!(check_repo_hygiene(tmp.path()).status, CheckStatus::Failed);
}

#[test]
fn unresolved_base_ref_fails_closed() {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let root = manifest.parent().expect("workspace root").to_path_buf();
    let res = check_trust_boundary(&root, "refs/heads/definitely-nonexistent-base-ref");
    assert_eq!(res.status, CheckStatus::Failed);
    assert!(res.detail.contains("does not resolve"), "{}", res.detail);
}

#[test]
fn five_state_exit_semantics_fail_closed_in_ci() {
    assert!(!should_fail(CheckStatus::Passed, false));
    assert!(!should_fail(CheckStatus::Passed, true));
    assert!(!should_fail(CheckStatus::Skipped, true));
    assert!(!should_fail(CheckStatus::NotRun, false));
    assert!(should_fail(CheckStatus::NotRun, true));
    assert!(should_fail(CheckStatus::Inconclusive, false));
    assert!(should_fail(CheckStatus::Inconclusive, true));
    assert!(should_fail(CheckStatus::Failed, false));
    assert!(should_fail(CheckStatus::Failed, true));
}

#[test]
fn milieu_layer_and_ratchet_enforce_crate_cap_and_forbidden_tokens() {
    let tmp = TempDirGuard::create("milieu-ratchet-probe");
    assert_eq!(
        classify_layer(
            tmp.path(),
            "milieu-core",
            &tmp.path().join("crates/milieu-core")
        )
        .unwrap(),
        Layer::Kernel
    );
    assert_eq!(
        classify_layer(
            tmp.path(),
            "milieu-bridge",
            &tmp.path().join("crates/milieu-bridge")
        )
        .unwrap(),
        Layer::Adapter
    );
    assert_eq!(
        classify_layer(
            tmp.path(),
            "milieu-tui",
            &tmp.path().join("crates/milieu-tui")
        )
        .unwrap(),
        Layer::Cli
    );

    let src = r#"
// deepseek in comment is ignored
pub const BIND: &str = "0.0.0.0:7420";
pub const MODEL: &str = "accounts/fireworks/models/deepseek";
pub fn run() { let _c = std::process::Command::new("ls"); }
#[cfg(test)]
mod tests {
    pub fn ok() { let _c = std::process::Command::new("echo"); let _m = "qwen"; }
}
"#;
    let scrubbed = scrub_comments_and_strings(src);
    let kept = mask_comments_and_cfg_test(src, &scrubbed);
    assert!(kept.contains("0.0.0.0"));
    assert!(kept.contains("accounts/fireworks"));
    assert!(kept.contains("std::process::Command"));
    assert!(!kept.contains("qwen"));
    assert!(!kept.contains("echo"));

    assert!(!contains_boundary_token("translatedtaurequest", "ureq"));
    assert!(contains_boundary_token("use ureq::get;", "ureq"));
    assert!(contains_boundary_token("let c = \"ureq\";", "ureq"));
    assert!(contains_boundary_token("let ureq_agent = 1;", "ureq"));

    fs::create_dir_all(tmp.path().join("xtask")).unwrap();
    fs::write(
        tmp.path().join("xtask/RATCHET.toml"),
        "[global]\nnew_file_max_lines = 350\nports_file_max_lines = 200\n",
    )
    .unwrap();
    let mut members = String::new();
    for idx in 0..6 {
        let dir = tmp.path().join(format!("crates/c{idx}/src"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            tmp.path().join(format!("crates/c{idx}/Cargo.toml")),
            format!("[package]\nname = \"c{idx}-cli\"\nversion = \"0.1.0\"\n"),
        )
        .unwrap();
        fs::write(dir.join("lib.rs"), "pub fn ok() {}\n").unwrap();
        members.push_str(&format!("\"crates/c{idx}\", "));
    }
    fs::write(
        tmp.path().join("Cargo.toml"),
        format!("[workspace]\nmembers = [{members}]\n"),
    )
    .unwrap();
    let res = check_ratchet(tmp.path());
    assert_eq!(res.status, CheckStatus::Failed);
    assert!(res.detail.contains("max 5"), "{}", res.detail);
}

#[test]
fn milieu_tui_upstream_exemption_and_fork_drift_ratchet() {
    let tmp = TempDirGuard::create("milieu-tui-ratchet");
    let root = tmp.path();
    fs::create_dir_all(root.join("xtask")).unwrap();
    fs::create_dir_all(root.join("crates/milieu-tui/src/upstream")).unwrap();
    let app_ok = "let _ = Some(1).unwrap_or_default();\n".repeat(400);
    let ui_ok = "pub fn ui() {}\n".repeat(100);
    for (rel, body) in [
        (
            "xtask/RATCHET.toml",
            "[global]\nnew_file_max_lines = 350\nports_file_max_lines = 200\nforbidden_inner_masks = [\"unwrap_or_default\"]\n",
        ),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/milieu-tui\"]\n",
        ),
        ("THIRD_PARTY.md", "tau-agent\n"),
        (
            "crates/milieu-tui/Cargo.toml",
            "[package]\nname = \"milieu-tui\"\n",
        ),
        ("crates/milieu-tui/LICENSE-MIT", "MIT\n"),
        (
            "crates/milieu-tui/UPSTREAM.toml",
            "[baseline.line_counts]\n\"app.rs\" = 400\n\"ui.rs\" = 100\n",
        ),
        ("crates/milieu-tui/src/lib.rs", "pub mod upstream;\n"),
        ("crates/milieu-tui/src/upstream/app.rs", &app_ok),
        ("crates/milieu-tui/src/upstream/ui.rs", &ui_ok),
    ] {
        fs::write(root.join(rel), body).unwrap();
    }
    assert_eq!(check_ratchet(root).status, CheckStatus::Passed);

    let compat = root.join("crates/milieu-tui/src/compat.rs");
    fs::write(&compat, "pub fn x() -> u8 { None.unwrap_or_default() }\n").unwrap();
    let res = check_ratchet(root);
    assert!(res.status == CheckStatus::Failed && res.detail.contains("silent error mask"));
    fs::remove_file(compat).unwrap();

    let app_path = root.join("crates/milieu-tui/src/upstream/app.rs");
    let ui_path = root.join("crates/milieu-tui/src/upstream/ui.rs");
    fs::write(&app_path, "pub fn a() {}\n".repeat(1800)).unwrap();
    fs::write(&ui_path, "pub fn u() {}\n".repeat(900)).unwrap();
    assert!(check_ratchet(root).detail.contains("total upstream"));
    fs::write(&app_path, "pub fn a() {}\n".repeat(2000)).unwrap();
    assert!(check_ratchet(root).detail.contains("app.rs drift"));
}
