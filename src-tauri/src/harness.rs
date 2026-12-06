use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::contracts::{NonGitFolder, RepositorySummary};
use crate::error::AppError;
use crate::local_agents::{self, DetectedLocalAgent};
use crate::process::{base_environment, run_command, CommandOutput, CommandSpec};

pub const AGENTS_UPDATED_EVENT: &str = "observatory:agents-updated";

const INSPECT_TIMEOUT: Duration = Duration::from_secs(2);
const INSPECT_MAX_STDOUT: usize = 512 * 1024;
const ACTION_TIMEOUT: Duration = Duration::from_secs(8);
const ACTION_MAX_STDOUT: usize = 256 * 1024;
const ACTION_MAX_STDERR: usize = 32 * 1024;
const MAX_PROMPT_CHARS: usize = 4_000;
const MAX_JSON_SAFE_ID: u64 = 9_007_199_254_740_991;
const AGENT_SHELL: &str = "/bin/zsh";
const AGENT_SCRIPT: &str =
    r#"trap '/bin/rm -f -- "$1"' EXIT; omp --approval-mode=always-ask @"$1" "$2"; exit $?"#;
const AGENT_TRIGGER: &str = "Read the provided brief, start with inspection and a plan, then wait for separate authorization before any modification.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum HarnessKind {
    #[serde(rename = "omp")]
    OmpTern,
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "opencode")]
    OpenCode,
    #[serde(rename = "aider")]
    Aider,
}

