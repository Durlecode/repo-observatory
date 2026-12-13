# Repo Observatory — Architecture

Repo Observatory is a native macOS and Windows Tauri v2 application for inspecting the Git repositories inside one local project folder. The Git engine, native filesystem watcher (FSEvents on macOS, `ReadDirectoryChangesW` on Windows), activity history, settings, CLI, and MCP server live in Rust; the interface is a Vite + React 19 + strict TypeScript + Tailwind CSS v4 + Radix UI SPA loaded by Tauri.

There is no local HTTP server, no development port, no network request, and no HMR. The application does not contact GitLab or any remote service, and it executes no Git write command: no `fetch`, `pull`, `checkout`, `commit`, `push`, index mutation, merge, or worktree creation. Git operations remain in an external Terminal opened by the user.

This document is the complete technical reference. The shorter project overview is in [README.md](../README.md); current release-facing status and open work are in [ROADMAP.md](../ROADMAP.md).

## Runtime and boundaries

- **Native first.** Tauri v2 app, bundle identifier `dev.durlecode.repo-observatory`, custom macOS overlay window (`tauri.macos.conf.json`: `titleBarStyle: Overlay`, `hiddenTitle`, `minimumSystemVersion` 13.3) and standard Windows decorated window (`tauri.windows.conf.json`: NSIS `currentUser`), minimum window 680 × 460, default 980 × 680.
- **Rust owns state.** Git, filesystem watching, activity persistence, settings, path confinement, platform abstraction (`platform.rs`), local agent scanning, Tern integration (macOS), the CLI, MCP, and OS lifecycle are Rust.
- **React owns presentation.** Screen state, filters, selection, the radar, the inspector, the command palette, and keyboard interaction are frontend concerns.
- **Explicit IPC.** The contract is camelCase and defined in `src/lib/contracts.ts`; errors crossing IPC are safe strings for the user.
- **No embedded web server.** `pnpm dev` is `tauri dev --no-dev-server`; `beforeDevCommand` runs `pnpm build`; production loads `frontendDist: ../dist`. No port is opened and no HMR connection exists.
- **Local fonts.** IBM Plex Sans and IBM Plex Mono are served from `@fontsource`; no font network request is required.

## Repository layout

```text
src/
  main.tsx                                React entry point, local IBM Plex fonts
  App.tsx                                 root layout, alert banners, radar/inspector shell, stabilized props
  components/
    title-bar.tsx                         macOS drag region, root/group switcher, watcher dot, search, actions
    filter-rail.tsx                       numbered radar filters, sort selector, activity threshold
    repo-radar-list.tsx                   CSS Grid radar, pins, overlay actions, unversioned folders
    status-dot.tsx                        6 px state dots and titled FSEvents signal
    agent-session-badge.tsx               multi-agent badge (omp/claude/codex/opencode/aider), Tern focus
    command-palette.tsx                   ⌘K palette, configurable playbook target, pins, groups, context
    group-manager-dialog.tsx              create/edit/reorder workspace repository groups
    repository-view.tsx                   thin memoized inspector orchestrator, locked tab & lazy tab persistence
    repository-inspector-header.tsx       header, hygiene badges, groups menu, actions, counters, tab switcher
    repository-collapsible-sections.tsx   collapsible Worktrees and Submodules sections
    repository-files-pane.tsx             Files tab split pane: mode switcher with counts, ChangeList, DiffViewer
    commit-graph-view.tsx                 lazy read-only SVG commit graph (All refs / Current, 80–400 cap)
    commit-graph-rail.tsx                 memoized per-row SVG swimlane rail
    commit-inspector.tsx                  on-demand commit detail drawer with --first-parent file diffs
    branch-list.tsx                       bounded read-only local branch inventory (merged, upstream gone)
    remote-panel.tsx                      optional offline Remote tab from `remote-snapshot.json` + `remote-events.json`
    remote-changes-dialog.tsx             cross-repository offline remote transitions modal
    remote-events-section.tsx             per-repository remote transition feed
    remote-submodules-section.tsx         remote `.gitmodules` drift & mismatch section
    remote-primitives.tsx                 shared Remote badges and provenance helpers
    tree-viewer.tsx                       lazy read-only project tree explorer, live-refresh, bounded preview, privacy veil
    file-icon.tsx                         minimal inline SVG language and folder icons (Catppuccin-inspired tokens)
    change-list.tsx                       files in the current diff mode, corrected Radix viewport
    diff-viewer.tsx                       stale-while-revalidate unified / side-by-side diff (shared parser)
    settings-dialog.tsx                   theme, threshold, editor, menu bar, monitoring, root, exclusions
    ui/                                   Radix/shadcn primitives (dialog, dropdown-menu, select, switch)
  hooks/
    use-observatory.ts                    workspace snapshots, serialized settings, native events, flashes, actions
    use-repository-inspector.ts           inspected repo detail, single-flight coalescer, SWR diff effects
    use-demo-launch.ts                    isolated opt-in demo preset orchestration & readiness signaling
    use-radar-shortcuts.ts                keyboard shortcuts (⌘K, ⌘R, ⌘,, /, 1–6, j/k/arrows, Escape)
    use-window-active.ts                  native + browser visibility/minimize state pausing idle timers/animations
    use-now.ts                            15 s clock paused while window is inactive
    use-theme.ts                          persistent native theme
  lib/
    contracts.ts                          IPC/event contract (camelCase)
    tauri-api.ts                          typed invoke, listeners, folder picker
    activity.ts                           dates, radar, state dots, filters, hygiene, pins
    agents.ts                             playbooks, ordering, preferred agent session
    commit-graph.ts                       zero-dependency O(N × L) swimlane layout, ref collapsing, remote overlays
    groups.ts                             root-scoped repository group matching and ordering
    live-refresh.ts                       SWR equality helpers, Compare fingerprinting, same-repo reconciliation
    repository-context.ts                 escaped local Markdown context
    clipboard.ts                          local copy with WKWebView fallback
    diff.ts                               unified patch parser
    format.ts                             compact dates, deltas, separator normalization, English formats
    remote.ts                             optional offline remote micro-signals, MR reconciliation, event filtering
    tree.ts                               byte-size formatting, native path join, Git status indexing, privacy veil guards
    file-icons.ts                         filename and extension classification for tree glyphs
    syntax.ts                             curated offline highlight.js/lib/core tokenizer (64 KB / 2,000-line cap, no innerHTML)
    platform.ts                           runtime OS detection, shortcut formatting, default playbook target
    utils.ts                              cn()
  styles/globals.css                      Tailwind v4 tokens, radar grid, reduced motion

src-tauri/
  src/app/                    AppState, Tauri lifecycle, scan/watcher routing, agent registry, IPC commands
    mod.rs                    AppState core, watcher health/throttling, deferred cooldown rescan, tray/publish, build/run
    scan.rs                   bounded discovery, inspect_one, watcher batch routing, detail/diff/commit-graph, path lookups
    agents.rs                 AgentRegistry, telemetry polling, focus_agent_session, launch_agent_playbook
    remote.rs                 optional offline `remote-snapshot.json` & `remote-events.json` caches and data-dir watch
    demo.rs                   isolated demo launch presets and ephemeral AppData setup
    commands.rs               #[tauri::command] handlers, settings updates, confined open helpers
    tests.rs                  AppState unit & integration tests
  src/editor.rs               read-only macOS/Windows editor detection and confined open
  src/branches.rs             bounded read-only local branch inspection (`for-each-ref`, conditional `--merged`)
  src/commit_graph.rs         lazy bounded read-only commit graph, commit detail, and --first-parent file diff
  src/groups.rs               validated persistent repository groups shared across GUI, CLI, and MCP
  src/project_stack.rs        lazy bounded read-only root manifest stack & declared-command detector (zero subprocesses)
  src/stash.rs                zero-subprocess reflog stash listing + read-only `git stash show --patch`
  src/submodules.rs           bounded read-only `.gitmodules` & gitlink inspection + white-label root correlation
  src/git.rs                  read-only Git engine, diffs (`ls-files` fast paths), commits, worktrees
  src/platform.rs             cross-platform canonicalization (Win32 `\\?\` handling), containment, Git/env resolution, `CREATE_NO_WINDOW`
  src/activity.rs             persistent observed history
  src/settings.rs             persistent settings, pin validation
  src/metadata.rs             validated scan exclusions, checked confinement preflights, conservative `.gitignore`, non-Git discovery
  src/harness/                optional Tern integration (macOS), multi-agent merge, omp playbooks
    mod.rs                    HarnessKind, AgentSource, PlaybookId, ActiveAgents normalization
    tern.rs                   Tern binary resolution, JSON inspect parsing, local agent merge, focus_block
    playbooks.rs              workspace context formatting, private 0600 briefs, block proof, launch
    tests.rs                  harness unit tests
  src/local_agents.rs         read-only macOS `libproc`, Windows x64 Win32/PEB, and Linux `/proc` local agent detection (no shell, no env reads)
  src/watcher.rs              FSEvents / ReadDirectoryChangesW, decoupled non-blocking debounce, Tauri events
  src/tray.rs                 menu bar (macOS) and system tray (Windows) lifecycle
  src/query.rs                headless read-only query context and report formatting
  src/remote_snapshot.rs      bounded offline reader for optional `remote-snapshot.json` (`schemaVersion: 1`, 8 MiB cap)
  src/remote_events.rs        bounded offline reader for optional `remote-events.json` (`schemaVersion: 1`, 200 events / 1 MiB cap)
  src/mcp.rs                  MCP JSON-RPC stdio server
  src/contracts.rs            serialized IPC types
  src/local_modification.rs   mtime-based local estimate
  src/process.rs              bounded Git subprocess execution
  src/fs_util.rs              filesystem helpers (atomic write with Windows rename retry)
  src/time_util.rs            timestamp helpers
  src/tree.rs                 confined lazy directory listing and bounded UTF-8 file preview
  src/bin/repo-observatory-cli.rs   headless CLI
  src/lib.rs, src/main.rs     library and GUI entry points
  tauri.conf.json             shared Tauri base config (`frontendDist: ../dist`)
  tauri.macos.conf.json       macOS Overlay window, `.app`/`.dmg` bundle overrides
  tauri.windows.conf.json     Windows NSIS `currentUser` bundle overrides
```

