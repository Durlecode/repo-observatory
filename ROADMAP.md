# Roadmap

Repo Observatory is tracked against the code that exists, not a date-bound promise. This release-facing document summarizes current capability, known limits, and real follow-ups. The technical contract and threat model are in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Principles

- **Native first.** macOS & Windows Tauri v2 app. No local HTTP server, no port, no network exposure, no telemetry.
- **Read-only by default.** No Git write operation. Any future write would require an explicit scope and a separate security review.
- **Honest observation.** Missing, stale, or unobserved data stays explicitly unknown. Activity describes an observed Git state change, never an author, commit, or completed work; the local mtime estimate remains separate.
- **Clear boundary.** Rust owns Git, native file watching (FSEvents / `ReadDirectoryChangesW`), activity, settings, and OS lifecycle; React owns screen state, filters, and rendering. The IPC contract is explicit and camelCase.

## Current capability

### Desktop and discovery

- Tauri v2 app `Repo Observatory`, identifier `dev.durlecode.repo-observatory`, custom macOS overlay window (`titleBarStyle: Overlay`, `minimumSystemVersion` 13.3) and standard Windows decorated window (`tauri.windows.conf.json`, NSIS `currentUser` + portable ZIP), minimum 680 × 460.
- Bounded discovery: depth 12, 300 repositories, 100 top-level non-Git folders, 800 visited directories, 500 entries per directory, concurrency 6, symlinks not followed, dependency and artifact folders ignored.
- Persisted optional root, with a first-run default of `$HOME/Projects` / `%USERPROFILE%\Projects` when it exists, plus a recent roots switcher (`recentRoots`, capped at 5) in the title bar. Clearing the root does not touch files.
- Repository summaries with branch or detached label, upstream, ahead/behind, index/worktree/untracked/conflict counters, last fetch, hygiene, warnings, `agent/*` detection, linked worktrees, nested-path disambiguation, and pins.
- Generic read-only local agent detection (`claude`, `codex`, `opencode`, `aider`, `omp`) via macOS `libproc`/`KERN_PROCARGS2`, Windows x64 Win32/PEB (`CurrentDirectory` + bounded `CommandLine` head), and Linux `/proc/<pid>/{exe,cwd,cmdline}` (no shell, no transcript or environment reads, temporary buffers wiped via volatile stores after parsing), merged with optional Tern `omp` telemetry on macOS across both Git repositories and unversioned top-level folders.
- Bounded native watcher (FSEvents on macOS, `ReadDirectoryChangesW` on Windows) with artifact filtering, `.git/objects/pack` burst suppression, ~350 ms debounce, targeted reinspection, and rediscovery on `.git` add/remove.

### Radar and inspector

- Stable four-track radar grid at 680 and 980 px: state dot, name/nested parent badge/micro-badges, branch, non-zero counters and deltas, compact tabular date with exact tooltip, pins, and overlay actions.
- Six filters with counts: All / Active / Modified / Agents / Align / Conflicts, plus a compact `Priority / Recent / Name` sort selector. Align covers legacy `master`, behind upstream, and detached HEAD; fast-forward is a hint, not an align signal.
- Unversioned top-level folder signals: folders with a live agent surface in a highlighted banner at the top of the radar; quiet non-Git folders stay collapsed at the bottom with Open in Editor/Finder/Terminal and one-click exclusion.
- Compact inspector with observed activity, local estimate, hygiene (`master`, detached, behind, fast-forward, `AGENTS.md`/`CLAUDE.md`), worktree details (including `outside root` and `prunable` badges with guarded open actions), read-only **Submodules** visibility (`clean`/`dirty`/`drifted`/`uninitialized` + white-label intra-workspace root link), lazy read-only **Tree** explorer and bounded syntax-highlighted file preview with minimal language/folder glyphs, lazy read-only **Commits** swimlane graph (`All refs` / `Current`, bounded pagination up to 400 commits, inline ref/tag/PR/CI pills, and click-to-inspect commit details with per-file `DiffViewer`), read-only **Branches** tab (`merged`, `upstream gone`, `agent`, `worktree`, commit age), optional offline **Remote** tab when `remote-snapshot.json` is present, **Copy name** / **Copy path** / **Copy branch** shortcuts, and auto-detected **Open in Editor** (Antigravity, Cursor, Zed, VS Code, IntelliJ IDEA) plus Finder/Explorer and Terminal shortcuts confined to the root.
- Keyboard navigation, radar search over name/branch/path/upstream/worktree branches, and an exact 1h / 24h / 7d activity threshold.
- Settings for theme, activity threshold, preferred editor, `⌘K` playbook target (`Tern / omp`, `Copy prompt`, `Terminal`), optional menu bar / tray icon, background monitoring toggles (`watchWorkspace`, `detectLocalAgents`), root, excluded folders (with one-click exclusion for unversioned folders), repository groups, and up to 100 pins. Failed exclusion drafts are preserved; accepted settings trigger an authoritative rescan; frontend writes are serialized.
- `⌘K` command palette (Playbooks → Workspace → Actions → Repositories on open) with 7 repository playbooks (including *Create isolated worktree* and *Clean up stale branches*) and 2 global workspace hygiene playbooks (*Align workspace*, *Initialize standardized repo*), escaped Markdown context, pins, Editor/Finder/Terminal, and repositories; Tern and omp are optional external tools.

