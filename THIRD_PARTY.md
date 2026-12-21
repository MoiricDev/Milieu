# Third-Party Notices and Provenance (`Milieu`)

Workspace source authored by `Milieu` is licensed under **Apache-2.0**. Third-party forks and clean-room architectural references are tracked below from `crates/milieu-tui/UPSTREAM.toml` and `donors/*/donor.jsonld`.

## 1. Direct Forked Source (`MIT`)

| Component | Target Path | Upstream Repository | Pinned Commit / Tag | License | Notice File |
|---|---|---|---|---|---|
| `tau-agent-tui` | `crates/milieu-tui/src/upstream/` & `crates/milieu-tui/themes/` | `https://github.com/tau-agent/tau.git` | `20aed338ea6ce4c152e292c8fd811ab0b84827ed` (`tau-agent-tui-v0.1.1`) | `MIT` | `crates/milieu-tui/LICENSE-MIT` |

Note: `myelin`, `tau-agent-base`, and `tau-agent-client` are **excluded** from `Milieu` (`crates/milieu-tui/src/compat/` implements the non-plugin wire compatibility types over `milieu-core` and `milieu-bridge`).

## 2. Clean-Room Design Patterns (Zero Copied Code)

### 2.1 Copyleft & Weak-Copyleft Exclusions (Architecture Study Only)

The following repositories were consulted **strictly for clean-room design patterns**; **zero source code, files, or verbatim snippets were copied** into `Milieu`:

| Donor | Repository | Commit SHA | SPDX License | Policy |
|---|---|---|---|---|
| `dirge` | `https://github.com/dirge-code/dirge.git` | `969ab37398a613ea44dc350786f7befc497466f2` | `GPL-3.0-only` | Clean-room design patterns only — zero code copied |
| `dpc-tau` | `https://github.com/dpc/tau.git` | `bba20b3ee28e3b129fcacdd6655dc5b437bb9e85` | `MPL-2.0` | Clean-room design patterns only — zero code copied |

### 2.2 Permissive Clean-Room Reference Donors

| Donor | Repository | Commit SHA | SPDX License | Disposition |
|---|---|---|---|---|
| `codex` | `https://github.com/openai/codex.git` | `ad29dc197acc3e38c27f01969b6826214825e188` | `Apache-2.0` | Clean-room reference (`Apache-2.0-CleanRoomHarvestable`) |
| `egm` | `https://github.com/google/elephant-goldfish-model.git` | `3eeb6e990fce6b160e68811fb7534247c6a26a80` | `Apache-2.0` | Clean-room reference (`Apache-2.0-CleanRoomHarvestable`) |
| `freehand` | `https://github.com/microsoft/FreeHand.git` | `7baf3e57a9dc2f4f273c510cfc81ab62669d62d5` | `MIT` | Clean-room reference (`MIT-CleanRoomHarvestable`) |
| `goose` | `https://github.com/aaif-goose/goose.git` | `d7dcf763dfddd8e2fe123320fcee593c555406e6` | `Apache-2.0` | Clean-room reference (`Apache-2.0-CleanRoomHarvestable`) |
| `jcode` | `https://github.com/1jehuang/jcode.git` | `aff875ade4624fc99a01f20c5139ca75efe5e761` | `MIT` | Clean-room reference (`MIT-CleanRoomHarvestable`) |
| `polaris` | `https://github.com/RadiantAILabs/polaris.git` | `de6976e8d9b179e8895198b23a661f742317c948` | `Apache-2.0` | Clean-room reference (`Apache-2.0-CleanRoomHarvestable`) |
| `rattle` | `https://github.com/anthropics/rattle.git` | `3237c1496bb7566637d2bacf51c67d8c984d4e56` | `Apache-2.0` | Clean-room reference (`Apache-2.0-CleanRoomHarvestable`) |
| `rho` | `https://github.com/matthewyjiang/rho.git` | `e8dbb2f40baa317e0e29141a96a4f9a94e81cff5` | `MIT AND Apache-2.0` | Clean-room reference (`MixedPermissive-MIT-And-Apache2-CleanRoomHarvestable`) |
| `rig` | `https://github.com/0xPlaygrounds/rig.git` | `ae83275ae17b7d268bf98d1afce4f212d2af6497` | `MIT` | Clean-room reference (`MIT-PermissiveCleanRoomHarvestable`) |
| `sqlite` | `https://github.com/sqlite/sqlite.git` | `31a283aec8db373b3b653a8f96a39940bf1e3ff5` | `blessing` | Clean-room reference (`PublicDomain-CleanRoomHarvestable`) |
| `turso` | `https://github.com/tursodatabase/turso.git` | `1fcf62e9e63c3440ed7b9df47a11957b0a6f083b` | `MIT` | Clean-room reference (`MIT-CleanRoomHarvestable`) |
