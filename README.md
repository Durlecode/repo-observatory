# Repo Observatory

**A native, read-only radar for the Git repositories inside one bounded project root.**

[![CI](https://github.com/Durlecode/repo-observatory/actions/workflows/ci.yml/badge.svg)](https://github.com/Durlecode/repo-observatory/actions/workflows/ci.yml)
![macOS Apple Silicon](https://img.shields.io/badge/macOS-Apple%20Silicon-black)
![Windows x64](https://img.shields.io/badge/Windows-x64-0078D6)
![Linux CLI & MCP](https://img.shields.io/badge/Linux-CLI%20%26%20MCP-E95420)
![Tauri v2 + Rust](https://img.shields.io/badge/Tauri%20v2%20%2B%20Rust-24C8DB)
![Read-Only & Offline](https://img.shields.io/badge/Read--Only%20%26%20Offline-2f855a)
![MCP Ready](https://img.shields.io/badge/MCP-Ready-6b46c1)
![MIT License](https://img.shields.io/badge/MIT-License-blue)

![Repo Observatory radar view showing conflicts, agent branches, linked worktrees, stale branches, submodules, and unversioned folders](docs/assets/hero-radar-dark.png)

## Why Repo Observatory

- **Multi-repo and AI-agent drift are hard to see.** One root can contain dozens of repositories, `agent/*` branches, linked worktrees, stale `master` branches, missing `AGENTS.md` files, and work that is behind its upstream. Repo Observatory puts those signals in one ordered radar instead of making you open each repository.
- **Read-only and offline by construction.** The runtime performs no network requests, opens no HTTP port, and issues no Git write command. It never runs `fetch`, `pull`, `checkout`, `commit`, `push`, or creates a worktree.
- **One shared Rust engine.** The desktop app, `repo-observatory-cli`, and the MCP stdio server use the same bounded discovery, Git inspection, hygiene, and diff code. The radar and an AI coding agent see the same read-only snapshot.

## Highlights

- **Live Native Radar (macOS & Windows)** — a stable four-column grid with state dots, nested-path disambiguation, branch, counters, compact dates, pins, `Priority / Recent / Name` sorting, recent roots switcher, keyboard navigation, and targeted refreshes via FSEvents (macOS) or `ReadDirectoryChangesW` (Windows) when repositories change on disk.
- **Universal Multi-Agent & Hygiene Signals** — detects live `claude`, `codex`, `opencode`, `aider`, and `omp` processes read-only via macOS `libproc`, Windows Win32/PEB, or Linux `/proc` (no shell, no transcript reads, no environment reads), with optional Tern priority on macOS for rich `omp` states and click-to-focus. Flags legacy `master`, behind upstream, detached HEAD, fast-forward hint, `AGENTS.md`/`CLAUDE.md`, `agent/*` branches, linked/outside-root/prunable worktrees, submodule status (`clean`/`dirty`/`drifted`/`uninitialized`), and unversioned top-level folders (highlighting live agent work outside Git, with one-click exclusion).
- **Diff, Tree, Commit Graph, Branch & Submodule Inspector** — unstaged, staged, untracked, and `ref...HEAD` comparison modes with unified or side-by-side Git line numbers, a lazy read-only **Tree** explorer with offline syntax highlighting (22 languages, zero `innerHTML`) and minimal Catppuccin-inspired file/folder glyphs, a lazy zero-dependency SVG **Commits** swimlane graph (`All refs` / `Current`, bounded pagination up to 400 commits, collapsed `main · origin` pills, passive optional PR/CI badges, quick filter, and click-to-inspect commit details + per-file `DiffViewer`), a read-only **Branches** tab surfacing local branches with factual `merged` and `upstream gone` signals (no `fetch`, no deletion), a read-only **Submodules** section (clean/dirty/drifted/uninitialized + white-label intra-workspace link to shared root repositories), **Worktrees** with `outside root` / `prunable` hygiene badges, one-click **Copy name** / **Copy path** / **Copy branch**, and auto-detected **Open in Editor** (Antigravity, Cursor, Zed, VS Code, IntelliJ IDEA) plus Finder/Explorer and Terminal hand-offs.
- **Repository Groups & Release Ordering** — organize related repositories per workspace root into ordered groups with release notes, instant radar scoping, branch-drift indicators (`2 branches`), and group-scoped CLI/MCP reports and alignment playbooks.
- **⌘K / Ctrl+K Playbooks & Configurable Targets** — repository playbooks (including *Create isolated worktree* and *Clean up stale branches*) and global workspace hygiene playbooks (*Align workspace*, *Initialize standardized repo*) executed via your chosen Settings target: **Tern / omp** (macOS default), **Copy prompt** (Windows default, universal Markdown brief + escaped context), or **Terminal**.
- **Standalone, any Git folder** — choose any local project root. No hosted account, no index service, no background daemon, and no repository layout convention beyond ordinary Git.

| Submodules & Branches inspector (Light mode) | Diff inspector (Light mode) |
| --- | --- |
| ![Submodules white-label root link and local Branches tab in Light mode](docs/assets/inspector-submodules-branches-light.png) | ![Conflict diff inspector in Light mode](docs/assets/inspector-diff-light.png) |

| Tree explorer & offline syntax highlighting (Dark mode) | Scoped repository groups & branch drift (Dark mode) |
| --- | --- |
| ![Read-only Tree explorer with offline TypeScript syntax highlighting in Dark mode](docs/assets/inspector-tree-dark.png) | ![Scoped Core Platform repository group with release order note and branch drift badge in Dark mode](docs/assets/radar-group-dark.png) |

| Read-only Commit Graph & passive PR/CI badges (Dark mode) | Command palette ⌘K & playbooks (Dark mode) |
| --- | --- |
| ![Interactive read-only SVG commit graph with agent branch rail transition, merged main · origin pills, tags, and passive PR/CI badges in Dark mode](docs/assets/inspector-commits-dark.png) | ![Command palette ⌘K with context-aware playbooks in Dark mode](docs/assets/command-palette-dark.png) |

## Optional remote visibility (strictly decoupled)

Repo Observatory never makes network calls, never runs `git fetch`, and never invokes external remote binaries. If you also want live remote drift, MR/PR status, or CI visibility without compromising that offline boundary, you have two decoupled paths:

1. **Use the official companion — [repo-observatory-remote](https://github.com/Durlecode/repo-observatory-remote):** a separate, MIT-licensed Rust CLI & MCP stdio server (macOS, Windows, Linux) that performs zero-write `git ls-remote` drift probes (including `.gitmodules` remote submodule tracking), opt-in targeted `fetch --drifted`, and read-only GitLab/GitHub forge sync (open MR/PRs with `current` / `agent` branch flags, review state, conflicts, unresolved discussions, default-branch CI + failed jobs, latest remote commits, and latest release). It atomically writes local `remote-snapshot.json` and bounded `remote-events.json` transition logs (`schemaVersion: 1`, mode `0600`) inside Repo Observatory's application data folder. Repo Observatory watches those two local files completely offline — surfacing discrete Radar badges (`drift`, `sub · remote`, MR/PR count, `CI ✕`), an inspector **Remote** tab (including remote submodule drift, per-repo recent transitions, and explicit `cached` badges when an active auth or host error supersedes older data), and a filterable **Remote Transitions** dialog from the title bar and `⌘K` palette:

   ```bash
   # macOS (Homebrew)
   brew install durlecode/tap/repo-observatory-remote

   # Windows (Scoop)
   scoop install durlecode/repo-observatory-remote
   ```

| Remote inspector, submodules & MR/PR threads (Dark mode) | Offline Remote Transitions journal (Dark mode) |
| --- | --- |
| ![Remote inspector showing remote submodule drift, default-branch CI, and open merge requests with current/agent branch and unresolved thread badges](docs/assets/inspector-remote-dark.png) | ![Offline Remote Transitions dialog filtering severity and time windows with resolved-event dimming](docs/assets/remote-changes-dark.png) |

2. **Bring your own fetch workflow:** keep using manual `git fetch`, IDE auto-fetch, a cron/LaunchAgent, or your own scripts. Repo Observatory's native file watcher automatically picks up updated local tracking refs and `FETCH_HEAD` on disk (while ignoring stat-cache-only `.git/index` refreshes from external `git status` calls so clean repositories stay quiet in **Active**).

When `remote-snapshot.json` and `remote-events.json` are absent, Repo Observatory remains 100 % local and unchanged.

## CLI & MCP

The headless binary is the same read-only engine without Tauri or AppKit:

```bash
./bin/repo-observatory-cli report --root /private/tmp/repo-observatory-demo --no-agents
./bin/repo-observatory-cli groups --json
./bin/repo-observatory-cli report --group core --json
```

A realistic excerpt from the seeded demo workspace (11 entries: ten repositories including a shared white-label submodule root plus one linked worktree). The report highlights findings; use `overview` to list all 11 entries. Counts overlap, so they do not sum to 11:

```text
# Alignment report

- Root: /private/tmp/repo-observatory-demo
- Scanned: 2026-12-07T20:59:48.000Z
- Repositories: 11
- Active agents: not queried

## Counts

- Conflicts or errors: 1
- Legacy master: 1
- Behind upstream: 1
- Local fast-forward possible: 1
- Detached HEAD: 1
- Agent branches: 2
- Linked worktrees: 1
- Modified repositories: 4
- Missing AGENTS.md: 8
- Active omp sessions: 0
- Merged local branches: 1
- Upstream gone branches: 1
```

Register the stdio server with an absolute path and `mcp` as the only argument:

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

On Windows (portable ZIP or installed CLI), point directly to `repo-observatory-cli.exe` — it shares the same `%APPDATA%\dev.durlecode.repo-observatory\` settings and root as the desktop app:

```json
{
  "mcpServers": {
    "repo-observatory": {
      "command": "C:\\Tools\\RepoObservatory\\repo-observatory-cli.exe",
      "args": ["mcp"]
    }
  }
}
```

Claude Code (`.mcp.json` or `claude mcp add`), OpenCode (`opencode.json`), omp, Cursor (`.cursor/mcp.json`), and Codex (`~/.codex/config.toml`) all support stdio MCP servers. File locations, scopes, and field names vary by client and version; use the same absolute command and `mcp` argument shown above.

| Tool | Parameters | Result |
| --- | --- | --- |
| `observatory_overview` | `root?`, `filter?`, `query?`, `group?`, `includeAgents?` | Filtered, sorted workspace overview and non-Git top-level folders, optionally restricted to a configured group |
| `observatory_alignment_report` | `root?`, `group?`, `includeAgents?` | Counts, prioritized alignment/hygiene lists (including stale/merged branches, dirty/drifted/uninitialized submodules, and outside-root/prunable worktrees), and unversioned folders, optionally restricted to a configured group |
| `observatory_repo_detail` | `repository` required, `root?` | Repository summary, files, local branches, submodules (with white-label root links), references, and bounded commit preview |
| `observatory_repo_diff` | `repository` required, `mode?`, `filePath?`, `compareRef?`, `root?` | `{ patch, binary, truncated }` |
| `observatory_active_agents` | `root?`, `group?` | Live local agents (Tern `omp` on macOS + read-only `libproc` / Win32 PEB / Linux `/proc` `claude`/`codex`/`opencode`/`aider`/`omp`) across repos and unversioned folders, optionally restricted to a configured group |
| `observatory_list_groups` | `root?` | Raw configured repository groups for the root (`id`, `name`, `root`, `repos`, `note`) plus load warnings; reads settings only and runs no Git |

Repository groups are declared in `settings.json` as `repoGroups`, each with `id`, `name`, `root`, `repos` (ordered repository paths relative to that root, always with `/` separators; empty means no members), and an optional `note`. Settings cap this at 50 groups and 100 repository paths per group, with `id` 1–64 characters (`[a-z0-9][a-z0-9_-]*`), unique `name` up to 80 characters, optional `note` up to 240 characters, and an absolute `root`; several groups may share a root. `group` accepts an ID or unique name: the raw value is limited to 128 Unicode characters, any control character rejects it before trimming, and the trimmed value must be non-empty. An unknown group returns a fixed sanitized error that never echoes the submitted value. A scoped result keeps the normal shape and adds a `group` object with the resolved scope, including repositories that are configured but missing or excluded. The `groups` command and `observatory_list_groups` return only the stored definitions plus load warnings; they never classify members or compute shared-submodule consistency, which appear only in a group-scoped `overview`, `report`, or `agents` result. Root and group `root` values are absolute paths in the platform's native form. Groups whose root is unavailable remain stored without being deleted or rewritten, so they reappear when the volume mounts; read-only queries never prune them. If the configured workspace root itself is unavailable, the query reports a warning instead of dropping groups.

Every tool is read-only, reloads settings and activity only for a call, and returns a fresh snapshot. stdout carries one JSON-RPC 2.0 response per line; diagnostics go to stderr. No HTTP transport, no network, and no Git writes.

### Example prompts for your coding agent

Once connected, you can query your entire local workspace directly from chat without switching directories:

- **Workspace hygiene audit:** *"Run an alignment report across all my repos and prioritize what needs attention (conflicts, legacy `master`, behind upstream, detached HEAD, missing `AGENTS.md`)."*
- **Active work & agent branches:** *"Which repositories currently have uncommitted changes, open `agent/*` branches, or linked worktrees?"*
- **Cross-repo diff review:** *"Inspect the unstaged diff in `pulse-web` (or compare `ledger-core` against `origin/main`) and flag anything risky before I commit."*
- **Group audit:** *"List my repository groups, then run the alignment report and active agents for the `core` group only."*
- **Safe realignment plan:** *"List every repo still on `master` or behind `origin/main`, and propose a step-by-step cleanup plan without modifying anything until I approve."*

## Recommended agent conventions

Repo Observatory works on any ordinary Git folder with zero configuration. If you work with AI coding agents (Claude Code, OpenCode, Codex, Cursor, omp, etc.), adding these conventions to your global `AGENTS.md` or `CLAUDE.md` makes every radar signal light up automatically:

- **Use `agent/<topic>` branches** for substantial agent work instead of editing directly on `main` — lights up the `AGENT` badge and the **Agents** filter.
- **Keep concurrent worktrees as siblings** (`../<repo>-wt-<topic>`) — surfaces the `wt` badge and linked worktree inspector automatically.
- **Standardize on `main` + a root `AGENTS.md` (or `CLAUDE.md`)** and delete merged remote branches on merge — keeps the **Align** filter clean.
- **Connect the stdio MCP server** so your agent reads the exact same read-only snapshot as the radar before proposing commits, PRs, or cleanup plans.

```markdown
## Git & workspace conventions (Repo Observatory)
- Use `agent/<topic>` branches for substantial changes; never edit or push directly on `main`.
- Place parallel git worktrees in sibling directories (`../<repo>-wt-<topic>`).
- Initialize new repositories on `main` with a concise `AGENTS.md`.
- Query `repo-observatory` MCP (`observatory_alignment_report`, `observatory_overview`) before proposing cross-repo cleanup.
```

## Demo workspace

Create a disposable workspace at `/private/tmp/repo-observatory-demo`, with local remotes in the sibling `/private/tmp/repo-observatory-demo-remotes`:

```bash
scripts/create-demo-workspace.sh
```

The script is for screenshots, the README report sample, and manual exploration. It is isolated from real project folders by default. The target's parent must already exist. Both the target and its sibling remotes directory are guarded: `--force` only regenerates a non-empty directory that the script recognizes as its own generated demo workspace; it refuses an unrelated non-empty directory. Keep personal paths out of screenshots and prefer the demo root when recording the UI.

## Install (macOS, Windows & Linux)

### macOS — Homebrew (recommended)

```bash
# Tap and trust once (Homebrew 5 third-party tap trust)
brew tap durlecode/tap
brew trust durlecode/tap

# Desktop app + repo-observatory-cli linked in PATH
brew install --cask durlecode/tap/repo-observatory
xattr -cr "/Applications/Repo Observatory.app"

# Or headless CLI & MCP server only
brew install durlecode/tap/repo-observatory-cli
```

Upgrade later with `brew upgrade --cask durlecode/tap/repo-observatory && xattr -cr "/Applications/Repo Observatory.app"` (or `brew upgrade durlecode/tap/repo-observatory-cli`). See [Durlecode/homebrew-tap](https://github.com/Durlecode/homebrew-tap).

### Windows — Scoop (recommended)

```powershell
scoop bucket add durlecode https://github.com/Durlecode/scoop-bucket

# Desktop app + repo-observatory-cli shimmed in PATH (no admin rights required)
scoop install durlecode/repo-observatory

# Or headless CLI & MCP server only
scoop install durlecode/repo-observatory-cli
```

Upgrade later with `scoop update && scoop update repo-observatory`. See [Durlecode/scoop-bucket](https://github.com/Durlecode/scoop-bucket).

### Linux — Headless CLI & MCP (`x86_64` & `aarch64`)

Linux releases ship the standalone headless binary `repo-observatory-cli` (no GUI, GTK, or WebKitGTK dependencies) — ideal for WSL2, remote SSH devboxes, and containers with Claude Code, Codex, OpenCode, Aider, or omp. Download `repo-observatory-cli-<version>-x86_64-unknown-linux-gnu.tar.gz` or `repo-observatory-cli-<version>-aarch64-unknown-linux-gnu.tar.gz` from [GitHub Releases](https://github.com/Durlecode/repo-observatory/releases), or build directly from source with:

```bash
cargo build --release --manifest-path src-tauri/Cargo.toml --no-default-features --bin repo-observatory-cli
```

### Prebuilt GitHub Releases (macOS, Windows & Linux)

Download the latest release from [GitHub Releases](https://github.com/Durlecode/repo-observatory/releases):

- **macOS (Apple Silicon):**
  - `Repo-Observatory-<version>-aarch64-apple-darwin.dmg` — app bundle (also embeds `repo-observatory-cli` inside `Repo Observatory.app/Contents/MacOS/repo-observatory-cli`).
  - `repo-observatory-cli-<version>-aarch64-apple-darwin.tar.gz` — standalone headless CLI & MCP stdio server.
- **Windows (x64, no admin rights required):**
  - `Repo-Observatory-<version>-x86_64-pc-windows-msvc-setup.exe` — per-user NSIS installer (`currentUser`).
  - `Repo-Observatory-<version>-x86_64-pc-windows-msvc-portable.zip` — portable bundle containing both `repo-observatory.exe` and `repo-observatory-cli.exe` (extract anywhere and run).
  - `repo-observatory-cli-<version>-x86_64-pc-windows-msvc.zip` — standalone Windows CLI & MCP stdio server.
- **Linux (`x86_64` & `aarch64`, headless CLI & MCP):**
  - `repo-observatory-cli-<version>-x86_64-unknown-linux-gnu.tar.gz`
  - `repo-observatory-cli-<version>-aarch64-unknown-linux-gnu.tar.gz`
- `SHA256SUMS.txt` — unified SHA-256 checksums for all macOS, Windows, and Linux archives.

Every release artifact is built publicly on GitHub Actions from the tagged commit and signed with GitHub Build Provenance Attestations. You can verify both the checksum and provenance before opening:

```bash
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
gh attestation verify Repo-Observatory-<version>-aarch64-apple-darwin.dmg --repo Durlecode/repo-observatory
```

> **Gatekeeper / SmartScreen note (unsigned builds):** Release bundles are ad-hoc signed on macOS and unsigned on Windows. When downloaded through a browser, macOS attaches a quarantine flag and Windows SmartScreen may show a first-run prompt. After verifying the checksum/attestation above, on macOS clear the quarantine attribute if prompted:
>
> ```bash
> xattr -cr "/Applications/Repo Observatory.app"
> ```
>
> Settings (`settings.json`) and observed history (`activity.json`) live in `~/Library/Application Support/dev.durlecode.repo-observatory/` on macOS and `%APPDATA%\dev.durlecode.repo-observatory\` on Windows, and are preserved across updates (including when switching between the Windows portable ZIP and installer).

## Build From Source & Trust

### Prerequisites

- **macOS:** macOS 13.3+ (Apple Silicon), Xcode Command Line Tools;
- **Windows:** Windows 10/11 x64, WebView2 runtime (preinstalled on Windows 11), Visual Studio C++ Build Tools;
- Rust stable (`rustc`, `cargo`);
- Node.js `^22.12.0` or `>=24`, and pnpm 10;
- Git available in `PATH` (or Git for Windows).

### Build

```bash
pnpm install
pnpm build
pnpm build:cli
pnpm tauri build
```

`pnpm build:cli` produces `src-tauri/target/release/repo-observatory-cli`. The POSIX wrapper `bin/repo-observatory-cli` executes an executable `REPO_OBSERVATORY_CLI_BIN` when set (a value without a slash is treated as a file relative to the current directory, not a `PATH` lookup), then falls back to the release binary in this repository; if neither exists it prints an English error on stderr. `pnpm tauri build` produces the native macOS app bundle; `pnpm dev` runs `tauri dev --no-dev-server` and still opens no local HTTP port.

The build is **not Apple-notarized or signed with a Developer ID**. macOS may show a Gatekeeper warning on first launch. Build from source if you want to inspect what you run.

### Trust boundary

The Rust backend is the security boundary and is intentionally readable. Before building or trusting a binary, ask your own coding agent to audit every Git and filesystem call in `src-tauri/` independently, starting with `git.rs`, `branches.rs`, `process.rs`, `local_agents.rs`, `editor.rs`, `app/`, `watcher.rs`, `query.rs`, and `mcp.rs`. Do not treat this README as proof.

The runtime is zero-network and read-only: no HTTP server, no telemetry, no `fetch`, no Git write commands, and no worktree creation. Git operations remain external Terminal actions under your own authorization. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the full threat model and bounds.

## License

[MIT](LICENSE). See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [ROADMAP.md](ROADMAP.md), and [scripts/create-demo-workspace.sh](scripts/create-demo-workspace.sh).