### Diffs, activity, and persistence

- Unstaged (including conflicts), staged, untracked, and `ref...HEAD` compare modes; unified and side-by-side views with Git line numbers; explicit "working copy vs. ours (`--ours`)" conflict label; binary and truncation reporting.
- Observed activity fields `firstObservedAt`, `lastObservedAt`, and `lastChangedAt`, with strict revision and fingerprint semantics. No retroactive attribution.
- Local mtime estimate from currently diffed paths, capped at 1000 examined entries, marked partial for exclusions or ignored future dates, and never persisted as activity.
- Atomic, bounded persistence in `~/Library/Application Support/dev.durlecode.repo-observatory/` (macOS) or `%APPDATA%\dev.durlecode.repo-observatory\` (Windows): 500 repositories / 512 KiB for activity; `0600` settings and history on Unix.
- Light/dark/system theme, optional menu-bar / system-tray icon, hide-to-tray behavior, and clean quit lifecycle.

### Read-only security

- No `fetch`, `pull`, `checkout`, `commit`, `push`, index mutation, merge, or worktree creation.
- Fixed Git argv without a shell, neutralized global/system config, inherited `GIT_*` removal, `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `GIT_PAGER=cat`, `LC_ALL=C`, literal pathspecs, disabled fsmonitor and hooks, explicit work tree and ceiling directories, a 5 s timeout (8 s for diffs), and an output cap.
- Path/reference validation against traversal, root escapes, and symlinks; `.git` markers must resolve inside the root; repository includes and `diff.orderFile` neutralized; shared-index layouts rejected.
- No network call, no HTTP port, no GitLab tokens, and no `.env`-driven runtime.

### Headless CLI and MCP

- `repo-observatory-cli` with `overview`, `report`, `repo`, `diff`, `agents`, `groups`, and `mcp`; strict per-subcommand options (including `--group` scoping on `overview`, `report`, and `agents`), exit `2` for usage and `1` for runtime errors, human or JSON output.
- Wrapper resolution through an executable `REPO_OBSERVATORY_CLI_BIN` (a value without a slash is a file relative to the current directory, not a `PATH` lookup), then the repository release binary, with an English stderr message if neither exists.
- MCP stdio server: JSON-RPC 2.0, one response per line, protocol versions `2025-03-26`/`2025-06-18`/`2025-11-25`, batches, notification handling, 1 MiB line bound, and standard error codes.
- Six read-only tools (`observatory_overview`, `observatory_alignment_report`, `observatory_repo_detail`, `observatory_repo_diff`, `observatory_active_agents`, and `observatory_list_groups`) with strict schemas, property descriptions, and annotations; fresh snapshots; no data-file access for `initialize`, `ping`, or `tools/list`; no writes to settings or activity.

## Shipped in v0.10.0

