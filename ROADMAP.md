# Roadmap

Repo Observatory is tracked against the code that exists, not a date-bound promise. This release-facing document summarizes current capability, known limits, and real follow-ups. The technical contract and threat model are in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Principles

- **Native first.** macOS Tauri v2 app. No local HTTP server, no port, no network exposure, no telemetry.
- **Read-only by default.** No Git write operation. Any future write would require an explicit scope and a separate security review.
- **Honest observation.** Missing, stale, or unobserved data stays explicitly unknown. Activity describes an observed Git state change, never an author, commit, or completed work; the local mtime estimate remains separate.
- **Clear boundary.** Rust owns Git, FSEvents, activity, settings, and macOS lifecycle; React owns screen state, filters, and rendering. The IPC contract is explicit and camelCase.

## Current capability

### Desktop and discovery

- Tauri v2 app `Repo Observatory`, identifier `dev.durlecode.repo-observatory`, custom macOS window, minimum 680 × 460, `minimumSystemVersion` 13.3.
- Bounded discovery: depth 12, 100 repositories, 800 visited directories, 500 entries per directory, concurrency 6, symlinks not followed, dependency and artifact folders ignored.
- Persisted optional root, with a first-run default of `$HOME/Projects` when it exists. Clearing the root does not touch files.
- Repository summaries with branch or detached label, upstream, ahead/behind, index/worktree/untracked/conflict counters, last fetch, hygiene, warnings, `agent/*` detection, linked worktrees, and pins.
- Bounded FSEvents watcher with artifact filtering, `.git/objects/pack` burst suppression, ~350 ms debounce, targeted reinspection, and rediscovery on `.git` add/remove.

### Radar and inspector

- Stable four-track radar grid at 680 and 980 px: state dot, name/micro-badges, branch, non-zero counters and deltas, compact tabular date with exact tooltip, pins, and overlay actions.
- Six filters with counts: All / Active / Modified / Agents / Align / Conflicts. Align covers legacy `master`, behind upstream, and detached HEAD; fast-forward is a hint, not an align signal.
- Compact inspector with observed activity, local estimate, hygiene (`master`, detached, behind, fast-forward, `AGENTS.md`/`CLAUDE.md`), worktree details, and Finder/Terminal shortcuts confined to the root.
- Keyboard navigation, radar search over name/branch/path/upstream/worktree branches, and an exact 1h / 24h / 7d activity threshold.
- Settings for theme, activity threshold, optional menu bar, root, excluded folders, and up to 100 pins. Failed exclusion drafts are preserved; accepted settings trigger an authoritative rescan; frontend writes are serialized.
- `⌘K` command palette (Playbooks → Actions → Repositories on open) for omp playbooks, escaped Markdown context, pins, Finder/Terminal, and repositories; Tern and omp are optional external tools.

### Diffs, activity, and persistence

- Unstaged (including conflicts), staged, untracked, and `ref...HEAD` compare modes; unified and side-by-side views with Git line numbers; explicit "working copy vs. ours (`--ours`)" conflict label; binary and truncation reporting.
- Observed activity fields `firstObservedAt`, `lastObservedAt`, and `lastChangedAt`, with strict revision and fingerprint semantics. No retroactive attribution.
- Local mtime estimate from currently diffed paths, capped at 1000 examined entries, marked partial for exclusions or ignored future dates, and never persisted as activity.
- Atomic, bounded persistence in `~/Library/Application Support/dev.durlecode.repo-observatory/`: 500 repositories / 512 KiB for activity; `0600` settings and history.
- Light/dark/system theme, optional menu-bar icon, window-close hides, Dock reopen, and clean `Cmd+Q` lifecycle.

### Read-only security