## Build and runtime model

```bash
pnpm install
pnpm dev            # tauri dev --no-dev-server
pnpm build          # Vite -> dist/
pnpm tauri build    # native macOS bundle
```

`pnpm dev` launches the Tauri CLI with `--no-dev-server`. Native configuration runs `beforeDevCommand: pnpm build` and loads the produced bundle; no local port is opened, even in development. The production build uses `frontendDist: ../dist`.

Frontend checks:

```bash
pnpm typecheck
pnpm lint
pnpm test:parser
pnpm test:activity
pnpm test:graph
pnpm test:rust
pnpm build
pnpm build:cli
```

- `pnpm test:parser` covers deterministic patch-parser regressions.
- `pnpm test:activity` covers client helpers: selection and activity thresholds, compact dates (`now`, `3m`, `21h`, `3d`, short date), zero deltas hidden, state dots, hygiene, stable pins that respect every filter, preferred agent sessions, playbooks, local Markdown copy, tree helpers and privacy veil guards, remote signals/events, and live-refresh reconciliation.
- `pnpm test:graph` covers the zero-dependency SVG commit graph swimlane layout, ref badge collapsing, passive remote overlays, and text filtering.
- The Git engine, commit graph, persistence, scan, watcher routing, local estimate, settings, groups, submodules, remote snapshot/events, Tern harness, and filtered scan tests live in `src-tauri/` and run through `pnpm test:rust`.
- `pnpm build` does not serve a port; Vite emits `dist/`, consumed by Tauri. `pnpm build:cli` compiles the headless CLI/MCP binary with `--no-default-features`.

## Usage

### Choose a root

The root pill in the title bar shows the abbreviated path (for example `~/Projects`) and opens a quick-switch menu listing the 5 most recently used roots (`recentRoots`), **Choose folder…** (native macOS picker through `tauri-plugin-dialog`), and **Clear root**. Validation starts a bounded scan and records the root in MRU order. **Clear root** removes the active root without touching files or erasing `recentRoots`; the contract applies `update_settings({ root: null })`.

### Read the radar

Each row is a stable four-track grid — status/name/micro-badges `minmax(0, 1fr)`, branch, metrics, date — including at the window's minimum widths. Column starts remain identical across rows at 680 and 980 px. The date keeps at least 84 px and counters retain a reasonable width.

A row shows a state dot, a discreet pin when pinned, a compact parent-path pill (with full `relativePath` tooltip) when a repository is nested below the workspace root, `agent`/`wt`/live-agent badges, the branch (only the suffix for `agent/…`, with the full name in a tooltip), non-zero counters (`idx`, `mod`, `?`, `↑`, `↓`), and each side of a line delta only when non-zero. The date is compact and tabular: `now`, `3m`, `21h`, `3d`, then `Oct 29` beyond a week, without ellipsis; `~` marks a local mtime estimate. A Radix tooltip provides the exact date (seconds, timezone, and raw ISO), the source, and the limits of an estimate. Actions sit in an absolute overlay without shifting the grid and use the current row background; the overlay stops before the date so the date target and its tooltip remain accessible.

### Filter and search

Six numbered filters — **All / Active / Modified / Agents / Align / Conflicts** — each with a count.

- **Active** uses the activity threshold and the selected date.
- **Modified** requires local work or conflicts.
- **Agents** includes `agent/*` branches, linked worktrees, repositories with multiple worktrees, and any live agent session (Tern/omp or local `claude`, `codex`, `opencode`, `aider`, `omp` processes detected read-only by `cwd`). Unversioned top-level folders with a live agent are surfaced at the top of the radar; quiet non-Git top-level folders stay collapsed at the bottom with one-click exclusion.
- **Align** selects only `usesLegacyMaster`, `behindUpstream`, or `hasDetachedHead`. `canFastForward` is **not** an align signal.
- **Conflicts** covers conflicts and inspection errors.

Pinned repositories respect every filter and the search: they bypass no predicate, appear first among matching results in recorded pin priority, and do not mutate the settings list. A refused pin (100-entry limit or settings busy) shows a message instead of failing silently.

Radar search (`/`) covers name, branch, path, upstream, and worktree branches. A compact sort selector beside the **1h / 24h / 7d** threshold switches radar ordering between **Priority** (operational urgency), **Recent** (newest activity first), and **Name** (alphabetical) while keeping pinned repositories at the top in operator priority order. The **1h / 24h / 7d** threshold is exact: a selected date strictly younger than the threshold is active. Active uses the observed date or, when absent, the local estimate; the green **live** dot uses only the observed date.