- **Compact Inspector UX & visual refinement** — streamlined the repository inspector header from 3 rows down to 2 crisp instrument rows (`Copy name`/`Copy path`/`Copy branch` unified into a single `Copy ▾` dropdown with **Markdown context**, icon-compact Refresh, `Clean` label replacing zeroed `idx 0 mod 0 ? 0 U 0` counters, and sharper Light-mode active segment contrast across tabs, diff modes, and commit scopes); folded clean `Submodules` banners by default and hid duplicate Submodules bars when the **Remote** tab already renders remote submodule drift; stacked `Fetch` + `Default Branch CI` beside `Probe` to lift Open Merge Requests above the fold; replaced the bare TitleBar watcher dot with a readable `Live` / `Paused` status pill; and hid zero `↑ 0 ↓ 0` indicators in the Commit Graph toolbar.
- **Contextual playbooks & automatic clipboard fallback** — trimmed the default `⌘K` Command Palette opening to the 3 core daily playbooks (*Open agent session*, *Audit changes*, *Prepare commit & MR/PR*) plus only those contextual playbooks actually triggered by the repository's live Git signals (*Migrate master to main*, *Realign branches*, *Clean up stale branches*) while keeping every playbook searchable; hid *Initialize standardized repo* unless unversioned folders exist; and added transparent fallback to `copy` whenever `Tern / omp` is configured but unavailable.
- **Lazy read-only Project Stack & Declared Commands (GUI + CLI + MCP)** — pure-Rust, symlink-safe root manifest reader (`src-tauri/src/project_stack.rs`, 64 KiB cap, zero Radar scan overhead, zero subprocesses or execution) detecting package managers, high-confidence frameworks (`pnpm`/`yarn`/`bun`/`npm`, `Cargo`, `Maven`/`Gradle`, `Composer`, `uv`/`poetry`/`pip`, `Go`), and strictly declared commands (`package.json`, `composer.json`, `justfile`, `Makefile`), surfaced as a compact copy-only header pill and injected into `observatory_repo_detail` (CLI/MCP) and `⌘K` Markdown context.
- **Read-only `git stash` visibility & inline patch preview** — zero-subprocess stash counter from `<common_dir>/refs/stash` + `<common_dir>/logs/refs/stash` (`src-tauri/src/stash.rs`), FSEvents-tracked freshness fingerprint, collapsible **Stashes** section in the inspector with on-demand read-only patch preview (`get_stash_diff` via `DiffViewer`, zero `apply`/`drop`), and exposure across `observatory_repo_detail` and `observatory_alignment_report`.
- **Refreshed README gallery screenshots** — updated inspector and Command Palette captures in `docs/assets/` from isolated demo builds.

## Shipped in v0.9.5

