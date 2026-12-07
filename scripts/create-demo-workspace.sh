#!/bin/sh
# Build a disposable Repo Observatory demo workspace: ten small fictional
# repositories (including a shared white-label submodule root), one linked
# worktree, and one unversioned top-level folder. Bare origins live outside the
# scanned root in <TARGET>-remotes. No network is used.
#
# Usage: create-demo-workspace.sh [TARGET_DIR] [--force]
# Safety: parent must exist; /, HOME, final symlinks, files, control characters and unsafe components are refused;
# non-empty target/sibling needs --force + its own marker. Only TARGET and TARGET-remotes are removed.

set -eu
umask 022

DEFAULT_TARGET=/tmp/repo-observatory-demo
MARKER_NAME=.repo-observatory-demo
MARKER_TEXT='repo-observatory demo workspace (owner: create-demo-workspace.sh; v1)'
GIT_NAME='Demo Developer'
GIT_EMAIL='demo@example.com'

usage() {
  cat <<'EOF'
Usage: create-demo-workspace.sh [TARGET_DIR] [--force]

Create a disposable Repo Observatory demo workspace at TARGET_DIR
(default: /tmp/repo-observatory-demo). Bare origins go in TARGET_DIR-remotes,
outside the scanned root.

  --force     Replace a non-empty workspace that carries its ownership marker.
  -h, --help  Show this help and exit.

Safety: target parent must exist. Refuses /, HOME, final symlinks, non-directories,
control characters and unsafe path components. Non-empty target/sibling needs
--force + its own regular marker; unowned directories are kept.
EOF
}

die() {
  printf 'create-demo-workspace: %s\n' "$*" >&2
  exit 1
}

usage_error() {
  printf 'create-demo-workspace: %s\n' "$*" >&2
  usage >&2
  exit 2
}

# Resolve through the physical parent (accepts /tmp), never following the final component; missing parents are refused.
canonicalize_target() {
  ct_raw=$1
  [ -n "$ct_raw" ] || die "target path must not be empty"
  case $ct_raw in
    *[[:cntrl:]]*) die "target path must not contain control characters" ;;
  esac
  while [ "$ct_raw" != "/" ] && [ "${ct_raw%/}" != "$ct_raw" ]; do
    ct_raw=${ct_raw%/}
  done
  case $ct_raw in
    *//*|*/./*|*/../*|*/.|*/..|./*|../*|.|..)
      die "refusing target with an empty, '.' or '..' path component: $1"
      ;;
  esac
  case $ct_raw in
    /*) ct_abs=$ct_raw ;;
    *)
      ct_cwd=$(CDPATH= cd -P . 2>/dev/null && pwd -P) ||
        die "could not resolve the current directory"
      case $ct_cwd in
        /) ct_abs="/$ct_raw" ;;
        *) ct_abs="$ct_cwd/$ct_raw" ;;
      esac
      ;;
  esac
  [ "$ct_abs" != "/" ] || die "refusing to use / as the demo path"
  ct_parent=${ct_abs%/*}
  ct_name=${ct_abs##*/}
  [ -n "$ct_parent" ] || ct_parent=/
  [ -n "$ct_name" ] || die "target path has no final component"
  [ -d "$ct_parent" ] || die "target parent must be an existing directory: $ct_parent"
  ct_parent=$(CDPATH= cd -P "$ct_parent" 2>/dev/null && pwd -P) ||
    die "could not resolve target parent: $ct_parent"
  case $ct_parent in
    /) printf '/%s\n' "$ct_name" ;;
    *) printf '%s/%s\n' "$ct_parent" "$ct_name" ;;
  esac
}