impl HarnessKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::OmpTern => "omp",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Aider => "aider",
        }
    }

    pub fn display_title(self) -> &'static str {
        match self {
            Self::OmpTern => "omp",
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Aider => "Aider",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentSource {
    Tern,
    Process,
}

impl Default for AgentSource {
    fn default() -> Self {
        Self::Tern
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybookId {
    FreeSession,
    RealignBranches,
    MigrateMasterToMain,
    AuditChanges,
    PrepareCommitMr,
    CreateWorktree,
    AlignWorkspace,
    InitStandardizedRepo,
}

impl PlaybookId {
    pub fn id(self) -> &'static str {
        match self {
            Self::FreeSession => "free_session",
            Self::RealignBranches => "realign_branches",
            Self::MigrateMasterToMain => "migrate_master_to_main",
            Self::AuditChanges => "audit_changes",
            Self::PrepareCommitMr => "prepare_commit_mr",
            Self::CreateWorktree => "create_worktree",
            Self::AlignWorkspace => "align_workspace",
            Self::InitStandardizedRepo => "init_standardized_repo",
        }
    }

    pub fn is_workspace_scoped(self) -> bool {
        matches!(self, Self::AlignWorkspace | Self::InitStandardizedRepo)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::FreeSession => "Open agent session",
            Self::RealignBranches => "Realign branches",
            Self::MigrateMasterToMain => "Migrate master to main",
            Self::AuditChanges => "Audit changes",
            Self::PrepareCommitMr => "Prepare commit & MR/PR",
            Self::CreateWorktree => "Create isolated worktree",
            Self::AlignWorkspace => "Align workspace",
            Self::InitStandardizedRepo => "Initialize standardized repo",
        }
    }

    fn objective(self) -> &'static str {
        match self {
            Self::FreeSession => {
                "Open a free omp agent session in the repository, with no imposed objective."
            }
            Self::RealignBranches => {
                "Inspect local and remote branches, then propose a lossless realignment."
            }
            Self::MigrateMasterToMain => {
                "Evaluate a branch migration from master to main and propose a safe plan."
            }
            Self::AuditChanges => {
                "Audit local changes, divergence from the remote, and risks before integration."
            }
            Self::PrepareCommitMr => {
                "Prepare a clean commit and a merge request, without publishing before authorization."
            }
            Self::CreateWorktree => {
                "Propose an isolated sibling git worktree at ../<repo>-wt-<slug> on branch agent/<slug>; ask the Operator for the slug and base branch before creating anything."
            }
            Self::AlignWorkspace => {
                "Review the local workspace alignment signals across repositories (conflicts, legacy master branches, behind upstream, detached HEAD, missing AGENTS.md, unversioned agent folders) and propose a prioritized, lossless cleanup plan."
            }
            Self::InitStandardizedRepo => {
                "Propose initializing a standardized Git repository (branch main, tailored .gitignore, concise AGENTS.md) in a new or existing unversioned folder; confirm target folder and files before creating anything."
            }
        }
    }

    fn validation(self) -> &'static str {
        match self {
            Self::FreeSession => {
                "Check the relevant tests, type checking, and lint before proposing anything."
            }
            Self::RealignBranches => {
                "Check branch state and the absence of lost commits before proposing anything."
            }
            Self::MigrateMasterToMain => {
                "Check references, remote protections, and CI before proposing anything."
            }
            Self::AuditChanges => {
                "Check diffs, ignored files, and conflict risks before proposing anything."
            }
            Self::PrepareCommitMr => {
                "Check tests, lint, the full diff, and the commit message before proposing anything."
            }
            Self::CreateWorktree => {
                "Verify the target sibling path does not exist, the branch name is unused, and the base branch is clean before proposing git worktree add."
            }
            Self::AlignWorkspace => {
                "Confirm every repository status and remote tracking state before proposing any per-repository command or migration."
            }
            Self::InitStandardizedRepo => {
                "Confirm the target folder has no existing .git directory or colliding files before proposing git init -b main."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentState {
    Working,
    Idle,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveAgentSession {
    pub repository_id: String,
    pub harness: HarnessKind,
    #[serde(default)]
    pub source: AgentSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    pub tab_name: String,
    pub title: String,
    pub state: AgentState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnversionedAgentSession {
    pub folder_name: String,
    pub folder_path: String,
    pub harness: HarnessKind,
    #[serde(default)]
    pub source: AgentSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    pub tab_name: String,
    pub title: String,
    pub state: AgentState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveAgents {
    pub tern_available: bool,
    pub sessions: Vec<ActiveAgentSession>,
    #[serde(default)]
    pub unversioned_sessions: Vec<UnversionedAgentSession>,
}

impl ActiveAgents {
    pub fn new(tern_available: bool, sessions: Vec<ActiveAgentSession>) -> Self {
        Self::with_unversioned(tern_available, sessions, Vec::new())
    }

    pub fn with_unversioned(
        tern_available: bool,
        mut sessions: Vec<ActiveAgentSession>,
        mut unversioned_sessions: Vec<UnversionedAgentSession>,
    ) -> Self {
        normalize_repo_sessions(&mut sessions);
        normalize_unversioned_sessions(&mut unversioned_sessions);
        Self {
            tern_available,
            sessions,
            unversioned_sessions,
        }
    }
}

fn normalize_repo_sessions(sessions: &mut Vec<ActiveAgentSession>) {
    sessions.sort_by(|left, right| {
        left.repository_id
            .cmp(&right.repository_id)
            .then_with(|| left.source.cmp(&right.source))
            .then_with(|| left.harness.cmp(&right.harness))
            .then_with(|| left.block_id.cmp(&right.block_id))
            .then_with(|| left.pid.cmp(&right.pid))
            .then_with(|| left.tab_name.cmp(&right.tab_name))
            .then_with(|| left.title.cmp(&right.title))
            .then_with(|| left.state.cmp(&right.state))
    });
    let mut tern_blocks: HashSet<(String, u64)> = HashSet::new();
    let mut tern_harnesses: HashSet<(String, HarnessKind)> = HashSet::new();
    let mut process_harnesses: HashSet<(String, HarnessKind)> = HashSet::new();
    sessions.retain(|session| match session.source {
        AgentSource::Tern => {
            if let Some(block_id) = session.block_id {
                if !tern_blocks.insert((session.repository_id.clone(), block_id)) {
                    return false;
                }
            }
            tern_harnesses.insert((session.repository_id.clone(), session.harness));
            true
        }
        AgentSource::Process => {
            let key = (session.repository_id.clone(), session.harness);
            if tern_harnesses.contains(&key) {
                return false;
            }
            process_harnesses.insert(key)
        }
    });
}

fn normalize_unversioned_sessions(sessions: &mut Vec<UnversionedAgentSession>) {
    sessions.sort_by(|left, right| {
        left.folder_path
            .cmp(&right.folder_path)
            .then_with(|| left.source.cmp(&right.source))
            .then_with(|| left.harness.cmp(&right.harness))
            .then_with(|| left.block_id.cmp(&right.block_id))
            .then_with(|| left.pid.cmp(&right.pid))
            .then_with(|| left.tab_name.cmp(&right.tab_name))
            .then_with(|| left.title.cmp(&right.title))
            .then_with(|| left.state.cmp(&right.state))
    });
    let mut tern_blocks: HashSet<(String, u64)> = HashSet::new();
    let mut tern_harnesses: HashSet<(String, HarnessKind)> = HashSet::new();
    let mut process_harnesses: HashSet<(String, HarnessKind)> = HashSet::new();
    sessions.retain(|session| match session.source {
        AgentSource::Tern => {
            if let Some(block_id) = session.block_id {
                if !tern_blocks.insert((session.folder_path.clone(), block_id)) {
                    return false;
                }
            }
            tern_harnesses.insert((session.folder_path.clone(), session.harness));
            true
        }
        AgentSource::Process => {
            let key = (session.folder_path.clone(), session.harness);
            if tern_harnesses.contains(&key) {
                return false;
            }
            process_harnesses.insert(key)
        }
    });
}

#[derive(Debug, Deserialize)]
struct InspectOutput {
    #[serde(default)]
    sessions: Vec<InspectSession>,
    #[serde(default)]
    panes: Vec<InspectPane>,
}

#[derive(Debug, Deserialize)]
struct InspectSession {
    #[serde(default)]
    tabs: Vec<InspectTab>,
}

#[derive(Debug, Deserialize)]
struct InspectTab {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    blocks: Vec<InspectBlock>,
}

#[derive(Debug, Deserialize)]
struct InspectBlock {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    program: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    live: bool,
    #[serde(default)]
    exited: Value,
}

#[derive(Debug, Deserialize)]
struct InspectPane {
    #[serde(default)]
    pane: Option<u64>,
    #[serde(default)]
    program: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    omp_session_file: Option<String>,
    #[serde(default)]
    working: Option<bool>,
    #[serde(default)]
    exited: Value,
    #[serde(default)]
    identity: Option<InspectIdentity>,
}

#[derive(Debug, Deserialize)]
struct InspectIdentity {
    #[serde(default)]
    hops: Vec<InspectHop>,
}

#[derive(Debug, Deserialize)]
struct InspectHop {
    #[serde(default)]
    method: Option<String>,
}

struct CanonicalRepository {
    id: String,
    path: PathBuf,
    depth: usize,
}

struct CanonicalNonGitFolder {
    name: String,
    path: PathBuf,
    path_string: String,
    depth: usize,
}

fn canonicalize_repositories(repositories: &[(String, PathBuf)]) -> Vec<CanonicalRepository> {
    repositories
        .iter()
        .filter_map(|(id, path)| {
            // The discovered path is authoritative. If it has become a symlink, do not follow it
            // out of the discovered scope while matching a cwd.
            let link = fs::symlink_metadata(path).ok()?;
            if link.file_type().is_symlink() {
                return None;
            }
            let canonical = fs::canonicalize(path).ok()?;
            // Discovery stores canonical repository paths. If an ancestor was replaced by a
            // symlink after discovery, canonicalization now follows it out of the workspace:
            // refuse the divergence instead of binding telemetry to an external path.
            if canonical.as_path() != path.as_path() {
                return None;
            }
            let depth = canonical.components().count();
            Some(CanonicalRepository {
                id: id.clone(),
                path: canonical,
                depth,
            })
        })
        .collect()
}

fn canonicalize_non_git_folders(folders: &[NonGitFolder]) -> Vec<CanonicalNonGitFolder> {
    folders
        .iter()
        .filter_map(|folder| {
            let path = Path::new(&folder.path);
            let link = fs::symlink_metadata(path).ok()?;
            if link.file_type().is_symlink() || !link.is_dir() {
                return None;
            }
            let canonical = fs::canonicalize(path).ok()?;
            if canonical.as_path() != path {
                return None;
            }
            let depth = canonical.components().count();
            Some(CanonicalNonGitFolder {
                name: folder.name.clone(),
                path: canonical,
                path_string: folder.path.clone(),
                depth,
            })
        })
        .collect()
}

/// Parses the real `tern inspect --json` schema and keeps only live omp blocks that belong to a
/// repository of the current workspace. The session file path itself is never read or copied.
pub fn parse_inspect(
    json: &str,
    repositories: &[(String, PathBuf)],
) -> serde_json::Result<Vec<ActiveAgentSession>> {
    let inspect: InspectOutput = serde_json::from_str(json)?;
    let (sessions, _) = sessions_from_inspect(&inspect, repositories, &[]);
    Ok(sessions)
}

pub fn parse_inspect_with_folders(
    json: &str,
    repositories: &[(String, PathBuf)],
    non_git_folders: &[NonGitFolder],
) -> serde_json::Result<(Vec<ActiveAgentSession>, Vec<UnversionedAgentSession>)> {
    let inspect: InspectOutput = serde_json::from_str(json)?;
    Ok(sessions_from_inspect(&inspect, repositories, non_git_folders))
}

fn sessions_from_inspect(
    inspect: &InspectOutput,
    repositories: &[(String, PathBuf)],
    non_git_folders: &[NonGitFolder],
) -> (Vec<ActiveAgentSession>, Vec<UnversionedAgentSession>) {
    let repositories = canonicalize_repositories(repositories);
    let folders = canonicalize_non_git_folders(non_git_folders);

    let panes: HashMap<u64, &InspectPane> = inspect
        .panes
        .iter()
        .filter_map(|pane| pane.pane.map(|id| (id, pane)))
        .collect();

    let mut sessions = Vec::new();
    let mut unversioned = Vec::new();
    for session in &inspect.sessions {
        for tab in &session.tabs {
            for block in &tab.blocks {
                if !block.live || !block.exited.is_null() {
                    continue;
                }
                let Some(block_id) = block.id.filter(|id| is_valid_block_id(*id)) else {
                    continue;
                };
                let Some(pane) = panes.get(&block_id) else {
                    continue;
                };
                if !pane.exited.is_null() || pane_is_remote(pane) {
                    continue;
                }
                if !is_omp_signal(block, pane) {
                    continue;
                }
                // The pane's cwd is the process truth when Tern reports it; the block cwd is only
                // a fallback for older payloads.
                let cwd = pane
                    .cwd
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .or_else(|| {
                        block
                            .cwd
                            .as_deref()
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                    });
                let Some(cwd) = cwd else {
                    continue;
                };

                let block_title = block
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                let tab_label = tab
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                let title = block_title
                    .or(tab_label)
                    .unwrap_or("Tern")
                    .to_string();
                let tab_name = tab_label.unwrap_or(title.as_str()).to_string();
                let state = agent_state(pane);

                if let Some(repository) = match_repository(cwd, &repositories) {
                    sessions.push(ActiveAgentSession {
                        repository_id: repository.id.clone(),
                        harness: HarnessKind::OmpTern,
                        source: AgentSource::Tern,
                        block_id: Some(block_id),
                        pid: None,
                        tab_name,
                        title,
                        state,
                    });
                } else if let Some(folder) = match_non_git_folder(cwd, &folders) {
                    unversioned.push(UnversionedAgentSession {
                        folder_name: folder.name.clone(),
                        folder_path: folder.path_string.clone(),
                        harness: HarnessKind::OmpTern,
                        source: AgentSource::Tern,
                        block_id: Some(block_id),
                        pid: None,
                        tab_name,
                        title,
                        state,
                    });
                }
            }
        }
    }
    (sessions, unversioned)
}

fn is_valid_block_id(id: u64) -> bool {
    id > 0 && id <= MAX_JSON_SAFE_ID
}

fn agent_state(pane: &InspectPane) -> AgentState {
    match pane.working {
        Some(true) => AgentState::Working,
        Some(false) => AgentState::Idle,
        None => AgentState::Unknown,
    }
}

fn is_omp_signal(block: &InspectBlock, pane: &InspectPane) -> bool {
    if pane
        .omp_session_file
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        return true;
    }
    if pane
        .program
        .as_deref()
        .is_some_and(is_omp_executable_name)
        || block
            .program
            .as_deref()
            .is_some_and(is_omp_executable_name)
    {
        return true;
    }
    if block
        .command
        .as_deref()
        .is_some_and(command_starts_with_omp)
    {
        return true;
    }
    // Our own launch runs a fixed zsh command; recognize that exact signature even before omp
    // has created a session file. Titles are display-only and never prove an agent.
    is_agent_launch_signature(block)
}

fn pane_is_remote(pane: &InspectPane) -> bool {
    pane.identity.as_ref().is_some_and(|identity| {
        identity
            .hops
            .iter()
            .filter_map(|hop| hop.method.as_deref())
            .any(|method| !method.eq_ignore_ascii_case("local"))
    })
}

fn is_zsh_program(value: &str) -> bool {
    Path::new(value.trim())
        .file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| name.eq_ignore_ascii_case("zsh"))
}

/// Exactly the argv passed to `zsh -lc` by `new_tab_spec`, with a brief path in the expected
/// position. No other argument layout proves one of our launches.
fn is_agent_launch_signature(block: &InspectBlock) -> bool {
    block.program.as_deref().is_some_and(is_zsh_program)
        && block.args.len() == 5
        && block.args[0] == "-lc"
        && block.args[1] == AGENT_SCRIPT
        && block.args[2] == "_"
        && Path::new(&block.args[3])
            .file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|name| name.starts_with("ro-playbook-") && name.ends_with(".md"))
        && block.args[4] == AGENT_TRIGGER
}

fn is_omp_executable_name(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() {
        return false;
    }
    let base = Path::new(value)
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or(value);
    base.eq_ignore_ascii_case("omp") || base.eq_ignore_ascii_case("omp.exe")
}

fn command_starts_with_omp(command: &str) -> bool {
    command
        .split_whitespace()
        .next()
        .is_some_and(is_omp_executable_name)
}

fn match_repository<'a>(
    cwd: &str,
    repositories: &'a [CanonicalRepository],
) -> Option<&'a CanonicalRepository> {
    let path = Path::new(cwd);
    if !path.is_absolute() {
        return None;
    }
    let canonical = fs::canonicalize(path).ok()?;
    match_repository_canonical(&canonical, repositories)
}

fn match_repository_canonical<'a>(
    canonical: &Path,
    repositories: &'a [CanonicalRepository],
) -> Option<&'a CanonicalRepository> {
    let mut best: Option<&CanonicalRepository> = None;
    for repository in repositories {
        if canonical == repository.path || canonical.starts_with(&repository.path) {
            let deeper = best.map_or(true, |current| repository.depth >= current.depth);
            if deeper {
                best = Some(repository);
            }
        }
    }
    best
}