### Inspect a repository

The compact inspector shows the branch, upstream, ahead/behind, index/worktree/untracked/conflict counters, observed Git activity, local estimate, and hygiene signals (`master`, `detached`, `behind`, `fast-forward`, `AGENTS.md or CLAUDE.md`). The `fast-forward` label is a local hint, never merge authorization.

Repositories on an `agent/*` branch are marked **agent**. Linked worktrees are marked **worktree** and listed with path, branch, HEAD, main worktree, bare or detached state, and Finder/Terminal shortcuts. omp sessions use an **omp** badge: `working` pulses in iris, `idle` stays stable, `unknown` stays visible without inventing state; clicking focuses the session in Tern through IPC, and an error is displayed without opening or closing the inspector.

### Read diffs, project tree, commit graph, branches, and remote

The inspector locks its initial default tab (`Commits` on clean diverged repositories, otherwise `Files`) once per repository so subsequent live edits or commits never switch tabs under the user's feet. Visited tabs stay lazily mounted per repository (hidden via CSS while inactive, with zero background IPC until re-activated) so switching between **Files**, **Tree**, and **Commits** preserves scroll position, expanded folders, pagination, and open drawers.

Four diff modes under the **Files** tab: **Unstaged** (including conflicts), **Staged**, **Untracked**, and **Compare** (`ref...HEAD`), with compact non-zero file counts on the worktree modes. Compare preselects the repository's upstream when it appears in the validated references, otherwise `main`/`origin/main`, otherwise another reference. The file list comes from the full `ref → HEAD` patch, never from the working tree, and pure working-tree edits do not re-run Compare diffs while `HEAD`, refs, and `lastFetch` remain unchanged. For a conflicted file, the detail explicitly says **"Conflict: working copy vs. ours (--ours)"**. The viewer keeps both **unified** and **side-by-side** views with Git line numbers and uses stale-while-revalidate refreshes (keeping existing DOM mounted and preserving object identity when unchanged so scroll position and text selection survive live agent edits). Transitions from a clean repository to dirty automatically select the first changed file (switching to **Untracked** or **Staged** if **Unstaged** is empty).

The **Tree** tab provides a strictly lazy, read-only project explorer (`src-tauri/src/tree.rs`, confined via lightweight `lookup_repository_path` without walking `.git/objects/`): nothing is scanned until the tab is opened, directories load on demand (capped at 500 entries per directory, `.git/` excluded, noisy build/dependency folders dimmed, symlinks never followed, local Git status badges cross-referenced from `detail.files`), and file previews are bounded to 256 KiB with binary detection, tabular line numbers, and a fail-closed local click-to-reveal privacy veil on sensitive filenames (`.env*`, `*.pem`, `*.key`, etc.) that hides **Open in Editor** and **Reveal in Finder/Explorer** while loading or veiled. On repository updates, `TreeViewer` silently refreshes the root, expanded directories (up to 20), and the open file preview in place without collapsing folders, resetting scroll, or clearing revealed sensitive paths.

The **Commits** tab (also reachable by clicking the upstream `↑`/`↓` badge, and opened by default on clean repositories with ahead/behind divergence) renders a lazy, zero-dependency, strictly read-only SVG **Commit Graph** (`src-tauri/src/commit_graph.rs`, `src/lib/commit-graph.ts`, `src/components/commit-graph-view.tsx`) under the same `process.rs` hardening and a 512 KiB output cap: switchable between **All refs** and **Current** branch, progressively paginated from 80 up to 400 commits (re-fetching from tip for topological consistency), with collapsed ref pills (`main · origin`), secondary worktree markers, passive optional `remote-snapshot.json` badges (`#PR` + CI dot, `remote moved`), text filtering, and keyboard navigation (`↑`/`↓`/`Esc` gated on active tab). Clicking any commit opens the on-demand **Commit Inspector** (`commit-inspector.tsx`) showing copyable SHA, commit body, clickable parent jumps, `--first-parent` touched files (handling root commits, `-M` renames, binaries, and merges), and an inline per-file `DiffViewer`. Graph live refreshes track all local branch head hashes so commits on secondary branches or linked worktrees update **All refs** seamlessly.

The **Branches** tab (also reachable by clicking the branch badge in the inspector header) lists up to 100 local branches under `refs/heads/` sorted by most recent committer date, with factual signals (`current`, `worktree`, `agent`, `merged` via strict Git ancestry against local `main` → `master` → `HEAD`, and `upstream gone` from `[gone]`), upstream divergence, short commit hash, relative commit age with exact tooltip, and click-to-copy branch name. The radar also surfaces a compact hygiene pill when a repository has non-zero merged or `[gone]` branches, with a tooltip explaining that the view is strictly local (no `git fetch` or deletion).

When optional offline `remote-snapshot.json` (`schemaVersion: 1`, 8 MiB cap) and `remote-events.json` (`schemaVersion: 1`, max 200 transitions / 1 MiB cap) caches written externally into the OS data folder match the active root, the title bar surfaces a compact remote transitions pill opening `RemoteChangesDialog`, the radar adds discrete micro-signals (`drift`, open MR/PR count, `CI ✕`, submodule drift) with provenance tooltips (`via repo-observatory-remote · <age>`), and the inspector displays a **Remote** tab (probe/fetch state, `.gitmodules` remote submodule drift, default-branch CI and failed jobs, open MR/PRs with `unresolvedDiscussions`, `isCurrentBranch`, and `isAgentBranch` indicators, latest remote commits, latest release, and per-repository transition log, with copyable SHAs/URLs and zero external navigation). When a newer repository error or degraded host state (`authMissing`, `unreachable`, `degraded`) supersedes older probe, fetch, or forge payloads, the Remote tab attenuates green success badges and marks preserved sections as `cached` with a failure-reason tooltip. When the files are absent, invalid, or target a different root, the readers return `None` silently and the interface remains unchanged.

### Refresh

`⌘R` or the title-bar button performs an explicit root analysis. The FSEvents watcher also updates affected repositories; every update triggers a brief row flash of 1.2 s, disabled under `prefers-reduced-motion`.

### Settings

`⌘,` opens preferences:

- theme **System / Light / Dark** (System follows macOS live);
- activity threshold;
- **preferred editor** (**Auto** or explicit Antigravity / Cursor / Zed / Visual Studio Code, detected read-only in `/Applications` and `~/Applications`);
- **command palette playbook target** (**Tern / omp**, **Copy prompt**, or **Terminal**);
- menu-bar / system-tray switch;
- **background monitoring** toggles: **Live file watcher** (`watchWorkspace`, default `true`; turning it off stops the OS watcher and shows a muted `Paused` status dot in the title bar for manual refresh) and **Local agent detection** (`detectLocalAgents`, default `true`; turning it off clears cached sessions and skips periodic process queries);
- root (`Choose…` / `Clear`);
- scan **excluded folders** (including one-click exclusion of unversioned top-level folders detected in the root);
- **repository groups** entry opening `GroupManagerDialog`;
- **pinned repository** count.