- No `fetch`, `pull`, `checkout`, `commit`, `push`, index mutation, merge, or worktree creation.
- Fixed Git argv without a shell, neutralized global/system config, inherited `GIT_*` removal, `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `GIT_PAGER=cat`, `LC_ALL=C`, literal pathspecs, disabled fsmonitor and hooks, explicit work tree and ceiling directories, a 5 s timeout (8 s for diffs), and an output cap.
- Path/reference validation against traversal, root escapes, and symlinks; `.git` markers must resolve inside the root; repository includes and `diff.orderFile` neutralized; shared-index layouts rejected.
- No network call, no HTTP port, no GitLab tokens, and no `.env`-driven runtime.

### Headless CLI and MCP

- `repo-observatory-cli` with `overview`, `report`, `repo`, `diff`, `agents`, and `mcp`; strict per-subcommand options, exit `2` for usage and `1` for runtime errors, human or JSON output.
- Wrapper resolution through an executable `REPO_OBSERVATORY_CLI_BIN` (a value without a slash is a file relative to the current directory, not a `PATH` lookup), then the repository release binary, with an English stderr message if neither exists.
- MCP stdio server: JSON-RPC 2.0, one response per line, protocol versions `2025-03-26`/`2025-06-18`/`2025-11-25`, batches, notification handling, 1 MiB line bound, and standard error codes.
- Five read-only tools with strict schemas, property descriptions, and annotations; fresh snapshots; no data-file access for `initialize`, `ping`, or `tools/list`; no writes to settings or activity.

## Planned for v0.2

v0.2 focuses on universal multi-agent ergonomics and daily radar comfort while preserving every read-only, offline, and layout invariant (including the 680 px minimum width). Work is scoped into three independent PRs:

### 1. Daily ergonomics (radar & inspector)
- **Radar sorting** — compact sort selector (`Priority` / `Recent` / `Name`) alongside the activity threshold without shifting the 680 px filter rail.
- **Read-only commit preview (`↑` / `↓`)** — bounded `git log` tab in the inspector (last 15 commits plus ahead/behind commits relative to upstream, under the same `process.rs` hardening and output cap) so ahead/behind counts are immediately understandable without opening a terminal.
- **Open in Editor** — read-only detection of installed editors in `/Applications` (Antigravity, Cursor, Zed, VS Code) with a preference in Settings (`Auto` or explicit choice) and the same root confinement check as Finder/Terminal.
- **Recent roots (`recentRoots`, capped at 5)** — quick switcher in the title-bar root pill to jump between workspaces (for example `~/Projects`, work folders, or demo workspaces).

### 2. Multi-agent detection & unversioned folder visibility
- **Generic read-only agent detection (no Tern required)** — detect live local coding agent processes (`claude`, `codex`, `opencode`, `aider`, `omp`) via their macOS `cwd` (`libproc`/`proc_pidinfo`, no shell and zero transcript reading). Tern keeps priority for rich `omp` states (`working`/`idle` + focus); other detected agents light up their badge, feed the **Agents** filter, and surface in `observatory_active_agents`.
- **Non-Git top-level folder signals & one-click exclusion** — optionally surface top-level folders under the workspace root that have no `.git` directory:
  - highlight if a live agent is running inside an unversioned folder (preventing unnoticed non-Git agent work);
  - allow one-click addition of non-Git noise folders directly to `excludedFolders` from Settings instead of typing names manually.
- **Configurable `⌘K` playbook target** — choose in Settings between `Tern / omp`, `Copy prompt` (universal clipboard brief + repository context for any agent), or `Terminal`.

### 3. Global hygiene playbooks & v0.2.0 release
- **Global workspace playbooks in `⌘K`** (delegated to the configured target, zero Git writes in Rust):
  - *Align workspace* (injects the current `AlignmentReport` summary);
  - *Create isolated `agent/<slug>` worktree* (`../<repo>-wt-<slug>`);
  - *Initialize standardized repository* (`main`, `.gitignore`, `AGENTS.md`).
- **Release `v0.2.0`** — update documentation and version metadata (`0.2.0`), verify green macOS CI, and publish the `v0.2.0` GitHub Release.

### Deferred beyond v0.2
- Linux build support for the headless CLI and stdio MCP server (`repo-observatory-cli`).
- Homebrew Cask / Tap distribution.

## Open follow-ups

- [ ] Exercise the native desktop UI at 980 × 680 and 680 × 460 from the demo workspace, and verify layout, dialogs, animations, focus, and reduced motion.
- [ ] Validate WKWebView behavior on the declared macOS 13.3 target: rendering, theme following, dialogs, animation, and real FSEvents event ordering.
- [ ] Build and exercise the full macOS app bundle, then decide on Developer ID signing and Apple notarization. Current builds are not notarized.
- [ ] Polish the optional menu bar: compact summary, active-repository ordering, and visual feedback.
- [x] Add reproducible demo screenshots and hero assets after running `scripts/create-demo-workspace.sh`, without personal paths.
- [ ] Expand manual coverage of FSEvents race ordering and multi-repository burst behavior beyond the deterministic Rust tests.
- [ ] Revisit cross-instance data locking only if multiple app instances per data directory become a supported scenario.

## Current limits

- **Activity is not retroactive and not attributed.** Changes before the first inspection or during shutdown are dated at resume. An observed change identifies no author, commit, or finished work.
- **The local estimate is mtime-based.** Copy, checkout, or another tool can distort it; a filesystem race between `git status` and `lstat` is possible for the same UID.
- **Persistence is bounded and single-instance.** 500 repositories and 512 KiB; concurrent writes between two instances are unsupported.
- **Discovery is bounded and non-exhaustive.** Repositories deeper than the limits or beyond the caps are omitted, with warnings for reached caps.
- **A local TOCTOU window remains.** Another process with the same UID can change `.git` markers or symlinks between the precheck and Git execution; no system lock provides atomicity.
- **Ahead/behind is local.** No `git fetch` is run, so remote state and last fetch can be stale.
- **Submodule internals are ignored.** `git status --ignore-submodules=all` is intentional; `canFastForward` is a hint, never merge authorization.
- **Diffs are scoped.** Compare uses `ref...HEAD` and excludes untracked files; conflicts show working copy vs. ours (`--ours`); large patches are truncated and flagged.
- **Worktrees are informational.** Bare repositories are not listed separately, and submodules are not opened as independent repositories.
- **Tern and omp are optional dependencies.** Without them, sessions stay unknown and playbooks return a native error; no session content is read.
- **The watcher requires the app to run.** A repository added deeper may need an explicit rescan.
- **Minimum supported platform validation is a limitation.** Rendering, dialogs, animations, the macOS package, and real FSEvents event ordering still need validation on the declared macOS 13.3 target; the Vite `safari15` target is not a substitute.
- **Builds are unsigned and unnotarized.** Gatekeeper may warn on first launch.

## Out of scope

- Multi-user accounts, remote hosting, cloud sync, and telemetry.
- Any local HTTP server, development port, or network request.
- GitLab integration, tokens, and associated environment variables.
- Reading omp session content, transcripts, session files, or Collab relay data. Only live block metadata through Tern is observed.
- Any Git write, `fetch`, merge, publication, or worktree creation by the application. Those remain external Terminal actions.

## Verification

Available checks:

```bash
pnpm typecheck
pnpm lint
pnpm test:parser
pnpm test:activity
pnpm test:rust
pnpm build
pnpm build:cli
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
```

Rust tests cover read-only Git status, `agent/*` branches, worktrees, diff path/reference validation, mtime estimation, activity persistence and pruning, settings/exclusions/pins, hygiene, the Tern harness, and bounded filtered scan. `src-tauri/tests/cli_mcp.rs` additionally covers write absence, byte/mtime identity of data files, real Git report counts, repository resolution, all diff modes, filters, and the MCP stdio transport. Client tests cover the parser, activity helpers, compact dates, deltas, state dots, filters/sorts, hygiene, pins, omp sessions, playbooks, and Markdown context.

Manual verification of the native app, WKWebView, the macOS package, and live FSEvents ordering remains outstanding.
