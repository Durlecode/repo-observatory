mod playbooks;
mod tern;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use self::playbooks::{
    format_workspace_playbook_context, launch_playbook, launch_playbook_with_context,
    validate_custom_prompt,
};
pub use self::tern::{
    focus_block, inspect_active_agents, inspect_active_agents_with_folders,
    inspect_active_agents_with_scope, parse_inspect, parse_inspect_with_folders, resolve_tern,
};

pub const AGENTS_UPDATED_EVENT: &str = "observatory:agents-updated";

const ACTION_TIMEOUT: Duration = Duration::from_secs(8);
const ACTION_MAX_STDOUT: usize = 256 * 1024;
const ACTION_MAX_STDERR: usize = 32 * 1024;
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
    CleanStaleBranches,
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
            Self::CleanStaleBranches => "clean_stale_branches",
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
            Self::CleanStaleBranches => "Clean up stale branches",
            Self::AlignWorkspace => "Align workspace",
            Self::InitStandardizedRepo => "Initialize standardized repo",
        }
    }

    pub(super) fn objective(self) -> &'static str {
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
            Self::CleanStaleBranches => {
                "Inspect local branches reported as merged or whose tracked upstream is gone, propose git branch -d for strictly merged branches, and ask explicit Operator confirmation before inspecting or deleting gone or unmerged branches."
            }
            Self::AlignWorkspace => {
                "Review the local workspace alignment signals across repositories (conflicts, legacy master branches, behind upstream, detached HEAD, missing AGENTS.md, unversioned agent folders) and propose a prioritized, lossless cleanup plan."
            }
            Self::InitStandardizedRepo => {
                "Propose initializing a standardized Git repository (branch main, tailored .gitignore, concise AGENTS.md) in a new or existing unversioned folder; confirm target folder and files before creating anything."
            }
        }
    }

    pub(super) fn validation(self) -> &'static str {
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
            Self::CleanStaleBranches => {
                "Verify git status is clean, no linked worktree uses a candidate branch, and no unmerged commits would be lost before proposing any git branch -d command."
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
    /// Present only for a group-scoped query; standalone workspace agents never carry one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<crate::contracts::GroupScope>,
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
            group: None,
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