fn match_non_git_folder<'a>(
    cwd: &str,
    folders: &'a [CanonicalNonGitFolder],
) -> Option<&'a CanonicalNonGitFolder> {
    let path = Path::new(cwd);
    if !path.is_absolute() {
        return None;
    }
    let canonical = fs::canonicalize(path).ok()?;
    match_non_git_folder_canonical(&canonical, folders)
}

fn match_non_git_folder_canonical<'a>(
    canonical: &Path,
    folders: &'a [CanonicalNonGitFolder],
) -> Option<&'a CanonicalNonGitFolder> {
    let mut best: Option<&CanonicalNonGitFolder> = None;
    for folder in folders {
        if canonical == folder.path || canonical.starts_with(&folder.path) {
            let deeper = best.map_or(true, |current| folder.depth >= current.depth);
            if deeper {
                best = Some(folder);
            }
        }
    }
    best
}

pub(crate) fn merge_local_agents(
    tern_available: bool,
    mut sessions: Vec<ActiveAgentSession>,
    mut unversioned: Vec<UnversionedAgentSession>,
    detected: &[DetectedLocalAgent],
    repositories: &[(String, PathBuf)],
    non_git_folders: &[NonGitFolder],
) -> ActiveAgents {
    let canonical_repos = canonicalize_repositories(repositories);
    let canonical_folders = canonicalize_non_git_folders(non_git_folders);

    for agent in detected {
        if let Some(repository) = match_repository_canonical(&agent.cwd, &canonical_repos) {
            sessions.push(ActiveAgentSession {
                repository_id: repository.id.clone(),
                harness: agent.harness,
                source: AgentSource::Process,
                block_id: None,
                pid: Some(agent.pid),
                tab_name: "local".to_string(),
                title: agent.harness.display_title().to_string(),
                state: AgentState::Unknown,
            });
        } else if let Some(folder) = match_non_git_folder_canonical(&agent.cwd, &canonical_folders) {
            unversioned.push(UnversionedAgentSession {
                folder_name: folder.name.clone(),
                folder_path: folder.path_string.clone(),
                harness: agent.harness,
                source: AgentSource::Process,
                block_id: None,
                pid: Some(agent.pid),
                tab_name: "local".to_string(),
                title: agent.harness.display_title().to_string(),
                state: AgentState::Unknown,
            });
        }
    }

    ActiveAgents::with_unversioned(tern_available, sessions, unversioned)
}

/// Resolves Tern from absolute PATH entries only, then from the standard per-user locations.
/// Relative PATH entries are ignored so the project working directory can never redirect it.
pub fn resolve_tern() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_tern_from(std::env::var_os("PATH").as_deref(), home.as_deref())
}

fn resolve_tern_from(path_env: Option<&OsStr>, home: Option<&Path>) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(value) = path_env {
        for entry in std::env::split_paths(value) {
            if entry.is_absolute() {
                candidates.push(entry.join("tern"));
            }
        }
    }
    if let Some(home) = home {
        candidates.push(home.join(".local/bin/tern"));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/tern"));
    candidates.push(PathBuf::from("/usr/local/bin/tern"));

    candidates.into_iter().find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
}

pub async fn inspect_active_agents(
    root: &Path,
    repositories: &[(String, PathBuf)],
) -> ActiveAgents {
    inspect_active_agents_with_folders(root, repositories, &[]).await
}

pub async fn inspect_active_agents_with_folders(
    root: &Path,
    repositories: &[(String, PathBuf)],
    non_git_folders: &[NonGitFolder],
) -> ActiveAgents {
    let scan_root = root.to_path_buf();
    let local_scan = tokio::task::spawn_blocking(move || local_agents::scan_local_agents(&scan_root));

    let tern_result = match resolve_tern() {
        Some(tern) => match inspect_raw(&tern, root).await {
            Ok(stdout) => match parse_inspect_with_folders(&stdout, repositories, non_git_folders) {
                Ok((sessions, unversioned)) => (true, sessions, unversioned),
                Err(_) => (false, Vec::new(), Vec::new()),
            },
            Err(_) => (false, Vec::new(), Vec::new()),
        },
        None => (false, Vec::new(), Vec::new()),
    };

    let detected = local_scan.await.unwrap_or_default();
    let (tern_available, tern_sessions, tern_unversioned) = tern_result;
    merge_local_agents(
        tern_available,
        tern_sessions,
        tern_unversioned,
        &detected,
        repositories,
        non_git_folders,
    )
}

async fn inspect_raw(tern: &Path, cwd: &Path) -> Result<String, AppError> {
    let output = run_tern(
        tern,
        cwd,
        vec!["inspect".to_string(), "--json".to_string()],
        INSPECT_TIMEOUT,
        INSPECT_MAX_STDOUT,
    )
    .await
    .map_err(action_error)?;
    if output.timed_out || output.overflow || output.code != Some(0) {
        return Err(AppError::new("The Tern daemon could not be queried."));
    }
    Ok(output.stdout)
}

async fn run_tern(
    tern: &Path,
    cwd: &Path,
    args: Vec<String>,
    timeout: Duration,
    max_stdout: usize,
) -> io::Result<CommandOutput> {
    let program = tern.to_str().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "tern path is not valid UTF-8")
    })?;
    let mut spec = CommandSpec::new(program, cwd.to_path_buf());
    spec.args = args;
    spec.env = base_environment();
    spec.timeout = timeout;
    spec.max_stdout = max_stdout;
    spec.max_stderr = ACTION_MAX_STDERR;
    run_command(spec).await
}

pub async fn focus_block(tern: &Path, root: &Path, block_id: u64) -> Result<(), AppError> {
    if !is_valid_block_id(block_id) {
        return Err(AppError::new("Invalid Tern block identifier."));
    }
    let output = run_tern(
        tern,
        root,
        vec!["focus".to_string(), block_id.to_string()],
        ACTION_TIMEOUT,
        ACTION_MAX_STDOUT,
    )
    .await
    .map_err(action_error)?;
    if output.timed_out || output.overflow || output.code != Some(0) {
        return Err(AppError::new(
            "The Tern session could not be selected; the daemon may be unavailable.",
        ));
    }
    open_tern().await
}

pub fn validate_custom_prompt(prompt: Option<&str>) -> Result<(), AppError> {
    let Some(prompt) = prompt else {
        return Ok(());
    };
    if prompt.contains('\0') {
        return Err(AppError::new(
            "The custom request contains an invalid character.",
        ));
    }
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(AppError::new(format!(
            "The custom request exceeds {MAX_PROMPT_CHARS} characters."
        )));
    }
    Ok(())
}

/// Creates the brief, opens a Tern tab running omp on it, then renames the tab and brings Tern
/// forward. The shell command is fixed; every variable value stays a positional argument.
pub async fn launch_playbook(
    tern: &Path,
    repository_path: &Path,
    repository_name: &str,
    playbook: PlaybookId,
    custom_prompt: Option<&str>,
) -> Result<(), AppError> {
    launch_playbook_with_context(
        tern,
        repository_path,
        repository_name,
        playbook,
        custom_prompt,
        None,
    )
    .await
}