Repository groups are shared across the Desktop UI, CLI, and MCP: `repoGroups` in `settings.json` holds objects with `id`, `name`, `root`, `repos`, and optional `note`. In the Desktop app, groups can be created, edited, reordered (including one-click *Include linked submodules*), switched from the title bar or `⌘K`, toggled from the Inspector, and targeted with group-scoped *Align* playbooks; CLI/MCP `overview`, `report`, `agents`, and `groups` read the same definitions. Limits are 50 groups, 100 repository paths per group, `id` 1–64 characters (`[a-z0-9][a-z0-9_-]*`), unique `name` up to 80 characters per root, optional `note` up to 240 characters, and an absolute `root` up to 4096 characters; several groups may share a root, configured repository paths always use `/` separators, and an empty `repos` list has no members. A group whose `root` is unreachable stays in `settings.json` and is never removed or rewritten, so it reappears when the volume mounts; if the workspace root itself is unavailable, the query reports a warning instead of dropping groups. The read-only query path never prunes or truncates the stored list. Group references passed to the CLI/MCP are validated on the raw value: at most 128 Unicode characters, no control characters anywhere, and non-empty after trimming. Listing groups reads settings only, runs no Git, and returns native absolute roots.

Exclusions are edited one per line — a bare name recognized anywhere, or a relative path under the root, with Unicode accepted — and saved only on explicit action. Failure keeps the draft; success relaunches the Rust scan and fetches the authoritative snapshot. Settings writes are serialized by the frontend: an accepted patch is neither lost nor reclassified as failed because another write started, and an accepted snapshot remains authoritative for the root, including `null`. A change to exclusions triggers an authoritative scan; the frontend also fetches the revision-ordered snapshot rather than relying only on event order. Exclusion-save errors are attached to that attempt, and the previous banner is cleared after success.

Pin order is priority order, capped at 100 stable 20-hex identifiers.

### Command palette

`⌘K` opens a Radix Dialog without closing the inspector. It targets the explicit identifier supplied by ⚡ on a row or in the inspector, otherwise the inspected repository, otherwise the cursor. On open (empty query), items are ordered as **Playbooks → Workspace → Actions → Repositories** so commands for the active target and global workspace hygiene playbooks are immediately accessible (workspace playbooks stay available whenever a root is selected, even with zero Git repositories). Search filters commands and repositories (by name, relative path, or branch); when a non-empty query matches repositories, only those repositories are offered so actions for a previous target cannot fire accidentally. Standard `↑`/`↓` and `Enter` open a repository in the inspector or run an action; `Home`/`End`, modified arrows, modified `Enter`, and IME compositions remain with the text field. `⌘↵` targets the active repository without closing the palette. The pin label actually displayed (`Pin repository`/`Unpin repository`) is searched with accent normalization.

Seven repository playbooks (with **Migrate master to main** first when the repository still uses `master`, plus **Create isolated worktree** and **Clean up stale branches**) and two workspace-scoped playbooks (**Align workspace** with bounded alignment signals, and **Initialize standardized repo** listing unversioned top-level folders) execute through the configured **playbook target**: launching `omp` in Tern, copying a structured Markdown prompt + escaped local context to the clipboard for any agent, or opening Terminal in the repository or workspace root with the prompt copied. Local utilities copy a Markdown context (name, path, branch, upstream, status, `AGENTS.md or CLAUDE.md` hygiene, no diff or secrets), pin, or open Editor/Finder/Terminal. A launch in progress is protected by a synchronous guard shared by mouse and `Enter`; feedback remains attached to the opening that launched it; launch errors stay in the palette; `Escape` closes only the palette. Focus returns to the real trigger (⚡, row, or inspector) or to search if that trigger was unmounted.

### Editor, Finder, and Terminal

Actions open a repository or worktree path with native IPC commands (`open_in_editor`, `open_in_finder`, `open_in_terminal`). The engine verifies that the canonical path remains inside the configured root before any opening, and `open_in_editor` only resolves binaries or bundles from the fixed supported editor catalog (`Antigravity`, `Cursor`, `Zed`, `Visual Studio Code`, `IntelliJ IDEA`). These remain external hand-offs: the application runs neither `fetch`, nor a write, nor worktree creation for you.

### macOS lifecycle

Closing the window hides it instead of quitting; the watcher and menu bar continue. Clicking the Dock icon (`RunEvent::Reopen`) shows the window again. `Cmd+Q` or **Quit** terminates cleanly. The menu-bar icon is optional and can be enabled without restarting; it shows a summary, active repositories, and actions to open the app, rescan, or quit. Its activity list and title count use the freshest observed or estimated timestamp and include a repository at an age less than or equal to the activity threshold, plus dirty repositories; this differs from the radar's selected-date, strictly-younger activity rule.

A click on a repository in the menu bar emits `observatory:select-repo`; the UI selects that repository even if the window was hidden.

### Keyboard shortcuts

- `⌘K`: command palette (repositories, omp playbooks, pins, Finder/Terminal, context copy).
- `/`: focus radar search.
- `↑` / `↓` or `j` / `k`: move the radar cursor; `Enter` opens the highlighted repository.
- `Escape`: close the palette if open; otherwise clear search, then close the inspector.
- `⌘R`: rescan; `⌘,`: preferences.
- `1`–`6`: switch **All / Active / Modified / Agents / Align / Conflicts**.
- Navigation keys and `1`–`6` are ignored while typing and inside the palette; `Escape` and `⌘` combinations remain active outside command entry.

## Observed Git activity and estimated local modification

Two sources remain separate and are never merged.

### Observed Git

- `firstObservedAt`: first reliable inspection, the repository's local baseline.
- `lastObservedAt`: last successful complete inspection. This is not a heartbeat: a fingerprint probe confirming an unchanged state does not advance it.
- `lastChangedAt`: instant when a different fingerprint was observed; `null` until a change has been seen since the baseline.
- `activity: null`: no reliable inspection (inaccessible repository, error, first inspection pending). The UI shows **activity unknown**, unless a usable local estimate is shown separately as estimated.

The first inspection establishes the baseline (`lastChangedAt: null`). A different fingerprint sets `lastChangedAt` to the **observation instant**, never to a commit or file date. An error records no change; recovery alone records none either. After a restart, a different state is dated at resume time, with no retroactive reconstruction.

### Estimated local modification

Each summary exposes `localModificationEstimate: { at, partial } | null`. It is computed on every complete inspection from only the paths currently in diff: index, working tree, conflicts, and untracked files.

- `null` for a clean repository, an error, deletions without a file, or no usable mtime.
- `partial` as soon as a path is excluded (symlink, directory, submodule, unreadable, rejected path, invalid date), the **1000 examined entries** cap is reached, or a future date is ignored.
- A rename is dated by the new path when it exists. A deleted file that is absent is not a partial exclusion.
- The estimate is **never** written into activity history. It is not a reliable Git date: copy, checkout, or another tool can distort mtime.

### Selected date, state dots, and sorting

The **selected date** used by filters, sorting, and the activity column is observed `lastChangedAt` when valid, otherwise the local estimate for a repository without an error. Recent means age strictly below the threshold; no recent activity means age greater than or equal to it; unknown means no date. Date ordering puts the most recent selected date first regardless of source; on equal dates, inspected baselines precede absent activity, then sort by name.

The per-repository state dot follows a strict priority: **conflict/error**, then **live** (observed `lastChangedAt` less than 120,000 ms ago), then **dirty** (index/worktree/untracked), then **ahead/behind**, then **clean**. An estimated mtime never makes a repository live.

