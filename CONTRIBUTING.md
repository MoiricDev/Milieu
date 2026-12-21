# Contributing

This repository uses colocated Jujutsu (`jj`) over Git, targets Rust `1.100.1` (`rust-toolchain.toml`), and licenses contributions under the [Apache License, Version 2.0](LICENSE).

## Two-Room Frozen-Proof Commit Order

Every feature or fix follows three separate commits in strict order:

1. **Specification (`Trust-Boundary: specification`).** Update architecture docs, `docs/architecture/capabilities.toml`, or `docs/philosophy.md`. Do not touch implementation files in the same commit.
2. **Verifier (`Trust-Boundary: verifier`).** Add or tighten `xtask` checks, `verification/trust-boundary.toml`, `PURITY.toml`, `RATCHET.toml`, CI workflows, manifests, or `.agents/` skills. Do not touch implementation files in the same commit.
3. **Implementation (no `Trust-Boundary:` trailer).** Modify only files under `[implementation]` paths until every verifier gate passes.

`cargo xtask check-trust-boundary --base develop` rejects commits that mix protected and implementation paths or omit the required trailer.

## Branching and Rebase-Only Merges

1. **Feature work (`feature/*` or `fix/*` -> `develop`).** Keep development untagged on `develop`, identified by commit SHA. Open pull requests against `develop` and merge with **rebase-only** (never squash-merge, which destroys per-commit `Trust-Boundary:` trailers).
2. **Time-based Alpha tags (`vX.Y.Z-alpha.N`).** Cut tags at most weekly or biweekly only when an attested snapshot is needed. Never bump tags per PR or hardcode version strings in code or CLI flags.
3. **Release candidates (`develop` -> `release/vX.Y-rc.N` -> `main`).** Promote stabilized branches into `main` via rebase-merge after passing CI and `@kmosoti` code-owner approval.

Use `jj --no-pager` for non-interactive commands:

```sh
jj --no-pager status
jj --no-pager new develop -m "scope: concise change description"
jj --no-pager git push --bookmark <feature-bookmark>
```

## Verification Before Opening a PR

Run the full offline verification suite and paste its five-state summary table into the PR body:

```sh
cargo xtask verify --base develop
```

## Licensing

By submitting a contribution, you agree that it is licensed under the [Apache License, Version 2.0](LICENSE).