pub async fn launch_playbook_with_context(
    tern: &Path,
    target_path: &Path,
    target_name: &str,
    playbook: PlaybookId,
    custom_prompt: Option<&str>,
    workspace_context: Option<&str>,
) -> Result<(), AppError> {
    validate_custom_prompt(custom_prompt)?;
    let brief_path = write_brief(
        playbook,
        target_name,
        target_path,
        custom_prompt,
        workspace_context,
    )?;
    let mut guard = BriefGuard::new(brief_path.clone());
    let spec = new_tab_spec(tern, target_path, &brief_path)?;
    let output = run_command(spec).await.map_err(action_error)?;

    // The `new tab` JSON shape is not a contract: stdout is never trusted as proof. Only a fresh
    // inspect that binds the exact brief, cwd, shell and argv to one block authorizes a rename.
    let block_id = wait_for_brief_block(tern, target_path, &brief_path).await;
    let Some(block_id) = block_id else {
        // A nonzero exit or a timeout can still mean the daemon accepted the tab. Keep the brief
        // for a late shell, but bound its lifetime with an exact-path recovery.
        guard.keep();
        schedule_brief_cleanup(brief_path.clone());
        let reason = if output.timed_out {
            "Tern did not respond within the time limit"
        } else if output.overflow {
            "the Tern response exceeded the limit"
        } else if output.code != Some(0) {
            "Tern returned an error"
        } else {
            "Tern did not confirm block creation"
        };
        return Err(AppError::new(format!(
            "{reason}; no rename was performed. Check Tern before retrying; the temporary brief will be deleted automatically."
        )));
    };
    guard.keep();
    // The shell trap is the primary cleanup, but a confirmed block proves only that Tern
    // accepted the tab: if the shell never starts, the private brief would otherwise survive.
    // Reuse the same exact-path recovery as an indeterminate launch.
    schedule_brief_cleanup(brief_path.clone());

    let tab_name = format!("{} // {}", target_name, playbook.title());
    let rename = run_tern(
        tern,
        target_path,
        vec![
            "rename".to_string(),
            block_id.to_string(),
            tab_name,
        ],
        ACTION_TIMEOUT,
        ACTION_MAX_STDOUT,
    )
    .await;
    match rename {
        Ok(output) if output.code == Some(0) && !output.timed_out && !output.overflow => {}
        _ => {
            return Err(AppError::new(format!(
                "Tern tab created (block {block_id}) but the rename failed; check Tern before retrying."
            )));
        }
    }

    open_tern().await.map_err(|_| {
        AppError::new(format!(
            "Tern tab created (block {block_id}) but the Tern application could not be opened; check Tern before retrying."
        ))
    })
}

fn new_tab_spec(
    tern: &Path,
    repository_path: &Path,
    brief_path: &Path,
) -> Result<CommandSpec, AppError> {
    let program = tern
        .to_str()
        .ok_or_else(|| AppError::new("Tern was not found; check PATH."))?;
    let cwd = repository_path
        .to_str()
        .ok_or_else(|| AppError::new("The repository path is not valid."))?;
    let brief = brief_path
        .to_str()
        .ok_or_else(|| AppError::new("The brief path is not valid."))?;
    let mut spec = CommandSpec::new(program, repository_path.to_path_buf());
    spec.args = vec![
        "new".to_string(),
        "tab".to_string(),
        "--cwd".to_string(),
        cwd.to_string(),
        "--keep-open".to_string(),
        "--json".to_string(),
        "--".to_string(),
        AGENT_SHELL.to_string(),
        "-lc".to_string(),
        AGENT_SCRIPT.to_string(),
        "_".to_string(),
        brief.to_string(),
        AGENT_TRIGGER.to_string(),
    ];
    spec.env = base_environment();
    spec.timeout = ACTION_TIMEOUT;
    spec.max_stdout = ACTION_MAX_STDOUT;
    spec.max_stderr = ACTION_MAX_STDERR;
    Ok(spec)
}

/// Proves which block belongs to this launch. The block must be live with its matching local,
/// non-exited pane, use the same canonical directory (pane cwd first), run zsh, and carry the
/// exact fixed argv with the brief at the expected position. Several different matching ids are
/// ambiguous and prove nothing.
fn find_block_id_for_brief(json: &str, repository_path: &Path, brief: &str) -> Option<u64> {
    let inspect: InspectOutput = serde_json::from_str(json).ok()?;
    let expected_cwd = fs::canonicalize(repository_path).ok()?;
    let panes: HashMap<u64, &InspectPane> = inspect
        .panes
        .iter()
        .filter_map(|pane| pane.pane.map(|id| (id, pane)))
        .collect();
    let expected_args = ["-lc", AGENT_SCRIPT, "_", brief, AGENT_TRIGGER];
    let mut found: Option<u64> = None;
    for session in &inspect.sessions {
        for tab in &session.tabs {
            for block in &tab.blocks {
                if !block.live || !block.exited.is_null() {
                    continue;
                }
                let Some(id) = block.id.filter(|id| is_valid_block_id(*id)) else {
                    continue;
                };
                // A launch proof needs the matching live local pane, exactly like telemetry.
                let Some(pane) = panes.get(&id) else {
                    continue;
                };
                if !pane.exited.is_null() || pane_is_remote(pane) {
                    continue;
                }
                if !block.program.as_deref().is_some_and(is_zsh_program) {
                    continue;
                }
                if block.args.len() != expected_args.len()
                    || block
                        .args
                        .iter()
                        .zip(expected_args)
                        .any(|(actual, expected)| actual != expected)
                {
                    continue;
                }
                // The pane's cwd is the process truth when Tern reports it; the block cwd is
                // only a fallback for older payloads.
                let cwd = pane
                    .cwd
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .or_else(|| {
                        block
                            .cwd
                            .as_deref()
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                    });
                let Some(cwd) = cwd else {
                    continue;
                };
                let Ok(canonical) = fs::canonicalize(cwd) else {
                    continue;
                };
                if canonical != expected_cwd {
                    continue;
                }
                match found {
                    None => found = Some(id),
                    Some(existing) if existing == id => {}
                    Some(_) => return None,
                }
            }
        }
    }
    found
}

async fn wait_for_brief_block(
    tern: &Path,
    repository_path: &Path,
    brief_path: &Path,
) -> Option<u64> {
    let brief = brief_path.to_str()?;
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        if let Ok(stdout) = inspect_raw(tern, repository_path).await {
            if let Some(id) = find_block_id_for_brief(&stdout, repository_path, brief) {
                return Some(id);
            }
        }
    }
    None
}

fn action_error(error: io::Error) -> AppError {
    if error.kind() == io::ErrorKind::NotFound {
        AppError::new("Tern was not found; install it or check PATH.")
    } else {
        AppError::new("Tern could not be executed.")
    }
}

async fn open_tern() -> Result<(), AppError> {
    let mut spec = CommandSpec::new("/usr/bin/open", PathBuf::from("/"));
    spec.args = vec!["-a".to_string(), "Tern".to_string()];
    spec.env = base_environment();
    spec.timeout = Duration::from_secs(5);
    spec.max_stdout = 8 * 1024;
    spec.max_stderr = 8 * 1024;
    let output = run_command(spec).await.map_err(action_error)?;
    if output.code == Some(0) && !output.timed_out && !output.overflow {
        Ok(())
    } else {
        Err(AppError::new("The Tern application could not be opened."))
    }
}

const MAX_BRIEF_LIST_ITEMS: usize = 12;

fn sanitize_brief_inline(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "\\u{:04x}", c as u32);
            }
            '\\' | '`' | '*' | '_' | '{' | '}' | '[' | ']' | '(' | ')' | '#' | '+' | '.' | '!'
            | '|' | '>' | '~' | '-' => {
                out.push('\\');
                out.push(ch);
            }
            c => out.push(c),
        }
    }
    out
}

fn display_relative_repo(root: &Path, repository: &RepositorySummary) -> String {
    let path = Path::new(&repository.path);
    path.strip_prefix(root)
        .ok()
        .map(|relative| relative.to_string_lossy().into_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| repository.name.clone())
}

fn push_capped_list(lines: &mut Vec<String>, label: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    let shown: Vec<String> = items
        .iter()
        .take(MAX_BRIEF_LIST_ITEMS)
        .map(|item| sanitize_brief_inline(item))
        .collect();
    let suffix = if items.len() > MAX_BRIEF_LIST_ITEMS {
        format!(" (+{} more)", items.len() - MAX_BRIEF_LIST_ITEMS)
    } else {
        String::new()
    };
    lines.push(format!("- {label} ({}): {}{suffix}", items.len(), shown.join(", ")));
}