The GUI radar sorts tiers differently: **live** first, then **conflict/error**, then **dirty**, then **ahead/behind**, then **clean**; each tier sorts by descending selected date, inspected baseline before absent activity, and name. The headless `overview` sorts **conflict/error** first, then **live**, then **dirty**, then **ahead/behind**, then **clean**. A repository updated by FSEvents triggers a 1.2 s row flash, disabled under `prefers-reduced-motion`.

Filters are **All / Active / Modified / Agents / Align / Conflicts**. "Active" reuses the activity threshold and selected date; "Modified" requires local work or conflicts; "Agents" covers `isAgentBranch`, linked worktrees, repositories with multiple worktrees, and any live local agent session (`omp`, `claude`, `codex`, `opencode`, `aider`); "Align" only looks at `usesLegacyMaster`, `behindUpstream`, and `hasDetachedHead`; "Conflicts" covers conflicts and inspection errors. Pins respect every filter and search: they bypass no predicate, appear first among matching results in recorded priority, and do not mutate the settings list.

The underlying parent Git status uses `git status --ignore-submodules=all`: changes inside submodules are not counted in parent file counters. Submodules declared in `.gitmodules` are instead inspected separately during repository detail (`submodules.rs`, capped at 50) for `clean` / `dirty` / `drifted` / `uninitialized` state and white-label intra-workspace correlation by normalized remote URL; the `behindLinkedHead` JSON field is a strict local commit-inequality check (`effective != linked`, rendered as `≠ root HEAD` / `differs from root HEAD`) rather than a remote ancestry claim. `canFastForward` is a hint computed from that local state, not a merge guarantee; neither the app nor the palette performs a merge.

### Persistence

The native app writes into its OS data folder:

