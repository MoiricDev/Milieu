# Agent-Agnostic Workspace Skills (`.agents/`)

Always-on context in [../AGENTS.md](../AGENTS.md) stays compact (`<= 150` lines) to preserve prompt-prefix budgets. Specialized procedures live here and load on demand.

Every file under `.agents/` uses plain Markdown with `name` and `description` YAML frontmatter so any coding agent can read it without proprietary plugins or wrapper scripts.

## Available Skills

- **[boundary-review](skills/boundary-review/SKILL.md).** Audit pull requests and commit stacks for inward-only edges, `#![no_std]` effect closure, Two-Room trailer separation, and prose quality.
- **[fakes-and-verification](skills/fakes-and-verification/SKILL.md).** Run offline checks against VCR cassettes and mock UDS fixtures, probe negative invariants, avoid contract gaming, and mutation-test evaluators.
- **[jj-stack-and-pr](skills/jj-stack-and-pr/SKILL.md).** Manage colocated `jj --no-pager` commits, isolated workspaces, and rebase-only pull requests into `develop` and `main`.