/// Builds a bounded, local, diff-free workspace summary injected into workspace-scoped briefs.
pub fn format_workspace_playbook_context(
    playbook: PlaybookId,
    root: &Path,
    repositories: &[RepositorySummary],
    non_git_folders: &[NonGitFolder],
    agents: &ActiveAgents,
) -> Option<String> {
    if !playbook.is_workspace_scoped() {
        return None;
    }
    let mut lines = Vec::new();
    match playbook {
        PlaybookId::AlignWorkspace => {
            let mut conflicts = Vec::new();
            let mut legacy_master = Vec::new();
            let mut behind = Vec::new();
            let mut detached = Vec::new();
            let mut dirty = Vec::new();
            let mut missing_agents_doc = Vec::new();
            let mut agent_branches = 0usize;
            let mut linked_worktrees = 0usize;

            for repository in repositories {
                let rel = display_relative_repo(root, repository);
                if repository.conflicts > 0 || repository.error.is_some() {
                    conflicts.push(rel.clone());
                }
                if repository.hygiene.uses_legacy_master {
                    legacy_master.push(rel.clone());
                }
                if repository.hygiene.behind_upstream {
                    behind.push(format!("{rel} (-{})", repository.behind));
                }
                if repository.hygiene.has_detached_head {
                    detached.push(rel.clone());
                }
                if repository.staged > 0
                    || repository.unstaged > 0
                    || repository.untracked > 0
                    || repository.conflicts > 0
                {
                    dirty.push(rel.clone());
                }
                if !repository.hygiene.has_agents_doc {
                    missing_agents_doc.push(rel);
                }
                if repository.is_agent_branch {
                    agent_branches += 1;
                }
                if repository.is_worktree {
                    linked_worktrees += 1;
                }
            }

            let unversioned_agent_folders: Vec<String> = agents
                .unversioned_sessions
                .iter()
                .map(|session| format!("{} ({})", session.folder_name, session.harness.label()))
                .collect();

            lines.push(format!(
                "- Repositories: {} (modified {}, agent branches {}, linked worktrees {}, active agent sessions {})",
                repositories.len(),
                dirty.len(),
                agent_branches,
                linked_worktrees,
                agents.sessions.len()
            ));
            lines.push(format!(
                "- Unversioned top-level folders: {} (with live agents: {})",
                non_git_folders.len(),
                agents.unversioned_sessions.len()
            ));
            push_capped_list(&mut lines, "Conflicts or errors", &conflicts);
            push_capped_list(&mut lines, "Legacy master", &legacy_master);
            push_capped_list(&mut lines, "Behind upstream", &behind);
            push_capped_list(&mut lines, "Detached HEAD", &detached);
            push_capped_list(
                &mut lines,
                "Unversioned folders with live agents",
                &unversioned_agent_folders,
            );
            push_capped_list(&mut lines, "Modified", &dirty);
            push_capped_list(&mut lines, "Missing AGENTS.md", &missing_agents_doc);
        }
        PlaybookId::InitStandardizedRepo => {
            lines.push(format!("- Tracked Git repositories: {}", repositories.len()));
            let live_paths: HashSet<&str> = agents
                .unversioned_sessions
                .iter()
                .map(|session| session.folder_path.as_str())
                .collect();
            let folders: Vec<String> = non_git_folders
                .iter()
                .map(|folder| {
                    if live_paths.contains(folder.path.as_str()) {
                        format!("{} (live agent)", folder.name)
                    } else {
                        folder.name.clone()
                    }
                })
                .collect();
            if folders.is_empty() {
                lines.push("- Unversioned top-level folders: none".to_string());
            } else {
                push_capped_list(&mut lines, "Unversioned top-level folders", &folders);
            }
        }
        _ => return None,
    }
    Some(lines.join("\n"))
}

fn brief_markdown(
    playbook: PlaybookId,
    target_name: &str,
    target_path: &Path,
    custom_prompt: Option<&str>,
    workspace_context: Option<&str>,
) -> String {
    let prompt = custom_prompt
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("No additional request.");
    let target_label = if playbook.is_workspace_scoped() {
        "Workspace root"
    } else {
        "Repository"
    };
    let context_block = workspace_context
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| format!("\n## Workspace summary\n{value}\n"))
        .unwrap_or_default();
    format!(
        "# Playbook brief — {title}\n\
         \n\
         ## Objective\n\
         {objective}\n\
         \n\
         ## Context\n\
         - {target_label}: {target_name}\n\
         - Path: `{path}`\n\
         - Playbook: `{playbook}`\n\
         - Harness: `omp`\n\
         \n\
         ## Constraints\n\
         - Start with inspection and planning only: do not modify any file, branch, or remote state.\n\
         - Any local or remote change requires separate and explicit authorization from the Operator.\n\
         - Do not propose or run any `git push`, reset, rebase, or deletion without explicit instruction.\n\
         - Do not disclose or copy any secret, token, key, or environment file.\n\
         \n\
         ## Validation\n\
         {validation}\n\
         {context_block}\
         \n\
         ## Custom request\n\
         {prompt}\n",
        title = playbook.title(),
        objective = playbook.objective(),
        target_name = sanitize_brief_inline(target_name),
        path = target_path.display(),
        playbook = playbook.id(),
        validation = playbook.validation(),
    )
}

fn write_brief(
    playbook: PlaybookId,
    target_name: &str,
    target_path: &Path,
    custom_prompt: Option<&str>,
    workspace_context: Option<&str>,
) -> Result<PathBuf, AppError> {
    let directory = if Path::new("/tmp").is_dir() {
        Path::new("/tmp")
    } else {
        &std::env::temp_dir()
    };
    let content = brief_markdown(
        playbook,
        target_name,
        target_path,
        custom_prompt,
        workspace_context,
    );
    write_brief_in(directory, &content)
}

fn write_brief_in(directory: &Path, content: &str) -> Result<PathBuf, AppError> {
    let mut file = tempfile::Builder::new()
        .prefix("ro-playbook-")
        .suffix(".md")
        .tempfile_in(directory)
        .map_err(|_| AppError::new("Could not create the playbook brief."))?;
    file.as_file()
        .set_permissions(fs::Permissions::from_mode(0o600))
        .map_err(|_| AppError::new("Could not secure the playbook brief."))?;
    file.write_all(content.as_bytes())
        .map_err(|_| AppError::new("Could not write the playbook brief."))?;
    file.flush()
        .map_err(|_| AppError::new("Could not write the playbook brief."))?;
    let (_file, path) = file
        .keep()
        .map_err(|_| AppError::new("Could not persist the playbook brief."))?;
    Ok(path)
}

struct BriefGuard {
    path: PathBuf,
    keep: bool,
}

