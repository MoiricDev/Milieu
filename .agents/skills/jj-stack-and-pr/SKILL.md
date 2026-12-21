---
name: jj-stack-and-pr
description: Manage colocated Jujutsu (jj) commits, isolated parallel workspaces, Two-Room commit ordering, and rebase-only pull requests into develop and main.
---

# Jujutsu Stack and Rebase-Only PR Workflow

## 1. Non-Interactive `jj` Discipline

- Always pass `--no-pager` to every `jj` command (`jj --no-pager status`, `jj --no-pager log -r 'all()' --limit 10`).
- Use SSH remotes (`git@github.com:<owner>/<repo>.git`) when pushing `.github/workflows/*.yml`.
- Keep `Cargo.lock` unchanged unless a dependency change is approved (`--locked` runs in CI); after `cargo xtask rename`, verify `Cargo.lock` was refreshed offline (`cargo update --workspace --offline`) and `enforced_since` points at the new repository root.
- When a CI gate checks PR labels or description metadata, declare `pull_request.types: [opened, edited, synchronize, reopened, labeled, unlabeled]` so label/body updates re-trigger CI.
- Never pass `--allow-new` to `jj git push --bookmark <name>`.

## 2. Two-Room Commit Separation

Order each change as separate commits:

1. `Trust-Boundary: specification` (docs/architecture, `capabilities.toml`, `docs/philosophy.md`).
2. `Trust-Boundary: verifier` (`xtask/`, `verification/`, `PURITY.toml`, `RATCHET.toml`, manifests, `.github/workflows/`, `.agents/`).
3. Implementation (no `Trust-Boundary:` trailer; `crates/*/src/`, `adapters/`).

## 3. Isolated Workspaces for Parallel Work

- Never pass `workspace:"share"` or combine `--ignore-working-copy` with `jj workspace add` on colocated `jj` checkouts.
- Pre-create one dedicated workspace per writer from a clean parent:

  ```sh
  jj --no-pager workspace add <scratch-dir>/ws-<slice> -r develop
  ```

- Assign disjoint file sets, verify before rebasing, then run `jj --no-pager workspace forget ws-<slice>`.

## 4. Rebase-Only Pull Requests

- Merge `feature/*` and `fix/*` into `develop` with **rebase-only** (`gh pr merge --auto --rebase --delete-branch`). Never squash-merge into `develop`: squashing destroys per-commit `Trust-Boundary:` trailers.
- Promote stabilized `release/vX.Y-rc.N` branches into `main` via rebase-merge after passing CI and `@kmosoti` code-owner approval.
- Never force-push `main`, `develop`, or `release/*`, and never cut per-PR version tags.
