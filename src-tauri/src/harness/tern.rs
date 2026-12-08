use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::contracts::NonGitFolder;
use crate::error::AppError;
use crate::local_agents::{self, DetectedLocalAgent};
use crate::process::{base_environment, run_command, CommandOutput, CommandSpec};

use super::{
    ActiveAgentSession, ActiveAgents, AgentSource, AgentState, HarnessKind,
    UnversionedAgentSession, ACTION_MAX_STDERR, ACTION_MAX_STDOUT, ACTION_TIMEOUT, AGENT_SCRIPT,
    AGENT_TRIGGER, MAX_JSON_SAFE_ID,
};

const INSPECT_TIMEOUT: Duration = Duration::from_secs(2);
const INSPECT_MAX_STDOUT: usize = 512 * 1024;

#[derive(Debug, Deserialize)]
pub(super) struct InspectOutput {
    #[serde(default)]
    pub(super) sessions: Vec<InspectSession>,
    #[serde(default)]
    pub(super) panes: Vec<InspectPane>,
}

#[derive(Debug, Deserialize)]
pub(super) struct InspectSession {
    #[serde(default)]
    pub(super) tabs: Vec<InspectTab>,
}

#[derive(Debug, Deserialize)]
pub(super) struct InspectTab {
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) blocks: Vec<InspectBlock>,
}

#[derive(Debug, Deserialize)]
pub(super) struct InspectBlock {
    #[serde(default)]
    pub(super) id: Option<u64>,
    #[serde(default)]
    pub(super) title: Option<String>,
    #[serde(default)]
    pub(super) cwd: Option<String>,
    #[serde(default)]
    pub(super) program: Option<String>,
    #[serde(default)]
    pub(super) args: Vec<String>,
    #[serde(default)]
    pub(super) command: Option<String>,
    #[serde(default)]
    pub(super) live: bool,
    #[serde(default)]
    pub(super) exited: Value,
}

#[derive(Debug, Deserialize)]
pub(super) struct InspectPane {
    #[serde(default)]
    pub(super) pane: Option<u64>,
    #[serde(default)]
    pub(super) program: Option<String>,
    #[serde(default)]
    pub(super) cwd: Option<String>,
    #[serde(default)]
    pub(super) omp_session_file: Option<String>,
    #[serde(default)]
    pub(super) working: Option<bool>,
    #[serde(default)]
    pub(super) exited: Value,
    #[serde(default)]
    pub(super) identity: Option<InspectIdentity>,
}

#[derive(Debug, Deserialize)]
pub(super) struct InspectIdentity {
    #[serde(default)]
    pub(super) hops: Vec<InspectHop>,
}

#[derive(Debug, Deserialize)]
pub(super) struct InspectHop {
    #[serde(default)]
    pub(super) method: Option<String>,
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
            let canonical = crate::platform::canonicalize_path(path).ok()?;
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
            let canonical = crate::platform::canonicalize_path(path).ok()?;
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

pub(super) fn is_valid_block_id(id: u64) -> bool {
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

pub(super) fn pane_is_remote(pane: &InspectPane) -> bool {
    pane.identity.as_ref().is_some_and(|identity| {
        identity
            .hops
            .iter()
            .filter_map(|hop| hop.method.as_deref())
            .any(|method| !method.eq_ignore_ascii_case("local"))
    })
}

pub(super) fn is_zsh_program(value: &str) -> bool {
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
    let canonical = crate::platform::canonicalize_path(path).ok()?;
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
    let canonical = crate::platform::canonicalize_path(path).ok()?;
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

pub(super) fn merge_local_agents(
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
    #[cfg(not(target_os = "macos"))]
    {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        let home = crate::platform::home_dir();
        resolve_tern_from(std::env::var_os("PATH").as_deref(), home.as_deref())
    }
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn resolve_tern_from(path_env: Option<&OsStr>, home: Option<&Path>) -> Option<PathBuf> {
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

#[cfg(any(target_os = "macos", test))]
fn is_executable(path: &Path) -> bool {
    crate::platform::is_executable_file(path)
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
    inspect_active_agents_with_scope(root, repositories, non_git_folders, &[root.to_path_buf()])
        .await
}

/// Uses one PID pass confined to the supplied anchors. Tern sessions still bind through
/// `repositories`, so explicit repository ids win over derived worktree paths.
pub async fn inspect_active_agents_with_scope(
    root: &Path,
    repositories: &[(String, PathBuf)],
    non_git_folders: &[NonGitFolder],
    anchors: &[PathBuf],
) -> ActiveAgents {
    let scan_anchors = anchors.to_vec();
    let local_scan =
        tokio::task::spawn_blocking(move || local_agents::scan_local_agents_in(&scan_anchors));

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

pub(super) async fn inspect_raw(tern: &Path, cwd: &Path) -> Result<String, AppError> {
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

pub(super) async fn run_tern(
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

pub(super) fn action_error(error: io::Error) -> AppError {
    if error.kind() == io::ErrorKind::NotFound {
        AppError::new("Tern was not found; install it or check PATH.")
    } else {
        AppError::new("Tern could not be executed.")
    }
}

pub(super) async fn open_tern() -> Result<(), AppError> {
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