impl BriefGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, keep: false }
    }

    fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for BriefGuard {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

const BRIEF_RECOVERY_DELAY: Duration = Duration::from_secs(15 * 60);

/// A confirmed launch leaves cleanup to the shell trap. When the outcome is indeterminate the
/// brief must survive long enough for a late shell to read it, but never forever: remove this
/// exact path only, never scan the directory for other sessions or users.
fn schedule_brief_cleanup(path: PathBuf) {
    schedule_brief_cleanup_after(path, BRIEF_RECOVERY_DELAY);
}

fn schedule_brief_cleanup_after(path: PathBuf, delay: Duration) {
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        let _ = fs::remove_file(&path);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Mirrors production discovery, which stores canonical repository paths.
    fn repository(id: &str, path: &Path) -> (String, PathBuf) {
        (
            id.to_string(),
            fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
        )
    }

    /// Keeps a deliberately symlinked or otherwise non-canonical path for boundary tests.
    fn raw_repository(id: &str, path: &Path) -> (String, PathBuf) {
        (id.to_string(), path.to_path_buf())
    }

    fn block(id: u64, cwd: &Path, live: bool) -> Value {
        json!({
            "id": id,
            "title": "omp",
            "cwd": cwd.to_string_lossy(),
            "program": "/bin/zsh",
            "args": [],
            "command": null,
            "live": live,
        })
    }

    fn pane(id: u64, working: Option<bool>) -> Value {
        json!({
            "pane": id,
            "program": "/bin/zsh",
            "args": [],
            "cwd": "",
            "title": "omp",
            "omp_session_file": format!("/tmp/omp/session-{id}.jsonl"),
            "quiet_ms": 10,
            "working": working,
        })
    }

    fn launch_args(brief: &str) -> Value {
        json!(["-lc", AGENT_SCRIPT, "_", brief, AGENT_TRIGGER])
    }

    fn parse(
        json: &Value,
        repositories: &[(String, PathBuf)],
    ) -> Vec<ActiveAgentSession> {
        parse_inspect(&json.to_string(), repositories).unwrap()
    }

    #[test]
    fn serializes_contract_names() {
        for (harness, expected) in [
            (HarnessKind::OmpTern, "omp"),
            (HarnessKind::Claude, "claude"),
            (HarnessKind::Codex, "codex"),
            (HarnessKind::OpenCode, "opencode"),
            (HarnessKind::Aider, "aider"),
        ] {
            assert_eq!(serde_json::to_value(harness).unwrap(), json!(expected));
            assert_eq!(
                serde_json::from_value::<HarnessKind>(json!(expected)).unwrap(),
                harness
            );
        }
        for (playbook, expected) in [
            (PlaybookId::FreeSession, "free_session"),
            (PlaybookId::RealignBranches, "realign_branches"),
            (PlaybookId::MigrateMasterToMain, "migrate_master_to_main"),
            (PlaybookId::AuditChanges, "audit_changes"),
            (PlaybookId::PrepareCommitMr, "prepare_commit_mr"),
            (PlaybookId::CreateWorktree, "create_worktree"),
            (PlaybookId::AlignWorkspace, "align_workspace"),
            (PlaybookId::InitStandardizedRepo, "init_standardized_repo"),
        ] {
            assert_eq!(serde_json::to_value(playbook).unwrap(), json!(expected));
            assert_eq!(
                serde_json::from_value::<PlaybookId>(json!(expected)).unwrap(),
                playbook
            );
        }
        assert!(PlaybookId::AlignWorkspace.is_workspace_scoped());
        assert!(PlaybookId::InitStandardizedRepo.is_workspace_scoped());
        assert!(!PlaybookId::CreateWorktree.is_workspace_scoped());
        assert!(!PlaybookId::FreeSession.is_workspace_scoped());
    }

    #[test]
    fn serializes_active_agents_camel_case() {
        let payload = ActiveAgents::new(
            true,
            vec![ActiveAgentSession {
                repository_id: "repo".to_string(),
                harness: HarnessKind::OmpTern,
                source: AgentSource::Tern,
                block_id: Some(12),
                pid: None,
                tab_name: "Repo // omp".to_string(),
                title: "omp".to_string(),
                state: AgentState::Working,
            }],
        );
        assert_eq!(
            serde_json::to_value(payload).unwrap(),
            json!({
                "ternAvailable": true,
                "sessions": [{
                    "repositoryId": "repo",
                    "harness": "omp",
                    "source": "tern",
                    "blockId": 12,
                    "tabName": "Repo // omp",
                    "title": "omp",
                    "state": "working"
                }],
                "unversionedSessions": []
            })
        );
    }

    #[test]
    fn reports_working_idle_and_unknown_states() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repos = vec![repository("repo", &repo)];
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "name": "omp",
                    "blocks": [block(1, &repo, true), block(2, &repo, true), block(3, &repo, true)]
                }]
            }],
            "panes": [pane(1, Some(true)), pane(2, Some(false)), pane(3, None)],
            "detached": []
        });
        let sessions = parse(&value, &repos);
        assert_eq!(sessions.len(), 3);
        assert_eq!(sessions[0].state, AgentState::Working);
        assert_eq!(sessions[1].state, AgentState::Idle);
        assert_eq!(sessions[2].state, AgentState::Unknown);
    }

    #[test]
    fn skips_dead_blocks_and_unmatched_panes() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repos = vec![repository("repo", &repo)];
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [block(1, &repo, false), block(2, &repo, true)]
                }]
            }],
            "panes": [pane(1, Some(true)), pane(3, Some(true))]
        });
        assert!(parse(&value, &repos).is_empty());
    }

    #[test]
    fn matches_the_deepest_nested_repository() {
        let temp = tempfile::TempDir::new().unwrap();
        let outer = temp.path().join("outer");
        let inner = outer.join("inner");
        fs::create_dir_all(inner.join("src")).unwrap();
        fs::create_dir_all(outer.join("docs")).unwrap();
        let repos = vec![repository("outer", &outer), repository("inner", &inner)];
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [
                        block(1, &inner.join("src"), true),
                        block(2, &outer.join("docs"), true)
                    ]
                }]
            }],
            "panes": [pane(1, Some(true)), pane(2, Some(true))]
        });
        let sessions = parse(&value, &repos);
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].repository_id, "inner");
        assert_eq!(sessions[1].repository_id, "outer");
    }

    #[test]
    fn rejects_cwd_outside_root_siblings_and_relative_paths() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        let sibling = temp.path().join("repo-other");
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::create_dir_all(&sibling).unwrap();
        let repos = vec![repository("repo", &repo)];
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [
                        block(1, Path::new("repo/src"), true),
                        block(2, &sibling, true),
                        block(3, Path::new("/definitely/not/a/repo"), true)
                    ]
                }]
            }],
            "panes": [pane(1, Some(true)), pane(2, Some(true)), pane(3, Some(true))]
        });
        assert!(parse(&value, &repos).is_empty());
    }

    #[test]
    fn rejects_symlink_cwd_escaping_the_workspace() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        let outside = temp.path().join("outside");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("escape")).unwrap();
        let repos = vec![repository("repo", &repo)];
        let value = json!({
            "sessions": [{
                "tabs": [{ "blocks": [block(1, &repo.join("escape"), true)] }]
            }],
            "panes": [pane(1, Some(true))]
        });
        assert!(parse(&value, &repos).is_empty());
    }

    #[test]
    fn ignores_non_omp_blocks_and_hostile_argument_paths() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repos = vec![repository("repo", &repo)];
        let shell_block = json!({
            "id": 1,
            "title": "company",
            "cwd": repo.to_string_lossy(),
            "program": "/bin/bash",
            "args": ["/usr/local/bin/omp", "/tmp/omp/notes"],
            "command": "echo omp",
            "live": true,
        });
        let value = json!({
            "sessions": [{ "tabs": [{ "blocks": [shell_block] }] }],
            "panes": [{
                "pane": 1,
                "program": "/bin/bash",
                "args": ["/usr/local/bin/omp"],
                "title": "company",
                "omp_session_file": null,
                "working": true
            }]
        });
        assert!(parse(&value, &repos).is_empty());
    }

    #[test]
    fn title_alone_is_not_an_agent_but_exact_signals_are() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repos = vec![repository("repo", &repo)];
        let title_block = json!({
            "id": 1,
            "title": "Repo omp notes",
            "cwd": repo.to_string_lossy(),
            "program": "/bin/zsh",
            "args": [],
            "command": null,
            "live": true,
        });
        let command_block = json!({
            "id": 2,
            "title": "shell",
            "cwd": repo.to_string_lossy(),
            "program": "/bin/zsh",
            "args": [],
            "command": "omp @brief.md",
            "live": true,
        });
        let program_block = json!({
            "id": 3,
            "title": "shell",
            "cwd": repo.to_string_lossy(),
            "program": "/opt/omp/bin/OMP",
            "args": [],
            "command": null,
            "live": true,
        });
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [title_block, command_block, program_block]
                }]
            }],
            "panes": [
                { "pane": 1, "program": "/bin/zsh", "args": [], "title": "Repo omp notes", "omp_session_file": null, "working": false },
                { "pane": 2, "program": "/bin/zsh", "args": [], "title": "", "omp_session_file": null, "working": true },
                { "pane": 3, "program": "/opt/omp/bin/OMP", "args": [], "title": "", "omp_session_file": null, "working": true }
            ]
        });
        let sessions = parse(&value, &repos);
        assert_eq!(sessions.len(), 2);
        assert!(sessions.iter().all(|session| session.block_id != Some(1)));
    }

    #[test]
    fn launch_signature_is_recognized_before_a_session_file_exists() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repos = vec![repository("repo", &repo)];
        let brief = "/tmp/ro-playbook-abc.md";
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [{
                        "id": 5,
                        "title": "zsh",
                        "cwd": repo.to_string_lossy(),
                        "program": "/bin/zsh",
                        "args": launch_args(brief),
                        "command": null,
                        "live": true
                    }]
                }]
            }],
            "panes": [{
                "pane": 5,
                "program": "/bin/zsh",
                "args": [],
                "title": "zsh",
                "omp_session_file": null,
                "working": true
            }]
        });
        let sessions = parse(&value, &repos);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].block_id, Some(5));
    }

    #[test]
    fn pane_cwd_is_authoritative_over_block_cwd() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        let other = temp.path().join("other");
        let outside = temp.path().join("outside");
        for path in [&repo, &other, &outside] {
            fs::create_dir_all(path).unwrap();
        }
        let repos = vec![repository("repo", &repo), repository("other", &other)];
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [
                        block(1, &repo, true),
                        block(2, &repo, true)
                    ]
                }]
            }],
            "panes": [
                { "pane": 1, "program": "/bin/zsh", "cwd": other.to_string_lossy(), "omp_session_file": "/tmp/s1", "working": true },
                { "pane": 2, "program": "/bin/zsh", "cwd": outside.to_string_lossy(), "omp_session_file": "/tmp/s2", "working": true }
            ]
        });
        let sessions = parse(&value, &repos);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].block_id, Some(1));
        assert_eq!(sessions[0].repository_id, "other");
    }

    #[test]
    fn exited_and_remote_panes_are_not_live() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repos = vec![repository("repo", &repo)];
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [
                        block(1, &repo, true),
                        block(2, &repo, true),
                        block(3, &repo, true)
                    ]
                }]
            }],
            "panes": [
                { "pane": 1, "program": "/bin/zsh", "omp_session_file": "/tmp/s1", "working": true, "exited": "2026-01-01T00:00:00Z" },
                { "pane": 2, "program": "/bin/zsh", "omp_session_file": "/tmp/s2", "working": true, "identity": { "hops": [{ "method": "ssh" }] } },
                { "pane": 3, "program": "/bin/zsh", "omp_session_file": "/tmp/s3", "working": true, "identity": { "hops": [{ "method": "local" }] } }
            ]
        });
        let sessions = parse(&value, &repos);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].block_id, Some(3));
    }

    #[test]
    fn repository_that_became_a_symlink_is_not_matched() {
        let temp = tempfile::TempDir::new().unwrap();
        let real = temp.path().join("real");
        fs::create_dir_all(&real).unwrap();
        let link = temp.path().join("linked");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let repos = vec![raw_repository("linked", &link)];
        let value = json!({
            "sessions": [{
                "tabs": [{ "blocks": [block(1, &link, true)] }]
            }],
            "panes": [pane(1, Some(true))]
        });
        assert!(parse(&value, &repos).is_empty());
    }

    #[test]
    fn rejects_repository_path_diverging_through_an_ancestor_symlink() {
        let temp = tempfile::TempDir::new().unwrap();
        let outside = temp.path().join("outside");
        let workspace = temp.path().join("workspace");
        let repo = workspace.join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(outside.join("repo")).unwrap();
        // The discovered path was canonical at scan time.
        let discovered = fs::canonicalize(&repo).unwrap();
        let repos = vec![raw_repository("repo", &discovered)];

        // Replace an ancestor, not the repository itself, with an out-of-scope symlink.
        fs::remove_dir_all(&workspace).unwrap();
        std::os::unix::fs::symlink(&outside, &workspace).unwrap();
        assert!(fs::symlink_metadata(&discovered).unwrap().is_dir());

        let value = json!({
            "sessions": [{
                "tabs": [{ "blocks": [block(1, &discovered, true)] }]
            }],
            "panes": [pane(1, Some(true))]
        });
        assert!(parse(&value, &repos).is_empty());
    }

    #[test]
    fn session_file_is_the_signal_and_never_leaks() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repos = vec![repository("repo", &repo)];
        let session_file = "/private/user/omp/session-123.jsonl";
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "name": "shell",
                    "blocks": [{
                        "id": 9,
                        "title": "bash",
                        "cwd": repo.to_string_lossy(),
                        "program": "/bin/zsh",
                        "args": [],
                        "command": null,
                        "live": true
                    }]
                }]
            }],
            "panes": [{
                "pane": 9,
                "program": "/bin/zsh",
                "args": [],
                "title": "bash",
                "omp_session_file": session_file,
                "working": true
            }],
            "detached": [{"opaque": true}]
        });
        let sessions = parse(&value, &repos);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].tab_name, "shell");
        let serialized = serde_json::to_string(&ActiveAgents::new(true, sessions)).unwrap();
        assert!(!serialized.contains(session_file));
        assert!(!serialized.contains("session-123"));
    }

    #[test]
    fn deduplicates_and_sorts_stably() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repos = vec![repository("repo", &repo)];
        let value = json!({
            "sessions": [{
                "tabs": [
                    { "name": "one", "blocks": [block(2, &repo, true)] },
                    { "name": "two", "blocks": [block(2, &repo, true), block(1, &repo, true)] }
                ]
            }],
            "panes": [pane(1, Some(false)), pane(2, Some(true))]
        });
        let mut sessions = parse(&value, &repos);
        sessions = ActiveAgents::new(true, sessions).sessions;
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].block_id, Some(1));
        assert_eq!(sessions[1].block_id, Some(2));
    }

    #[test]
    fn merges_local_agents_with_tern_priority_and_unversioned_folders() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        let non_git = temp.path().join("scratch-app");
        let outside = temp.path().join("outside");
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::create_dir_all(non_git.join("sub")).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let canonical_repo = fs::canonicalize(&repo).unwrap();
        let canonical_non_git = fs::canonicalize(&non_git).unwrap();
        let canonical_outside = fs::canonicalize(&outside).unwrap();
        let repos = vec![("repo-id".to_string(), canonical_repo.clone())];
        let folders = vec![NonGitFolder {
            name: "scratch-app".to_string(),
            path: canonical_non_git.to_string_lossy().into_owned(),
        }];

        let tern_sessions = vec![ActiveAgentSession {
            repository_id: "repo-id".to_string(),
            harness: HarnessKind::OmpTern,
            source: AgentSource::Tern,
            block_id: Some(9),
            pid: None,
            tab_name: "Repo // omp".to_string(),
            title: "omp".to_string(),
            state: AgentState::Working,
        }];

        let detected = vec![
            // Duplicate omp inside the same repo: Tern must win.
            DetectedLocalAgent {
                pid: 101,
                harness: HarnessKind::OmpTern,
                cwd: canonical_repo.clone(),
            },
            // Two claude subprocesses in the same repo: collapse to one (lowest PID).
            DetectedLocalAgent {
                pid: 205,
                harness: HarnessKind::Claude,
                cwd: canonical_repo.join("src"),
            },
            DetectedLocalAgent {
                pid: 202,
                harness: HarnessKind::Claude,
                cwd: canonical_repo.clone(),
            },
            // Codex running inside an unversioned top-level folder.
            DetectedLocalAgent {
                pid: 303,
                harness: HarnessKind::Codex,
                cwd: canonical_non_git.join("sub"),
            },
            // Out-of-scope process must be ignored.
            DetectedLocalAgent {
                pid: 404,
                harness: HarnessKind::Aider,
                cwd: canonical_outside,
            },
        ];

        let merged = merge_local_agents(true, tern_sessions, Vec::new(), &detected, &repos, &folders);
        assert!(merged.tern_available);
        assert_eq!(merged.sessions.len(), 2);
        assert_eq!(merged.sessions[0].source, AgentSource::Tern);
        assert_eq!(merged.sessions[0].harness, HarnessKind::OmpTern);
        assert_eq!(merged.sessions[0].block_id, Some(9));
        assert_eq!(merged.sessions[1].source, AgentSource::Process);
        assert_eq!(merged.sessions[1].harness, HarnessKind::Claude);
        assert_eq!(merged.sessions[1].block_id, None);
        assert_eq!(merged.sessions[1].pid, Some(202));
        assert_eq!(merged.sessions[1].state, AgentState::Unknown);

        assert_eq!(merged.unversioned_sessions.len(), 1);
        assert_eq!(merged.unversioned_sessions[0].folder_name, "scratch-app");
        assert_eq!(merged.unversioned_sessions[0].harness, HarnessKind::Codex);
        assert_eq!(merged.unversioned_sessions[0].source, AgentSource::Process);
        assert_eq!(merged.unversioned_sessions[0].pid, Some(303));
    }

    #[test]
    fn proves_block_id_with_exact_argv_cwd_and_shell() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        let other = temp.path().join("other");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&other).unwrap();
        let brief = "/tmp/ro-playbook-abc.md";
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [
                        {
                            "id": 21,
                            "cwd": repo.to_string_lossy(),
                            "program": "/bin/zsh",
                            "args": launch_args(brief),
                            "live": true
                        },
                        {
                            "id": 22,
                            "cwd": other.to_string_lossy(),
                            "program": "/bin/zsh",
                            "args": launch_args(brief),
                            "live": true
                        },
                        {
                            "id": 23,
                            "cwd": repo.to_string_lossy(),
                            "program": "/bin/bash",
                            "args": launch_args(brief),
                            "live": true
                        },
                        {
                            "id": 24,
                            "cwd": repo.to_string_lossy(),
                            "program": "/bin/zsh",
                            "args": ["-lc", AGENT_SCRIPT, "_", "/tmp/ro-playbook-abc.md.bak", AGENT_TRIGGER],
                            "live": true
                        }
                    ]
                }]
            }],
            "panes": [
                pane(21, Some(true)),
                pane(22, Some(true)),
                pane(23, Some(true)),
                pane(24, Some(true))
            ]
        });
        assert_eq!(
            find_block_id_for_brief(&value.to_string(), &repo, brief),
            Some(21)
        );
    }

    #[test]
    fn rejects_ambiguous_brief_proof() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let brief = "/tmp/ro-playbook-abc.md";
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [
                        { "id": 21, "cwd": repo.to_string_lossy(), "program": "/bin/zsh", "args": launch_args(brief), "live": true },
                        { "id": 22, "cwd": repo.to_string_lossy(), "program": "/bin/zsh", "args": launch_args(brief), "live": true }
                    ]
                }]
            }],
            "panes": [pane(21, Some(true)), pane(22, Some(true))]
        });
        assert_eq!(
            find_block_id_for_brief(&value.to_string(), &repo, brief),
            None
        );
    }

    #[test]
    fn requires_a_matching_live_local_pane_for_brief_proof() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let brief = "/tmp/ro-playbook-abc.md";
        let matching_block = |id: u64| {
            json!({
                "id": id,
                "cwd": repo.to_string_lossy(),
                "program": "/bin/zsh",
                "args": launch_args(brief),
                "live": true
            })
        };
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [
                        matching_block(31),
                        matching_block(32),
                        matching_block(33),
                        matching_block(34)
                    ]
                }]
            }],
            "panes": [
                { "pane": 32, "program": "/bin/zsh", "cwd": repo.to_string_lossy(), "working": true, "identity": { "hops": [{ "method": "ssh" }] } },
                { "pane": 33, "program": "/bin/zsh", "cwd": repo.to_string_lossy(), "working": true, "exited": "2026-01-01T00:00:00Z" },
                { "pane": 34, "program": "/bin/zsh", "cwd": repo.to_string_lossy(), "working": true }
            ]
        });
        assert_eq!(
            find_block_id_for_brief(&value.to_string(), &repo, brief),
            Some(34)
        );
    }

    #[test]
    fn pane_cwd_is_authoritative_for_brief_proof() {
        let temp = tempfile::TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        let other = temp.path().join("other");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&other).unwrap();
        let brief = "/tmp/ro-playbook-abc.md";
        let block_in = |id: u64, cwd: &Path| {
            json!({
                "id": id,
                "cwd": cwd.to_string_lossy(),
                "program": "/bin/zsh",
                "args": launch_args(brief),
                "live": true
            })
        };
        let value = json!({
            "sessions": [{
                "tabs": [{
                    "blocks": [block_in(41, &other), block_in(42, &repo)]
                }]
            }],
            "panes": [
                { "pane": 41, "program": "/bin/zsh", "cwd": repo.to_string_lossy(), "working": true },
                { "pane": 42, "program": "/bin/zsh", "cwd": other.to_string_lossy(), "working": true }
            ]
        });
        assert_eq!(
            find_block_id_for_brief(&value.to_string(), &repo, brief),
            Some(41)
        );
    }

    #[test]
    fn builds_a_fixed_shell_command_with_positional_paths() {
        let brief = Path::new("/tmp/ro-playbook-; echo pwned.md");
        let repo = Path::new("/tmp/repo with space/$(whoami)");
        let spec = new_tab_spec(Path::new("/fake/tern"), repo, brief).unwrap();
        assert_eq!(spec.program, "/fake/tern");
        assert_eq!(
            spec.args,
            vec![
                "new",
                "tab",
                "--cwd",
                "/tmp/repo with space/$(whoami)",
                "--keep-open",
                "--json",
                "--",
                "/bin/zsh",
                "-lc",
                AGENT_SCRIPT,
                "_",
                "/tmp/ro-playbook-; echo pwned.md",
                AGENT_TRIGGER,
            ]
        );
        assert!(!spec.args.iter().any(|argument| argument.contains("custom prompt")));
        assert!(!AGENT_SCRIPT.contains("repo with space"));
        assert!(AGENT_SCRIPT.contains("/bin/rm -f -- \"$1\""));
        assert!(AGENT_SCRIPT.contains("omp --approval-mode=always-ask @\"$1\" \"$2\""));
        assert_eq!(spec.cwd, repo);
    }

    #[test]
    fn validates_custom_prompt_bounds() {
        assert!(validate_custom_prompt(None).is_ok());
        assert!(validate_custom_prompt(Some("a\0b")).is_err());
        assert!(validate_custom_prompt(Some(&"a".repeat(MAX_PROMPT_CHARS))).is_ok());
        assert!(validate_custom_prompt(Some(&"a".repeat(MAX_PROMPT_CHARS + 1))).is_err());
    }

    #[test]
    fn writes_a_private_structured_brief() {
        let directory = tempfile::TempDir::new().unwrap();
        let repo = directory.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let content = brief_markdown(
            PlaybookId::PrepareCommitMr,
            "repo",
            &repo,
            Some("Do not touch the main branch."),
            None,
        );
        assert!(content.contains("## Objective"));
        assert!(content.contains("separate and explicit authorization"));
        assert!(content.contains("git push"));
        assert!(content.contains("secret"));
        assert!(content.contains("Do not touch the main branch."));
        assert!(!content.contains("token="));

        let workspace_brief = brief_markdown(
            PlaybookId::AlignWorkspace,
            "Projects",
            directory.path(),
            None,
            Some("- Repositories: 2\n- Legacy master (1): legacy-app"),
        );
        assert!(workspace_brief.contains("- Workspace root: Projects"));
        assert!(workspace_brief.contains("## Workspace summary"));
        assert!(workspace_brief.contains("Legacy master (1): legacy-app"));

        let path = write_brief_in(directory.path(), &content).unwrap();
        let metadata = fs::metadata(&path).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        let written = fs::read_to_string(&path).unwrap();
        assert_eq!(written, content);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn removes_the_brief_when_launch_never_happens() {
        let directory = tempfile::TempDir::new().unwrap();
        let path = directory.path().join("ro-playbook-test.md");
        fs::write(&path, "brief").unwrap();
        {
            let _guard = BriefGuard::new(path.clone());
        }
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn recovery_removes_only_the_indeterminate_brief() {
        let directory = tempfile::TempDir::new().unwrap();
        let interrupted = directory.path().join("ro-playbook-interrupted.md");
        let other = directory.path().join("ro-playbook-other.md");
        fs::write(&interrupted, "brief").unwrap();
        fs::write(&other, "other").unwrap();
        schedule_brief_cleanup_after(interrupted.clone(), Duration::from_millis(20));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!interrupted.exists());
        assert!(other.exists());
    }

    #[test]
    fn resolves_tern_from_absolute_path_then_home() {
        let temp = tempfile::TempDir::new().unwrap();
        let home = temp.path().join("home");
        let path_dir = temp.path().join("path-dir");
        fs::create_dir_all(home.join(".local/bin")).unwrap();
        fs::create_dir_all(&path_dir).unwrap();
        let home_tern = home.join(".local/bin/tern");
        fs::write(&home_tern, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&home_tern, fs::Permissions::from_mode(0o755)).unwrap();

        let relative = OsStr::new(".");
        let fallback = resolve_tern_from(Some(relative), Some(&home)).unwrap();
        assert_eq!(fallback, home_tern);

        let tern = path_dir.join("tern");
        fs::write(&tern, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&tern, fs::Permissions::from_mode(0o755)).unwrap();
        let from_path = resolve_tern_from(Some(path_dir.as_os_str()), Some(&home)).unwrap();
        assert_eq!(from_path, tern);
    }

    #[test]
    fn formats_workspace_playbook_context_with_escaping_and_caps() {
        use crate::contracts::RepositoryHygiene;

        let root = PathBuf::from("/tmp/ws");
        let repos = vec![
            RepositorySummary {
                id: "aaa".to_string(),
                name: "legacy-app".to_string(),
                path: "/tmp/ws/archive/legacy-app".to_string(),
                branch: "master".to_string(),
                is_agent_branch: false,
                is_worktree: false,
                worktrees: Vec::new(),
                upstream: Some("origin/master".to_string()),
                ahead: 0,
                behind: 3,
                staged: 0,
                unstaged: 1,
                untracked: 0,
                conflicts: 0,
                additions: 2,
                deletions: 1,
                last_fetch: None,
                error: None,
                activity: None,
                local_modification_estimate: None,
                warnings: Vec::new(),
                hygiene: RepositoryHygiene {
                    uses_legacy_master: true,
                    behind_upstream: true,
                    has_detached_head: false,
                    can_fast_forward: true,
                    has_agents_doc: false,
                },
            },
            RepositorySummary {
                id: "bbb".to_string(),
                name: "evil\n# heading".to_string(),
                path: "/tmp/ws/evil\n# heading".to_string(),
                branch: "HEAD".to_string(),
                is_agent_branch: false,
                is_worktree: false,
                worktrees: Vec::new(),
                upstream: None,
                ahead: 0,
                behind: 0,
                staged: 0,
                unstaged: 0,
                untracked: 0,
                conflicts: 1,
                additions: 0,
                deletions: 0,
                last_fetch: None,
                error: None,
                activity: None,
                local_modification_estimate: None,
                warnings: Vec::new(),
                hygiene: RepositoryHygiene {
                    uses_legacy_master: false,
                    behind_upstream: false,
                    has_detached_head: true,
                    can_fast_forward: false,
                    has_agents_doc: true,
                },
            },
        ];
        let folders = vec![NonGitFolder {
            name: "sandbox".to_string(),
            path: "/tmp/ws/sandbox".to_string(),
        }];
        let agents = ActiveAgents::with_unversioned(
            false,
            Vec::new(),
            vec![UnversionedAgentSession {
                folder_name: "sandbox".to_string(),
                folder_path: "/tmp/ws/sandbox".to_string(),
                harness: HarnessKind::Claude,
                source: AgentSource::Process,
                block_id: None,
                pid: Some(42),
                tab_name: "local".to_string(),
                title: "Claude Code".to_string(),
                state: AgentState::Unknown,
            }],
        );

        assert!(format_workspace_playbook_context(
            PlaybookId::CreateWorktree,
            &root,
            &repos,
            &folders,
            &agents,
        )
        .is_none());

        let align = format_workspace_playbook_context(
            PlaybookId::AlignWorkspace,
            &root,
            &repos,
            &folders,
            &agents,
        )
        .unwrap();
        assert!(align.contains("Repositories: 2"));
        assert!(align.contains("Legacy master (1): archive/legacy\\-app"));
        assert!(align.contains("Behind upstream (1): archive/legacy\\-app \\(\\-3\\)"));
        assert!(align.contains("Unversioned folders with live agents (1): sandbox \\(claude\\)"));
        assert!(!align.contains("\n# heading"));
        assert!(align.contains("evil\\n\\# heading"));

        let init = format_workspace_playbook_context(
            PlaybookId::InitStandardizedRepo,
            &root,
            &repos,
            &folders,
            &agents,
        )
        .unwrap();
        assert!(init.contains("Tracked Git repositories: 2"));
        assert!(init.contains("Unversioned top-level folders (1): sandbox \\(live agent\\)"));
    }

}