is_empty_dir() {
  [ -d "$1" ] || return 1
  for empty_entry in "$1"/* "$1"/.[!.]* "$1"/..?*; do
    if [ -e "$empty_entry" ] || [ -L "$empty_entry" ]; then
      return 1
    fi
  done
  return 0
}

marker_ok() {
  [ -d "$1" ] && [ -f "$1/$MARKER_NAME" ] && [ ! -L "$1/$MARKER_NAME" ] &&
    [ "$(cat "$1/$MARKER_NAME" 2>/dev/null)" = "$MARKER_TEXT" ]
}

check_final_path() {
  [ ! -L "$1" ] || die "refusing $2 whose final component is a symlink: $1"
  if [ -e "$1" ]; then
    [ -d "$1" ] || die "refusing $2 that is not a directory: $1"
  fi
}

force=0
target_arg=
target_set=0
for arg in "$@"; do
  case $arg in
    -h|--help) usage; exit 0 ;;
    --force) force=1 ;;
    -*) usage_error "unknown option: $arg" ;;
    *)
      [ "$target_set" -eq 0 ] || usage_error "only one target path is accepted"
      target_arg=$arg
      target_set=1
      ;;
  esac
done
[ "$target_set" -eq 1 ] || target_arg=$DEFAULT_TARGET
[ -n "$target_arg" ] || usage_error "target path must not be empty"

TARGET=$(canonicalize_target "$target_arg") || exit 1
REMOTES=$TARGET-remotes
check_final_path "$TARGET" target
check_final_path "$REMOTES" remotes
[ "$TARGET" != "/" ] && [ "$REMOTES" != "/" ] || die "refusing / as a demo path"

home_phys=
if [ -n "${HOME:-}" ]; then
  home_phys=$(CDPATH= cd -P "$HOME" 2>/dev/null && pwd -P) ||
    home_phys=$(canonicalize_target "$HOME" 2>/dev/null) || home_phys=
fi
if [ -n "$home_phys" ]; then
  [ "$TARGET" != "$home_phys" ] || die "refusing to use HOME as the target"
  [ "$REMOTES" != "$home_phys" ] || die "refusing to use HOME as the remotes directory"
fi

# Preflight Git before creating or replacing anything.
if ! command -v git >/dev/null 2>&1; then
  die "git is required but was not found in PATH"
fi

# Preflight both directories before removing either.
target_remove=0
remotes_remove=0
if [ -e "$TARGET" ]; then
  [ -r "$TARGET" ] && [ -x "$TARGET" ] || die "target is not readable: $TARGET"
  if ! is_empty_dir "$TARGET"; then
    [ "$force" -eq 1 ] || die "target is not empty: $TARGET (use --force only for an owned workspace)"
    marker_ok "$TARGET" ||
      die "refusing to replace non-empty target without its ownership marker: $TARGET"
    target_remove=1
  fi
fi
if [ -e "$REMOTES" ]; then
  [ -r "$REMOTES" ] && [ -x "$REMOTES" ] || die "remotes directory is not readable: $REMOTES"
  if ! is_empty_dir "$REMOTES"; then
    [ "$force" -eq 1 ] || die "remotes directory is not empty: $REMOTES (use --force only for an owned workspace)"
    marker_ok "$REMOTES" ||
      die "refusing to replace non-empty remotes directory without its ownership marker: $REMOTES"
    remotes_remove=1
  fi
fi
if [ "$target_remove" -eq 1 ]; then
  rm -rf "$TARGET" || die "could not remove old target: $TARGET"
fi
if [ "$remotes_remove" -eq 1 ]; then
  rm -rf "$REMOTES" || die "could not remove old remotes directory: $REMOTES"
fi

mkdir -p "$TARGET" "$REMOTES" || die "could not create the demo directories"
printf '%s\n' "$MARKER_TEXT" > "$TARGET/$MARKER_NAME" || die "could not write the target marker"
printf '%s\n' "$MARKER_TEXT" > "$REMOTES/$MARKER_NAME" || die "could not write the remotes marker"

SUPPORT=$REMOTES/.support
EMPTY_TEMPLATE=$SUPPORT/template
STAGING=$SUPPORT/staging
GIT_HOME=$SUPPORT/home
mkdir -p "$EMPTY_TEMPLATE" "$STAGING" "$GIT_HOME" ||
  die "could not create Git support directories"

# Drop inherited Git env/credentials; disable hooks, signing, non-file protocols.
run_git() {
  /usr/bin/env -i \
    PATH="${PATH:-/usr/bin:/bin}" HOME="$GIT_HOME" LC_ALL=C LANG=C TZ=UTC \
    GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_SYSTEM=/dev/null \
    GIT_ATTR_NOSYSTEM=1 GIT_ALLOW_PROTOCOL=file GIT_TERMINAL_PROMPT=0 GIT_PAGER=cat \
    GIT_AUTHOR_NAME="$GIT_NAME" GIT_AUTHOR_EMAIL="$GIT_EMAIL" \
    GIT_COMMITTER_NAME="$GIT_NAME" GIT_COMMITTER_EMAIL="$GIT_EMAIL" \
    git -c core.hooksPath=/dev/null -c commit.gpgsign=false -c tag.gpgsign=false \
      -c protocol.allow=never -c protocol.file.allow=always "$@"
}

git_do() {
  run_git "$@" || die "git command failed: git $*"
}

git_at() {
  git_repo=$1
  shift
  git_do -C "$git_repo" "$@"
}

make_repo() {
  git_do -c init.defaultBranch="$2" init --quiet \
    --template="$EMPTY_TEMPLATE" "$TARGET/$1"
}

commit_all() {
  git_at "$1" add -A
  git_at "$1" commit --quiet --no-verify -m "$2"
}

publish_initial() {
  name=$1
  branch=$2
  git_do -c init.defaultBranch="$branch" init --quiet --bare \
    --template="$EMPTY_TEMPLATE" "$REMOTES/$name.git"
  git_at "$TARGET/$name" remote add origin "$REMOTES/$name.git"
  git_at "$TARGET/$name" push --quiet --set-upstream origin "$branch"
}

# shared-core: clean white-label root repository referenced as a submodule by aurora-api.
repo=$TARGET/shared-core
make_repo shared-core main
printf '# shared-core — agent notes\n\n- Keep shared tokens and schemas backwards-compatible across white-label consumers.\n' > "$repo/AGENTS.md"
printf 'export const CORE_SCHEMA_VERSION = 1;\n' > "$repo/schema.ts"
commit_all "$repo" "feat(core): initial white-label schema"
publish_initial shared-core main

# aurora-api: main, clean, ahead 3, AGENTS.md, 1 white-label submodule (linked to shared-core), plus 1 merged and 1 [gone] local branch.
repo=$TARGET/aurora-api
make_repo aurora-api main
printf 'export function health() {\n  return { status: "ok" };\n}\n' > "$repo/health.ts"
commit_all "$repo" "chore: scaffold aurora api"
publish_initial aurora-api main
git_at "$repo" submodule add --quiet ../shared-core.git libs/shared-core
commit_all "$repo" "chore(submodules): pin shared-core white-label module"
# Advance shared-core root HEAD by one commit so aurora-api surfaces the `≠ root HEAD` link signal.
printf 'export const CORE_SCHEMA_VERSION = 2;\n' > "$TARGET/shared-core/schema.ts"
commit_all "$TARGET/shared-core" "feat(core): bump schema to v2"
git_at "$repo" checkout --quiet -b feature/legacy-metrics
printf 'export const metricsEnabled = true;\n' > "$repo/metrics.ts"
commit_all "$repo" "feat(metrics): initial counter"
git_at "$repo" push --quiet --set-upstream origin feature/legacy-metrics
git_at "$repo" checkout --quiet main
git_at "$repo" push --quiet origin --delete feature/legacy-metrics
git_at "$repo" fetch --quiet --prune origin
printf 'const startedAt = Date.now();\n\nexport function health() {\n  return { status: "ok", version: "0.4.0", uptimeMs: Date.now() - startedAt };\n}\n' > "$repo/health.ts"
commit_all "$repo" "feat(health): report version"
git_at "$repo" branch agent/health-version main
printf '# aurora-api — agent notes\n\n- Keep health routes in `health.ts`.\n- Preserve the dependency-free service.\n' > "$repo/AGENTS.md"
commit_all "$repo" "docs: add agent notes"

# pulse-web: staged, unstaged, and untracked TypeScript.
repo=$TARGET/pulse-web
make_repo pulse-web main
mkdir -p "$repo/src"
printf 'export function formatCount(value: number): string {\n  return new Intl.NumberFormat("en", { notation: "compact" }).format(value);\n}\n' > "$repo/src/app.ts"
commit_all "$repo" "feat: render pulse highlights"
publish_initial pulse-web main
cat >> "$repo/src/app.ts" <<'EOF'

export function formatDuration(seconds: number): string {
  return seconds < 60 ? `${Math.round(seconds)}s` : `${Math.round(seconds / 60)}m`;
}
EOF
git_at "$repo" add src/app.ts
cat >> "$repo/src/app.ts" <<'EOF'

export const highlights = ["Active sessions", "Median latency", "Error budget"];
EOF
printf 'export function startClock(tick: (now: Date) => void, intervalMs = 30_000): () => void {\n  const timer = setInterval(() => tick(new Date()), intervalMs);\n  return () => clearInterval(timer);\n}\n' > "$repo/src/clock.ts"

# ledger-core: agent/refactor-oauth with an unstaged edit.
repo=$TARGET/ledger-core
make_repo ledger-core main
mkdir -p "$repo/src"
cat > "$repo/src/ledger.ts" <<'EOF'
export interface Entry {
  account: string;
  amountCents: number;
}

export function balance(entries: Entry[]): number {
  return entries.reduce((total, entry) => total + entry.amountCents, 0);
}
EOF
commit_all "$repo" "chore: scaffold ledger core"
publish_initial ledger-core main
git_at "$repo" checkout --quiet -b agent/refactor-oauth
cat >> "$repo/src/ledger.ts" <<'EOF'

export function groupByAccount(entries: Entry[]): Map<string, number> {
  const totals = new Map<string, number>();
  for (const entry of entries) {
    totals.set(entry.account, (totals.get(entry.account) ?? 0) + entry.amountCents);
  }
  return totals;
}
EOF

# atlas-cli: clean main plus a dirty linked worktree.
repo=$TARGET/atlas-cli
make_repo atlas-cli main
mkdir -p "$repo/src"
printf 'fn main() {\n    println!("hello, world");\n}\n' > "$repo/src/main.rs"
commit_all "$repo" "feat: add atlas greeting"
publish_initial atlas-cli main
git_at "$repo" worktree add --quiet -b agent/streaming-json "$TARGET/atlas-cli-wt" main
printf 'fn main() {\n    let name = std::env::args().nth(1).unwrap_or_else(|| "world".to_string());\n    println!("{}", greeting(&name));\n}\n\nfn greeting(name: &str) -> String {\n    format!("hello, {name}")\n}\n' > "$TARGET/atlas-cli-wt/src/main.rs"
worktree_marker=$(cat "$TARGET/atlas-cli-wt/.git") ||
  die "could not read the linked worktree marker"
case $worktree_marker in
  "gitdir: $TARGET/atlas-cli/.git/worktrees/atlas-cli-wt") ;;
  *) die "linked worktree metadata does not resolve inside the scanned root" ;;
esac

# legacy-billing: clean master.
repo=$TARGET/legacy-billing
make_repo legacy-billing master
cat > "$repo/index.js" <<'EOF'
const RATE = 0.0825;

function taxCents(subtotal) {
  return Math.round(subtotal * RATE);
}

module.exports = { taxCents };
EOF
commit_all "$repo" "chore: scaffold legacy invoice calculator"
publish_initial legacy-billing master

# beacon-worker: clean, behind 3 of origin/main, fast-forwardable.
repo=$TARGET/beacon-worker
make_repo beacon-worker main
mkdir -p "$repo/src"
cat > "$repo/src/worker.ts" <<'EOF'
export interface Job {
  id: string;
  attempts: number;
}

export function nextDelayMs(attempts: number): number {
  return Math.min(30_000, 2 ** attempts * 250);
}
EOF
commit_all "$repo" "feat: add beacon queue worker"
publish_initial beacon-worker main
clone=$STAGING/beacon-worker
git_do clone --quiet --template="$EMPTY_TEMPLATE" "$REMOTES/beacon-worker.git" "$clone"
cat >> "$clone/src/worker.ts" <<'EOF'

export const RETRY_BUDGET = 4;

export function canRetry(attempts: number): boolean {
  return attempts < RETRY_BUDGET;
}
EOF
commit_all "$clone" "feat(queue): add retry budget"
cat >> "$clone/src/worker.ts" <<'EOF'

export function describeJob(job: Job): string {
  return `${job.id} (attempt ${job.attempts + 1})`;
}
EOF
commit_all "$clone" "feat(worker): describe retried jobs"
printf '# beacon-worker\n\nConsumes beacon queue jobs.\n\n## Retry contract\n\n- Retry up to four times.\n- Cap backoff at 30 seconds.\n' > "$clone/README.md"
commit_all "$clone" "docs: document the retry contract"
git_at "$clone" push --quiet origin main
rm -rf "$clone" || die "could not remove the fixture staging clone"
git_at "$repo" fetch --quiet origin

# forge-docs: clean detached HEAD.
repo=$TARGET/forge-docs
make_repo forge-docs main
printf '# forge-docs\n\nDocumentation for the forge build pipeline.\n' > "$repo/README.md"
commit_all "$repo" "docs: scaffold forge documentation"
publish_initial forge-docs main
git_at "$repo" checkout --quiet --detach HEAD

# conflict-sandbox: real unresolved merge conflict in src/config.ts.
repo=$TARGET/conflict-sandbox
make_repo conflict-sandbox main
mkdir -p "$repo/src"
printf 'export const config = {\n  requestTimeoutMs: 2500,\n  retryLimit: 2\n};\n' > "$repo/src/config.ts"
commit_all "$repo" "chore: scaffold conflict sandbox"
publish_initial conflict-sandbox main
git_at "$repo" checkout --quiet -b feature/timeouts
printf 'export const config = {\n  requestTimeoutMs: 8000,\n  retryLimit: 4\n};\n' > "$repo/src/config.ts"
commit_all "$repo" "feat(config): raise timeout and retry limit"
git_at "$repo" checkout --quiet main
printf 'export const config = {\n  requestTimeoutMs: 3000,\n  retryLimit: 3\n};\n' > "$repo/src/config.ts"
commit_all "$repo" "fix(config): tune edge timeout"
git_at "$repo" push --quiet origin main
if run_git -C "$repo" merge --quiet --no-edit feature/timeouts >/dev/null 2>&1; then
  die "conflict-sandbox: the expected merge conflict did not occur"
fi
[ -f "$repo/.git/MERGE_HEAD" ] || die "conflict-sandbox: merge did not stop with MERGE_HEAD"
conflict_status=$(git_at "$repo" status --porcelain --untracked-files=all)
[ "$conflict_status" = "UU src/config.ts" ] ||
  die "conflict-sandbox: expected 'UU src/config.ts', found: $conflict_status"
grep -q '^<<<<<<<' "$repo/src/config.ts" ||
  die "conflict-sandbox: working file has no conflict markers"

# prism-design: clean main with AGENTS.md.
repo=$TARGET/prism-design
make_repo prism-design main
printf '# prism-design — agent notes\n\n- Add tokens in `tokens.css` only.\n- Keep the preview dependency-free.\n' > "$repo/AGENTS.md"
printf ':root {\n  color-scheme: light dark;\n  --prism-ink: #101216;\n  --prism-surface: #f6f7f9;\n  --prism-accent: #5b5bd6;\n  --prism-radius: 14px;\n}\n' > "$repo/tokens.css"
commit_all "$repo" "feat: add prism design tokens"
publish_initial prism-design main

# sandbox-notes: unversioned top-level folder (no .git) for non-Git visibility demos.
mkdir -p "$TARGET/sandbox-notes"
printf '# Sandbox notes\n\nScratch pad outside Git tracking.\n' > "$TARGET/sandbox-notes/notes.md"

printf '\nDemo workspace ready.\n'
printf '  scan root: %s\n' "$TARGET"
printf '  remotes:   %s (outside the scan root)\n' "$REMOTES"
printf '  entries:   shared-core, aurora-api, pulse-web, ledger-core, atlas-cli,\n'
printf '             atlas-cli-wt, legacy-billing, beacon-worker, forge-docs,\n'
printf '             conflict-sandbox, prism-design\n'
printf '  non-git:   sandbox-notes\n'
printf '\nOpen Repo Observatory and choose the scan root above.\n'