- **Live-editing stability, SWR diffs & non-blocking watcher (PR #43)** — eliminated UI flicker, scroll resets, and dropped watcher bursts during active agent edits:
  - Stale-while-revalidate `DiffViewer` keeping the previous patch and scroll position mounted during background reloads, skipping redundant diff IPC calls when the **Files** tab is hidden or the viewed file's `FileChange` signature is unchanged, paired with a single-flight detail coalescer, clean-to-dirty auto-selection, per-mode file counters, locked initial tab selection, and lazy CSS-hidden tab persistence on the same repository;
  - Live non-destructive refreshes in **Tree** (preserving expanded folders, scroll position, and selected preview via structural equality) and **Commits** (`HEAD`/ref signature reloads without losing scroll or open commit drawer);
  - Decoupled non-blocking watcher debounce loop (`watcher.rs`), deferred single-shot cooldown rescan (`pending_rescan`) plus immediate routing of already-captured paths so cooldown windows never silently drop edits, and 2 s throttling on `observatory:watcher-status`;
  - Checked `.git` metadata re-validation on `spawn_blocking` distinguishing discovery caps (`LimitExceeded`) from real structural errors (`OutsideRoot`), lightweight `lookup_repository_path` for `TreeViewer`, single-pass `inspect_submodules` in repository detail, targeted `git ls-files` fast paths for diff conflict/untracked checks, and conservative wildcard negation in `SimpleGitIgnore`.
- **Inspector decomposition, `React.memo` render isolation & `ARCHITECTURE.md` overhaul (PR #44)** — decomposed `repository-view.tsx` (1,636 → 432 lines) into memoized header, collapsible worktrees/submodules, and files-pane components; extracted `use-repository-inspector.ts` from `use-observatory.ts`; wrapped all major layout panes in `React.memo` with stabilized primitive-keyed ID sets in `App.tsx` so unrelated repository edits never re-render the active inspector or header; and aligned `docs/ARCHITECTURE.md` with the full `v0.9.4`–`v0.9.5` architecture, IPC contract, security/watcher hardening, and known limitations.
- **Sensitive-file veil hardening & Node 24 Actions CI (PR #42)** — hid **Open in Editor** and **Open in Finder/Explorer** actions on sensitive files veiled by default in `TreeViewer` until explicitly revealed, and migrated GitHub Actions workflows (`ci.yml`, `release.yml`, `codeql.yml`) to Node 24-compatible action versions.

## Shipped in v0.9.4

- **Interactive read-only Commit Graph & Commit Inspector** — replaced the bounded 15-commit flat preview in the **Commits** tab with a lazy, zero-dependency SVG swimlane commit graph (`All refs` vs `Current`, initial 80 commits with bounded `Load more` up to 400 commits, quick filter over subject/author/ref/SHA, keyboard navigation, and copyable SHAs):
  - Dedicated read-only Rust IPC commands (`get_commit_graph`, `get_commit_detail`, `get_commit_file_diff`) invoked only when interacting with the **Commits** tab — zero overhead on workspace discovery, FSEvents watching, CLI, or MCP;
  - Deterministic O(N × L) swimlane layout with calm semantic Catppuccin-aligned rail tones (automatic `agent/*` to mainline color transition, single-lane minimal footprint on linear history, hollow merge nodes, rounded-square root nodes);
  - Smart ref collapsing (`main · origin` when synchronized), secondary worktree markers, and strictly passive optional overlays from `remote-snapshot.json` (`#PR` + CI status dot, `remote moved` indicator on probe drift) with full offline degradation when absent;
  - Click-to-inspect read-only commit drawer (closed by default) surfacing full commit message, clickable parents, `--first-parent` touched files (`A/M/D/R/C/T`, rename pair, `+add / −del`, binary), and inline unified/split patches via the existing `DiffViewer`.
- **Demo preset & gallery refresh** — added `inspector-commits-dark` isolated demo preset and embedded `docs/assets/inspector-commits-dark.png` in the README gallery.

## Shipped in v0.9.3

- **Remote companion v0.2/v0.3 offline UI integration** — extended the strictly read-only, offline `schemaVersion: 1` companion integration with:
  - Open MR/PR `current` / `agent` branch badges reconciled against live FSEvents branch state, stable priority ordering, and Radar/tab warning tones for merge conflicts and unresolved discussions without adding new Radar pills;
  - Remote `.gitmodules` submodule visibility (`probe.submodules[]`) in a dedicated conditional **Submodules** section inside the **Remote** tab, a clickable `remote drifted` bridge badge in the local **Submodules** panel, and blended `N sub · remote` Radar pill enrichment;
  - Bounded read-only `remote-events.json` loader (`1 MiB` / `200` events cap, forward-compatible `#[serde(other)] Unknown` variants, sanitized URLs) sharing the single non-recursive AppData watcher, surfaced in a per-repository **Recent Transitions** section and a filterable workspace/group-scoped **Remote Transitions** dialog (`TitleBar` + `⌘K`) with resolved-event suppression.
- **Isolated demo launch mode & refreshed gallery (PR #39 + v0.9.3 presets)** — opt-in `REPO_OBSERVATORY_DEMO_*` isolated launch presets (including `inspector-remote-dark` and `remote-changes-dark`) plus an offline fixture seeder (`scripts/seed-demo-remote.mjs`) and refreshed README screenshots.

## Shipped in v0.9.2

- **Upgrade-safe per-record `fingerprintVersion` re-anchoring (PR #37)** — versioned `activity_fingerprint` per repository record (`FINGERPRINT_VERSION = 2`, defaulting legacy v0.9.x entries to `1` without touching `STORE_VERSION`) so formula changes re-anchor silently across single- and multi-root workspaces without rewriting `lastChangedAt` or causing one-time false `Active` spikes on upgrade.
- **README remote companion & v0.9 documentation alignment** — documented the optional decoupled companion [repo-observatory-remote](https://github.com/Durlecode/repo-observatory-remote) alongside bring-your-own-fetch workflows, and refreshed Highlights for the offline Tree viewer, IntelliJ IDEA support, and Copy name actions.

## Shipped in v0.9.1

- **Idle WebView2 CPU/GPU & window-pause optimization (PR #35)** — replaced the continuous pulse on the titlebar `Live` watcher dot with a calm static ring, migrated `.signal-pulse` and `.agent-pulse` from non-composited `box-shadow` keyframes to GPU-composited `::after` rings (`transform` + `opacity`), and added native `observatory:window-active` lifecycle notifications to pause CSS animations and the periodic `useNow` timer while minimized or hidden.
- **Anti false-positive `Active` activity fingerprint (PR #35)** — excluded `.git/index` stat-cache mtime/size from `activity_fingerprint` (retained in the scan-cache `fingerprint`), so external `git status` refreshes on clean repositories no longer trigger false `Active` timestamps while real edits, staging, commits, branch switches, and `git fetch` still register immediately.
- **Remote tab cached-state honesty during errors (PR #34)** — attenuated stale green `in sync` / `CI passed` / `up to date` badges to muted `in sync (cached)` and `cached` indicators with failure-reason tooltips whenever an active repository error or degraded host state (`authMissing`, `unreachable`, `degraded`) supersedes older preserved probe, fetch, or forge data.
- **Windows benchmark workspace generator (PR #33, PR #35)** — added `scripts/create-windows-bench-workspace.ps1` (PowerShell 5.1 & 7+, offline, white-label, ReadOnly-safe `.git/objects` handling) for reproducible 60-repository Windows NTFS and CRLF scale testing.

## Shipped in v0.9

- **Windows working-tree EOL & long-path compatibility (PR #28)** — removed hardcoded `-c core.autocrlf=false` from `BASE_ARGS` and added a single cached, `--no-includes`, strictly allowlisted read of host working-tree scalars (`core.autocrlf`, `core.eol`, `core.longpaths`, including `%PROGRAMDATA%\Git\config` on Windows) forwarded only as fallbacks when not locally overridden in `.git/config` or `config.worktree`, eliminating false full-file `+N / -N` CRLF diffs on Windows while preserving full defensive Git isolation.
- **IntelliJ IDEA native editor support & Copy name action (PR #30)** — added **IntelliJ IDEA** to the read-only editor catalog on macOS (`/Applications` and `~/Applications` for Ultimate/CE/Toolbox) and Windows (standard install roots, bounded 1-level versioned JetBrains install folders, Toolbox scripts, and `PATH`), plus one-click **Copy name** actions on Radar rows and in the Inspector header.
- **Offline Tree syntax highlighting & Catppuccin-inspired file icons (PR #31)** — added curated 100% offline syntax highlighting (`highlight.js/lib/core`, 22 languages in a dedicated `syntax` chunk, rendered as safe React spans with zero `dangerouslySetInnerHTML` and a 64 KiB / 2,000-line plain-text cap) and ~25 minimal inline SVG file/folder glyphs mapped to Catppuccin Latte (light) / Mocha (dark) OKLCH tokens.

## Shipped in v0.8

- **Optional offline `remote-snapshot.json` reader & Remote tab (PR #25)** — bounded read-only Rust reader (`src-tauri/src/remote_snapshot.rs`, 8 MiB cap, `schemaVersion: 1`, matching active root only, zero network calls or companion invocations) with non-recursive local data-dir watch (`get_remote_snapshot` + `observatory:remote-snapshot-updated`), discrete Radar micro-signals (`drift`, open MR/PR counts, `CI ✕`) with explicit source/freshness tooltips (`via repo-observatory-remote · <age>`), and an Inspector **Remote** tab (probe/fetch, default-branch CI + failed jobs, open MR/PRs, latest remote commits, latest release) that disappears completely when no snapshot is present. Also separated outer scroll containers from inner flex columns across `RemotePanel`, `CommitList`, `BranchList`, and `GroupManagerDialog` so cards never shrink vertically on shorter windows.
- **Lazy read-only project Tree tab & compact Inspector diff controls (PR #26)** — confined, on-demand directory listing (`list_repository_directory`, 500-entry cap, `.git/` blocked, symlinks never followed, noisy build/dependency folders dimmed, cross-referenced with local Git status) and bounded 256 KiB UTF-8 file previews (`read_repository_file`, binary detection, tabular line numbers, local click-to-reveal privacy veil on sensitive filenames, direct confined Editor / Finder-Explorer hand-off), plus a compact single-row `h-6` diff-mode segmented control matching the Inspector tabs.

## Shipped in v0.7

- **Repository groups (Desktop, CLI, MCP — PR #21)** — ordered, multi-root repository groups stored in `settings.json` (`repoGroups`, normalized relative paths, optional 1-line note), fast-path scoped inspection without walking unrelated workspace repositories, explicit `missingRepos`/`excludedRepos` reporting, offline `GroupConsistencySummary` (branch alignment + shared/linked submodule mismatches), compact title-bar group switcher, `GroupManagerDialog` (ordering + one-click *Include linked submodules*), Inspector group membership menu, `⌘K` group switching & group-scoped *Align* playbooks, and automatic `--prerelease` detection in `.github/workflows/release.yml`.
- **Large-workspace & Windows responsiveness pass (PR #22, #23)** — cut clean single-branch Git subprocesses from ~7 down to 2 (conditional `numstat`, fast-path pure-Rust config safety pre-screen, `FETCH_HEAD` direct read, single-worktree synthesis), batched `activity.json` persistence to one atomic write per scan/batch, switched Windows process enumeration to `CreateToolhelp32Snapshot` name pre-filtering, stopped known `.git` modify events and watcher overflows from looping full rescans (with rescan cooldown and non-destructive watcher deadlines), paused agent polling when hidden/minimized or during active scans, and added backward-compatible **Live file watcher** (`watchWorkspace`) and **Local agent detection** (`detectLocalAgents`) toggles in Settings.

## Shipped in v0.6

- **Linux headless CLI & stdio MCP (`x86_64` & `aarch64`, PR #18)** — decoupled `default = ["desktop"]` Cargo feature so `repo-observatory-cli` builds and tests with `--no-default-features` on Linux servers, WSL2, and containers with zero GTK/WebKitGTK dependencies; read-only Linux `/proc/<pid>/{exe,cwd,cmdline}` local agent scanner; Linux x64/arm64 CI and unified GitHub Release tarballs with `SHA256SUMS.txt` and Build Provenance Attestations.
- **Submodule radar & alignment visibility + Windows Scoop bucket (`v0.6.0`)** — lightweight `SubmoduleHygieneSummary` (`total`/`dirty`/`drifted`/`uninitialized`, zero subprocesses when `.gitmodules` is absent) surfaced as compact radar pills, in `observatory_alignment_report` (`dirtySubmodules`, `driftedSubmodules`, `uninitializedSubmodules`, `submoduleIssues`), and in `align_workspace`; white-label submodule added to `scripts/create-demo-workspace.sh`; official Windows Scoop bucket (`Durlecode/scoop-bucket`).

## Shipped in v0.5

- **Read-only submodules & white-label correlation (PR #15)** — dedicated `src-tauri/src/submodules.rs` engine inspecting `.gitmodules`, HEAD gitlinks, and local submodule status (`clean`/`dirty`/`drifted`/`uninitialized`, capped at 50) with normalized remote URL matching to link shared intra-workspace root repositories (`≠ root HEAD` badge and one-click navigation in the inspector, plus CLI/MCP exposure).
- **Outside-root & prunable worktrees + strict Windows CI (PR #15)** — flags linked worktrees outside the active workspace root or missing on disk (`outside root` / `prunable`) in the inspector (with guarded open actions), alignment reports, and workspace playbooks, alongside strict Windows CI verification.
- **Hardening & hygiene (`v0.5.1`)** — UTF-8-safe ASCII prefix/suffix parsing in `local_agents.rs` and `submodules.rs`, volatile memory wiping for temporary argv/PEB buffers, hardened Windows `.cmd` editor and `%SystemRoot%`-anchored Explorer/PowerShell launches, and `submodule_count` tracking in `summary_signature`.

## Shipped in v0.4

- **Native Windows x64 parity (PR #12, #13, #14)** — cross-platform path canonicalization (`\\?\` verbatim prefix handling) and case-insensitive containment (`platform.rs`), `ReadDirectoryChangesW` watcher, Windows x64 Win32/PEB read-only local agent detection (stopping before `Environment` at offset `0x80`), Windows editor/Explorer/Terminal hand-offs, NSIS `currentUser` + portable ZIP + CLI ZIP packaging, 300-repository discovery cap, and unified multi-OS GitHub Releases with `SHA256SUMS.txt` and Build Provenance Attestations.

## Shipped in v0.3

- **Modular architecture pass (PR #10)** — decomposed `src-tauri/src/app.rs` → `src-tauri/src/app/`, `src-tauri/src/harness.rs` → `src-tauri/src/harness/`, and `src/App.tsx` → `title-bar.tsx`, `filter-rail.tsx`, and `use-radar-shortcuts.ts` with zero behavioral or contract changes.
- **Read-only local branch detection & hygiene (`v0.3.0`)** — dedicated `src-tauri/src/branches.rs` engine inspecting `refs/heads/` (capped at 100, conditional `--merged` only on multi-branch repos), compact radar stale-branch pills, Inspector **Branches** tab with factual badges (`current`, `worktree`, `agent`, `merged`, `upstream gone`) and explicit local-only notice, CLI/MCP exposure (`mergedBranches`, `goneBranches`, `staleBranches`, and `branches` detail), and the repository-scoped *Clean up stale branches* (`clean_stale_branches`) playbook in `⌘K`.

## Shipped in v0.2

All three v0.2 milestones are implemented while preserving every read-only, offline, and 680 px minimum layout invariant:

1. **Daily ergonomics (PR #3)** — radar sorting (`Priority` / `Recent` / `Name`), read-only commit preview (`↑` / `↓` + recent 15), auto-detected Open in Editor (Antigravity, Cursor, Zed, VS Code), and `recentRoots` quick switcher (capped at 5).
2. **Multi-agent detection & unversioned folder visibility (PR #4)** — read-only macOS `libproc` local agent scanner (`claude`, `codex`, `opencode`, `aider`, `omp`) merged with optional Tern `omp` telemetry, non-Git top-level folder visibility with live-agent banner and one-click exclusion, and configurable `⌘K` playbook targets (`Tern / omp`, `Copy prompt`, `Terminal`).
3. **Global hygiene playbooks & `v0.2.0` release** — workspace-scoped playbooks (*Align workspace*, *Initialize standardized repo*) plus *Create isolated worktree*, nested repository path disambiguation in the radar, inspector, and command palette, and `v0.2.0` documentation and metadata.

## Planned beyond v0.9

- Optional Winget manifest alongside `Durlecode/scoop-bucket` and `Durlecode/homebrew-tap`.
- Signed & notarized macOS/Windows desktop builds once Developer ID / Authenticode certificates are in place.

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
- **Submodule internals do not affect parent Git status.** Parent `git status --ignore-submodules=all` is intentional so dirty submodules never pollute parent file counters; submodule state (`clean`/`dirty`/`drifted`/`uninitialized`) and intra-workspace root links are inspected separately in repository detail (`submodules.rs`) without running `git submodule update` or `fetch`. `canFastForward` is a hint, never merge authorization.
- **Diffs are scoped.** Compare uses `ref...HEAD` and excludes untracked files; conflicts show working copy vs. ours (`--ours`); large patches are truncated and flagged.
- **Worktrees are informational.** Bare repositories are not listed separately, and submodules are not opened as independent repositories.
- **Tern and omp are optional dependencies.** Without Tern, local `claude`/`codex`/`opencode`/`aider`/`omp` processes are still detected read-only by `cwd` (with `unknown` working/idle state) and `⌘K` playbooks can target **Copy prompt** or **Terminal**; no session content or transcript is ever read.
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
pnpm test:graph
pnpm test:rust
pnpm build
pnpm build:cli
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
```

Rust tests cover read-only Git status, `agent/*` branches, worktrees, diff path/reference validation, mtime estimation, activity persistence and pruning, settings/exclusions/pins, hygiene, the Tern harness, and bounded filtered scan. `src-tauri/tests/cli_mcp.rs` additionally covers write absence, byte/mtime identity of data files, real Git report counts, repository resolution, all diff modes, filters, and the MCP stdio transport. Client tests cover the parser, activity helpers, compact dates, deltas, state dots, filters/sorts, hygiene, pins, omp sessions, playbooks, and Markdown context.

Manual verification of the native app, WKWebView, the macOS package, and live FSEvents ordering remains outstanding.