- **macOS:** `~/Library/Application Support/dev.durlecode.repo-observatory/`
- **Windows:** `%APPDATA%\dev.durlecode.repo-observatory\`

- `activity.json`: observed history, bounded to 500 repositories and 512 KiB, permissions `0600`, atomic write via a temporary file then rename. Each record carries `fingerprintVersion` (defaulting to `1` for legacy v0.9.x records) so formula upgrades re-anchor fingerprints silently per repository (safe across multi-root workspaces) without rewriting `lastChangedAt`.
- `settings.json`: root, `recentRoots` (MRU, capped at 5), `radarSort`, `preferredEditor`, `playbookTarget`, menu-bar icon, activity threshold, theme, `watchWorkspace`, `detectLocalAgents`, excluded folders, `repoGroups`, and pinned identifiers, permissions `0600`.
- `remote-snapshot.json` & `remote-events.json` *(optional, read-only inputs)*: never written or executed by Repo Observatory; read offline with 8 MiB and 1 MiB (max 200 events) bounds when `schemaVersion === 1` and `root` matches the active workspace, watched non-recursively in the data folder for atomic local updates.

The first-run default root is `$HOME/Projects` when that folder exists; an explicit stored root, including an explicitly empty one, always wins. The old Next.js state `.repo-observatory/` is no longer read or written and can remain on disk without effect.

## Optional Tern and omp playbooks

Tern and omp are **external tools**, not application dependencies. Without a resolvable `tern` binary in `PATH`, the radar remains fully functional: the palette shows "Tern unavailable", still allows attempts, and returns the clear native error; no fake session state is displayed. A restarted daemon can be retried without restarting the application.

- `get_active_agents` returns `{ ternAvailable, sessions, unversionedSessions }`. Each session carries `harness: "omp" | "claude" | "codex" | "opencode" | "aider"`, `source: "tern" | "process"`, optional `blockId` (Tern) or `pid` (process), `tabName`, `title`, and `state: "working" | "idle" | "unknown"`.
- `focus_agent_session({ blockId })` focuses an existing Tern block (in a repository or unversioned top-level folder). An error is displayed in the UI without opening or closing the inspector.
- `launch_agent_playbook({ repositoryId?, playbook, harness?: "omp", customPrompt? })` asks Tern to launch an omp playbook in the target repository (for repository-scoped playbooks) or the active workspace root (for workspace-scoped playbooks, injecting a bounded local summary).
- The `observatory:agents-updated` event carries the same payload as `get_active_agents`. The subscription is installed **before** the initial read; a newer event is never overwritten by a late response.
- Repository playbooks: `free_session`, `realign_branches`, `migrate_master_to_main`, `audit_changes`, `prepare_commit_mr`, `create_worktree`, `clean_stale_branches`.
- Workspace playbooks: `align_workspace`, `init_standardized_repo`.

The application reads **no** session content, transcript, session file, or agent history. It inspects only the presence of live omp blocks through Tern and does not persist that state. Git actions actually executed in an omp session belong to that external tool and its own authorization model; Repo Observatory itself performs no Git write, no `fetch`, and no worktree creation.

## Native CLI

The Rust engine is also available **without a graphical interface** through `repo-observatory-cli`. The binary starts neither Tauri nor AppKit, opens no port, and performs no network request. It runs no Git write command and never modifies `settings.json` or `activity.json`.

### Build and launcher

```bash
pnpm build:cli
# equivalent
cargo build --release --manifest-path src-tauri/Cargo.toml --bin repo-observatory-cli
```

The binary is produced at `src-tauri/target/release/repo-observatory-cli`. The POSIX wrapper `./bin/repo-observatory-cli` (mode 0755) resolves, in order:

1. an executable file named by `REPO_OBSERVATORY_CLI_BIN`; a value without a slash is treated as a file relative to the current directory (prefixed with `./`), not searched in `PATH`;
2. `<repository>/src-tauri/target/release/repo-observatory-cli`.

An invalid or unset override falls back to the repository release binary. If neither exists, the wrapper writes an English invitation to run `pnpm build:cli` or set `REPO_OBSERVATORY_CLI_BIN` to stderr and exits non-zero. `pnpm tauri build` still produces the GUI application: `default-run = "repo-observatory"` and the `src/main.rs` binary are preserved.

### Commands

| Command | Options |
| --- | --- |
| `overview` | `--root DIR`, `--data-dir DIR`, `--filter all\|dirty\|align\|agents\|conflicts`, `--query TEXT`, `--group GROUP`, `--no-agents`, `--json` |
| `report` | `--root DIR`, `--data-dir DIR`, `--group GROUP`, `--no-agents`, `--json` |
| `repo <repository>` | `--root DIR`, `--data-dir DIR`, `--json` |
| `diff <repository>` | `--mode unstaged\|staged\|untracked\|compare`, `--file PATH`, `--ref REFERENCE`, `--root DIR`, `--data-dir DIR`, `--json` |
| `agents` | `--root DIR`, `--data-dir DIR`, `--group GROUP`, `--json` |
| `groups` | `--root DIR`, `--data-dir DIR`, `--json` |
| `mcp` | `--data-dir DIR` |

- `-h`/`--help` prints help (global or per subcommand); `-V`/`--version` prints the version.
- Options are strict per subcommand: any extra option or positional argument prints a message on **stderr**, a short help, and exit code `2`. A runtime error returns `1`.
- `--mode compare` requires `--ref`; `--ref` is rejected with any other mode.
- `--group` restricts `overview`, `report`, and `agents` to a group from `settings.json`. The raw value is limited to 128 Unicode characters and any control character rejects it before trimming; the trimmed value must be non-empty, and it resolves by ID or unique name. An unknown group fails with a sanitized error that never echoes the supplied value.
- `groups` lists the raw configured groups for the active root (`id`, `name`, `root`, ordered `repos`, optional `note`) plus load warnings. It reads settings only, runs no Git, and works offline. It does not classify members: `configuredRepos`, `missingRepos`, `excludedRepos`, and shared-submodule consistency exist only on the `group` scope returned by a `--group`-scoped `overview`, `report`, or `agents` call. Root values use the platform's native path form.
- In human output, `diff` writes the raw patch to **stdout** and `[Binary diff omitted]` / `[Diff truncated]` notices to **stderr**, without altering the patch. `--json` returns `{ patch, binary, truncated }`.

Examples:

```bash
./bin/repo-observatory-cli groups --json
./bin/repo-observatory-cli report --group core --json
./bin/repo-observatory-cli report --json
./bin/repo-observatory-cli overview --filter dirty --group core --no-agents
./bin/repo-observatory-cli diff my-repo --mode compare --ref origin/main --json
./bin/repo-observatory-cli mcp
```

## MCP stdio server

A generic client configuration uses an **absolute path** to the wrapper and `mcp` as its argument:

```json
{
  "mcpServers": {
    "repo-observatory": {
      "command": "/path/to/repo-observatory/bin/repo-observatory-cli",
      "args": ["mcp"]
    }
  }
}
```

Claude Code, OpenCode, omp, Cursor, and Codex can all launch a stdio server with that command; configuration file names, scopes, and field names vary by client and version.

In `mcp` mode, **stdout is reserved** for one JSON-RPC 2.0 response per line; all diagnostics go to stderr. The server:

- accepts `initialize`, `notifications/initialized`, `ping`, `tools/list`, and `tools/call`;
- supports versions `2025-03-26`, `2025-06-18`, and `2025-11-25`; an absent or unrecognized version falls back to `2025-03-26`;
- accepts non-empty JSON-RPC **batches**, including under the March 2025 specification and before `initialize`; valid notifications are omitted from the array, and a batch containing only notifications produces no line;
- never responds to a valid notification and preserves a valid `id` (string or number) in responses and errors;
- bounds each line to **1 MiB** with `fill_buf`/`consume`, rejects an overlong line with `JSON-RPC line too long (maximum 1 MiB)`, then resynchronizes on the next one, and accepts EOF without a final newline as well as CRLF;
- returns `-32700` (invalid JSON), `-32600` (invalid request), `-32601` (unknown method), and `-32602` (invalid tool or parameters);
- does not block `tools/list` when the client omits the `initialized` notification.

### Tools

| Tool | Parameters | Result |
| --- | --- | --- |
| `observatory_overview` | `root?`, `filter?`, `query?`, `group?`, `includeAgents?` | Filtered, sorted overview, optionally scoped to a configured group |
| `observatory_alignment_report` | `root?`, `group?`, `includeAgents?` | Alignment/hygiene counts (including `mergedBranches`, `goneBranches`, `dirtySubmodules`, `driftedSubmodules`, `uninitializedSubmodules`, `outsideRootWorktrees`, `prunableWorktrees`), prioritized lists (including `staleBranches`, `submoduleIssues`), and unversioned folders, optionally scoped to a configured group |
| `observatory_repo_detail` | `repository` required, `root?` | Summary, files, local branches (`branches`, `branchesBaseRef`, `branchesTruncated`), submodules (`submodules`, `submodulesTruncated` with intra-workspace links), references, and bounded commit preview for a repository |
| `observatory_repo_diff` | `repository` required, `mode?`, `filePath?`, `compareRef?`, `root?` | `{ patch, binary, truncated }` |
| `observatory_active_agents` | `root?`, `group?` | Live local agents (Tern `omp` on macOS + read-only `libproc` / Win32 PEB / Linux `/proc` `claude`/`codex`/`opencode`/`aider`/`omp`) across repos and unversioned folders, optionally scoped to a configured group |
| `observatory_list_groups` | `root?` | Raw configured groups for the root (`id`, `name`, `root`, `repos`, `note`) plus load warnings; reads settings only and runs no Git |

`group` accepts a group ID or unique name from the `repoGroups` array in `settings.json`. The raw value is limited to 128 Unicode characters and any control character rejects it before trimming; the trimmed value must be non-empty. A scoped snapshot keeps its normal shape and adds `group` with the resolved `GroupScope`, including configured, missing, and excluded repositories and shared-submodule consistency. `observatory_list_groups` returns only the stored definitions and warnings, never that classification. Unknown groups produce `isError: true` with a fixed sanitized message that never echoes the supplied name. Groups whose root is unreachable remain stored and are never deleted or rewritten; a workspace whose stored root is unavailable reports a warning instead of dropping its groups.

Each tool declares `additionalProperties: false`, `required` fields where needed, string bounds, property descriptions, and enumerations in its `inputSchema`, with the exact annotations `readOnlyHint: true`, `destructiveHint: false`, `idempotentHint: true`, `openWorldHint: false`. Unknown arguments, `null`, wrong types, out-of-bounds values, out-of-enumeration values, and an unknown tool produce `-32602`. A successful call returns `content: [{ type: "text", text: <JSON> }]`, `structuredContent` with **the same object**, and `isError: false`. A business error (repository missing or ambiguous, invalid reference, impossible diff) returns `isError: true` with the engine's sanitized and bounded error message, without leaking raw arguments.

### Resolution, data, and read-only behavior

- **Root**: explicit `--root` (CLI) or `root` (MCP), otherwise the root from `settings.json`, otherwise no root. `--data-dir` replaces the default OS data folder (`~/Library/Application Support/dev.durlecode.repo-observatory` on macOS, `%APPDATA%\dev.durlecode.repo-observatory` on Windows, `$XDG_DATA_HOME/dev.durlecode.repo-observatory` or `~/.local/share/dev.durlecode.repo-observatory` on Linux).
- **Headless Cargo build**: `desktop` is enabled by default (`tauri`, `tauri-plugin-dialog`, `notify`, `app`, `tray`, `watcher`). Passing `--no-default-features --bin repo-observatory-cli` builds and tests the headless CLI and MCP server with zero GUI/WebKitGTK dependencies.
- **Repository**: stable identifier, then path relative to the root (including `./name` to force the first level), then exact name, then case-insensitive name when unique. An ambiguous name requires a relative path or the identifier.
- **Read-only**: every command or `tools/call` re-reads settings and, when relevant, activity history in read-only mode, then produces a **fresh snapshot**. It performs no write, no history expansion, and no creation of `settings.json`/`activity.json`; no data-file access occurs for `initialize`, `ping`, or `tools/list`.
- **Local scope**: the same discovery bounds (depth 12, 300 repositories), bounded concurrency, Git protections, no `fetch`, and no network. Tern remains optional: without it, sessions are empty. Diffs stay bounded and report binary/truncated payloads.

## IPC contract

Commands exposed to the frontend:

- `get_workspace`, `scan_workspace(root)`, `refresh_workspace`;
- `get_repository_detail(id)`;
- `get_repository_diff(id, mode, filePath?, compareRef?)`;
- `get_commit_graph(id, scope?, limit?, skip?)`, `get_commit_detail(id, hash)`, `get_commit_file_diff(id, hash, filePath)`;
- `get_stash_diff(id, index)` (bounded read-only `git stash show --patch --include-untracked` preview);
- `list_repository_directory(id, dirPath?)`, `read_repository_file(id, filePath)`;
- `get_settings`, `update_settings(patch)`;
- `open_in_finder(path)`, `open_in_terminal(path)`, `open_in_editor(path)`, `get_available_editors()`;
- `get_active_agents`, `focus_agent_session({ blockId })`, `launch_agent_playbook({ repositoryId, playbook, harness?, customPrompt? })`;
- `get_remote_snapshot` and `get_remote_events` (strictly offline reads from `remote-snapshot.json` and `remote-events.json`, returning `null` when absent or unusable);
- `get_watcher_status`, `get_active_agents`, `get_remote_snapshot`, and `get_remote_events` restore state that may precede event subscriptions;
- `get_demo_launch`, `report_demo_ready` (opt-in isolated demo/screenshot mode gated on `REPO_OBSERVATORY_DEMO_*`).

`update_settings` returns the complete settings and validates `excludedFolders`, `pinnedRepos`, and `repoGroups` in Rust. The frontend serializes settings writes: an accepted patch is neither lost nor reclassified as failed because another write starts, and an accepted snapshot remains authoritative for the root (including `null`). An exclusion change starts an authoritative scan; the frontend also fetches the revision-ordered snapshot so it does not depend only on event order. An exclusion-save error is attached to that attempt, and the previous banner is cleared after success. `scan_workspace` and `refresh_workspace` return a complete `WorkspaceSnapshot`. A `null` root is cleared through `update_settings`; a textual root goes through `scan_workspace`. IPC rejections are safe strings for the user.

Events:

- `observatory:workspace-updated` → `WorkspaceSnapshot`;
- `observatory:repo-updated` → `{ repository, reason: "fsevents" }`;
- `observatory:watcher-status` → `{ active, watchingRoot, lastEventAt, error }` (throttled to at most one emission every 2 s during active bursts unless state or error changes);
- `observatory:select-repo` → `{ id }`;
- `observatory:agents-updated` → `{ ternAvailable, sessions: ActiveAgentSession[], unversionedSessions: UnversionedAgentSession[] }`;
- `observatory:remote-snapshot-updated` → `RemoteSnapshot | null`;
- `observatory:remote-events-updated` → `RemoteEventsLog | null`;
- `observatory:window-active` → `boolean` (pauses GPU-composited pulse animations and the periodic relative-clock timer while the desktop window is minimized or hidden).

Every `WorkspaceSnapshot` carries a `revision: number` that is **strictly increasing** on every complete scan, root clear, or affected-repository update. The frontend accepts only a strictly greater revision for **all** sources: the initial snapshot, `scan_workspace`/`refresh_workspace` responses, `update_settings({ root: null })` followed by `get_workspace`, and events. A slow or duplicated response can therefore neither roll state back nor deselect a repository.

An `observatory:repo-updated` event never modifies the repository list: the authoritative snapshot that follows carries updated counters. In `useRepositoryInspector`, it only coalesces reloading of the **affected selected detail** through a single-flight coalescer (`detailInFlightRef` / `detailReloadQueuedRef`) so a burst of watcher events never drops the trailing edit or spawns overlapping refreshes. A partial watcher snapshot preserves `scannedAt` and `root` and does not reload the selected detail unless the selected repository's own live-refresh signature actually changed (`computeLiveRefreshSignature`); a complete scan or root change (`scannedAt`/`root` different) reloads normally. Background diff reloads stay **stale-while-revalidate** (keeping the previous patch and scroll position mounted without flashing a skeleton) and are skipped when the `Files` tab is inactive (`setFilesTabActive`) or the viewed file's `FileChange` signature has not changed. Detail and diff requests also carry a generation identifier, and selecting an invalid file immediately invalidates the old patch. Major layout panes (`TitleBar`, `FilterRail`, `RepoRadarList`, `RepositoryView` + its header/files/collapsible sub-components, `DiffViewer`, `TreeViewer`, `CommitGraphView`, `BranchList`, `RemotePanel`) are wrapped in `React.memo` with stabilized props so edits in an unrelated repository do not re-render the active inspector or tree. Effects and timers are cleaned up on unmount.

The interface subscribes to all events **before** loading the initial snapshot, then queries `get_watcher_status`, `get_active_agents`, `get_remote_snapshot`, and `get_remote_events`. A late initial response never replaces a newer event.

## Security and scope

- **Read-only**: no `fetch`, `pull`, `checkout`, `commit`, `push`, or index mutation. Git is launched with a fixed argv, without a shell, with `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `GIT_PAGER=cat`, neutralized global/system configuration (`core.excludesFile=/dev/null`, with only allowlisted scalar working-tree defaults — `core.autocrlf`, `core.eol`, `core.longpaths` — read once with `--no-includes` and forwarded as fallbacks when not locally overridden in `.git/config` or `config.worktree`), `LC_ALL=C`, `--no-pager --literal-pathspecs`, `core.fsmonitor=false`, `core.quotePath=false`, `core.hooksPath=/dev/null`, explicit `GIT_WORK_TREE` and `GIT_CEILING_DIRECTORIES`, a 5 s timeout (10 s on Windows, 8 s for diffs), and an output cap.
- Inherited `GIT_*` variables are removed from Git process environments.
- Repository identifiers are validated against repositories actually discovered. For Git inspection and diff commands, `validate_repository_metadata_checked` re-validates `.git` metadata on `spawn_blocking` and explicitly distinguishes structural safety failures (`OutsideRoot`, invalid config/shared index) from non-fatal discovery cap hits (`LimitExceeded`) so large valid repositories are never misreported as security errors. `TreeViewer` directory listing and file reads use a lightweight root-containment lookup (`lookup_repository_path`) rather than re-running full `.git` metadata scans on every folder expansion, while preserving fail-closed path/symlink checks and the secret-file veil (`SimpleGitIgnore` applies conservative wildcard negation so an ambiguous `!` rule never un-hides a sensitive match).
- Diff inspection uses targeted `git ls-files` fast paths (`--unmerged` / `--others --exclude-standard`) for conflict and untracked checks instead of re-running a full `git status --untracked-files=all` on every file click, and repository detail inspects `.gitmodules` once per call (reusing the same pass for both summary hygiene and submodule rows).
- `.git` markers must resolve inside the root. Symlinks are not followed by the scan.
- Repository `include`/`includeIf` directives and `diff.orderFile` are blocked/neutralized; shared-index `sharedindex.*` layouts are rejected case-insensitively.
- `git status --untracked-files=all` is preceded by a bounded working-tree precheck for nested `.git` markers: depth 64, 8,192 directories, 65,536 entries, and 100 nested markers.
- The scan is bounded: depth 12, 300 repositories, 800 visited directories, 500 entries per directory, with dependency and artifact folders ignored (`node_modules`, `target`, `.next`, `dist`, `build`, `.venv`, `.pnpm-store`, `.git` children). Tokio concurrency is bounded to 6 on Unix and 4 on Windows, and `activity.json` observations are batched to one atomic flush per scan or watcher batch.
- The native watcher (FSEvents on macOS, `ReadDirectoryChangesW` on Windows) runs a decoupled non-blocking debounce loop so live `notify` events keep draining while a previous batch is still being inspected. It filters caches and artifacts, ignores `.git/objects/pack` bursts (plus metadata-only modify events on Windows), coalesces events (~350 ms on Unix, 750 ms on Windows), reinspects only affected repositories (routing modify events on already-known `.git` folders to their owners), triggers rediscovery on `.git` add/remove or overflow/rescan bursts, and enforces an anti-loop rescan cooldown (5 s on Unix, 30 s on Windows) backed by a deferred single-shot `pending_rescan` timer plus immediate routing of any already-captured paths so cooldown hits never silently drop edits.
- Finder/Terminal/Editor openings verify that the path is inside the configured root and reject sensitive/veiled paths when hidden by default in the file viewer.
- **No network call** is made by the application. No HTTP port is opened. Remote intelligence is strictly read-only from optional local files (`remote-snapshot.json`, `remote-events.json`) produced out-of-band by the companion CLI.
- **No Git write by the application**: no `fetch`, no worktree creation, no sync button. Terminal opens an external shell; any Git operation typed there remains the user's responsibility.
- **Tern is optional**: the application reads no session file, transcript, or omp history. It calls `tern inspect`/focus/launch and local process tables to display only live session metadata. Scan exclusions, pins (capped at 100), and repository groups are validated in Rust.

## Known limitations

- **Activity is not retroactive**: only changes detected during a watcher session or an explicit inspection are dated. A change before the first inspection or during shutdown is dated at resume, with no historical reconstruction.
- **Activity is unattributed**: it can include index or Git metadata changes triggered outside the app; it identifies no author, commit, or completed work.
- **Local estimate**: mtime of currently diffed files, recomputed on every inspection and never persisted as activity. Copy, checkout, or another tool can distort it. A filesystem race is possible between `git status` and `lstat` for the same UID.
- **Bounded persistence**: 500 repositories and 512 KiB for `activity.json`. Beyond that, the least recently inspected entries are pruned with a warning. Concurrent writes between two GUI instances are unsupported; one desktop instance per data directory is expected (the headless CLI/MCP server is strictly read-only and may run concurrently).
- **Bounded, non-exhaustive scan and Git metadata caps**: repositories deeper than the scan limits or beyond the caps are not listed, and `.git/objects`, `.git/refs`, `.git/logs`, or huge working-tree prechecks have explicit caps; every reached cap produces a warning without fabricating zero counts.
- **Strict `core.excludesFile=/dev/null` isolation**: by design, global Git ignore files (such as `~/.gitignore_global`) are not loaded so untrusted global config cannot influence Git execution. Files ignored only globally (e.g. `.DS_Store`, editor swap files) may therefore appear as untracked unless also listed in the repository's `.gitignore` or `.git/info/exclude`.
- **Noisy build-directory filter (`NOISY_NAMES`)**: the watcher ignores high-churn build/dependency folders (`node_modules`, `target`, `dist`, `build`, `.next`, `.venv`, `.pnpm-store`) to stay responsive. If a repository deliberately tracks files inside a directory bearing one of those names, live edits inside it require a manual refresh or a change outside the ignored folder.
- **Local TOCTOU window**: another local process with the same UID can change `.git` markers or symlinks between the working-tree precheck and Git execution. No atomicity is guaranteed without a system lock.
- **No `git fetch`**: ahead/behind and "last fetch" reflect local state and may be stale unless refreshed out-of-band (or observed via the optional `repo-observatory-remote` snapshot).
- **Status and submodules**: `git status --ignore-submodules=all` ignores changes inside submodules for the parent's working-tree status, so an edit strictly inside a submodule does not change the parent's working-tree fingerprint (the submodule's own dirty/drifted state is tracked via submodule inspection, and submodules are not opened as standalone top-level repositories). `canFastForward` is only a local hint, never authorization or a merge guarantee; the palette performs no merge.
- **Diffs**: comparison uses `ref...HEAD`; untracked files are not included. For a conflict, only the "working copy vs. ours (`--ours`)" diff is provided. Large patches are truncated and reported; a truncated patch with no usable file is never presented as "no difference".
- **Worktrees**: bare repositories are not listed as distinct repositories; worktree entries are informational.
- **Tern and live agents**: Tern inspection depends on an external `tern` binary and `omp`. Without them, Tern sessions are absent and playbooks fail with a native message; the app simulates neither success nor a session. Only metadata of live agent processes/blocks is read, never their transcripts or content.
- **Watcher**: depends on FSEvents (macOS) / `ReadDirectoryChangesW` (Windows) and native debounce. A repository added deeper than the discovery limits will not appear; the window may be hidden, but the app must run to observe.
- **Platform validation envelope**: `minimumSystemVersion` is `13.3` on macOS, while day-to-day validation runs on current Apple Silicon macOS and automated CI covers macOS Apple Silicon, Windows x64, and Linux x64/arm64 builds and tests; automated end-to-end WKWebView / FSEvents integration tests on macOS 13.3 itself are not part of CI.
- **No signed package**: the build is not Apple-notarized or signed with a Developer ID. Gatekeeper may warn on first launch.

## Verification

Acceptance commands:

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
cargo check --manifest-path src-tauri/Cargo.toml --no-default-features --bin repo-observatory-cli
```

`test:activity` contains no TypeScript backend tests: the Rust engine covers filtered scan, fingerprints, activity and settings persistence, local estimate, diffs, commit graph/detail, tree inspection and veil rules, remote snapshot/events parsing, hygiene, watcher coalescing/routing, and the Tern/agent harness. Client tests cover deterministic helpers for diff parsing (`test:parser`), selection, thresholds, compact dates, deltas, filters, groups, hygiene, pins, live-refresh signatures, preferred agent sessions, playbooks, sorting, Markdown context (`test:activity`), and pure commit-graph lane layout (`test:graph`). `src-tauri/tests/cli_mcp.rs` additionally covers absence of writes and byte/mtime identity for `settings.json` and `activity.json` (absent, invalid, or present), real Git report counts/lists (legacy master, fast-forward behind, detached HEAD, agent branch/worktree, conflict, dirty, preflight error, `AGENTS.md`, fake Tern session), resolution by identifier/case-insensitive name/relative path/ambiguity/exclusion/`.`, all four diff modes, filters and search, and the real MCP stdio transport (`initialize`, notification without response, annotated schemas, successful calls, `-32700`/`-32600`/`-32601`/`-32602` errors, safe business error, unknown types, exact 1 MiB line and overflow, batches without pollution). No network build is required for fonts, which are served locally.

Native desktop rendering, dialogs, theme toggling, commit graph, and demo capture are verified manually and via demo-capture scripts on current macOS; automated WKWebView/FSEvents end-to-end checks on the minimum declared macOS 13.3 target remain manual.

## Generated and legacy artifacts

The repository may contain ignored leftovers from the previous Next.js implementation:

- `.repo-observatory/` — old application state. The current app never reads or writes it; it can remain on disk or be deleted.
- `.next/` and `out/` — old Next.js build output. They are inert and ignored by the current build.

Current generated directories are `dist/` (Vite output), `src-tauri/target/` (Cargo output), and `src-tauri/gen/` (Tauri schemas). They are build products, not source, and are ignored by Git. The persistent user data lives outside the checkout in `~/Library/Application Support/dev.durlecode.repo-observatory/`.

## Demo workspace

`scripts/create-demo-workspace.sh` creates a disposable fixture at `/private/tmp/repo-observatory-demo` (the macOS canonical path behind `/tmp/...`) with local remotes in the sibling `/private/tmp/repo-observatory-demo-remotes`. It is intended for screenshots, the README report sample, and manual exploration.

The target's parent must already exist. Both the target and its sibling remotes directory are guarded: `--force` only replaces a non-empty directory that the script recognizes as its own generated demo workspace, and it refuses an unrelated non-empty directory. The fixture contains no personal project paths, and screenshots should use the demo root. See [README.md](../README.md) for the command.
