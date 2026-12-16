use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NonGitFolder {
    pub name: String,
    pub path: String,
}

/// Shared IPC contract. Rust emits lower camel case, matching the former TypeScript contract.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSnapshot {
    /// Strictly monotonic state-commit counter. Reads that do not commit reuse the current value.
    pub revision: u64,
    pub root: Option<String>,
    pub repositories: Vec<RepositorySummary>,
    #[serde(default)]
    pub non_git_folders: Vec<NonGitFolder>,
    pub warnings: Vec<String>,
    pub scanned_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryActivity {
    pub first_observed_at: String,
    pub last_observed_at: String,
    pub last_changed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalModificationEstimate {
    pub at: String,
    pub partial: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub path: String,
    pub branch: Option<String>,
    pub head: String,
    pub is_main: bool,
    pub is_bare: bool,
    pub is_detached: bool,
    #[serde(default)]
    pub prunable: bool,
    #[serde(default)]
    pub outside_root: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SubmoduleState {
    Clean,
    Dirty,
    Drifted,
    Uninitialized,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubmoduleInfo {
    pub name: String,
    pub path: String,
    pub expected_commit: Option<String>,
    pub checked_out_commit: Option<String>,
    pub branch: Option<String>,
    pub state: SubmoduleState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_repository_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_repository_name: Option<String>,
    #[serde(default)]
    pub behind_linked_head: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubmoduleHygieneSummary {
    pub total: usize,
    pub dirty: usize,
    pub drifted: usize,
    pub uninitialized: usize,
}

impl SubmoduleHygieneSummary {
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    pub fn has_attention(&self) -> bool {
        self.dirty > 0 || self.drifted > 0 || self.uninitialized > 0
    }
}

fn is_zero_usize(value: &usize) -> bool {
    *value == 0
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BranchHygieneSummary {
    pub local_count: usize,
    pub merged_count: usize,
    pub gone_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalBranchInfo {
    pub name: String,
    pub short_hash: String,
    pub upstream: Option<String>,
    pub upstream_gone: bool,
    pub ahead: u64,
    pub behind: u64,
    pub committed_at: Option<String>,
    pub is_current: bool,
    pub is_agent_branch: bool,
    pub merged_into_base: bool,
    pub worktree_path: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryHygiene {
    pub uses_legacy_master: bool,
    pub behind_upstream: bool,
    pub has_detached_head: bool,
    pub can_fast_forward: bool,
    pub has_agents_doc: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredCommand {
    pub name: String,
    pub command: String,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectStack {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_manager: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frameworks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<DeclaredCommand>,
    #[serde(default)]
    pub scripts_truncated: bool,
}

impl ProjectStack {
    pub fn is_empty(&self) -> bool {
        self.package_manager.is_none() && self.frameworks.is_empty() && self.scripts.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StashInfo {
    pub index: usize,
    pub reference: String,
    pub short_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeOverlap {
    pub sibling_id: String,
    pub sibling_name: String,
    pub sibling_branch: String,
    pub paths: Vec<String>,
    pub total_paths: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RepositorySummary {
    pub id: String,
    pub name: String,
    pub path: String,
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: i64,
    pub behind: i64,
    pub staged: u64,
    pub unstaged: u64,
    pub untracked: u64,
    pub conflicts: u64,
    pub additions: u64,
    pub deletions: u64,
    pub last_fetch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub activity: Option<RepositoryActivity>,
    pub local_modification_estimate: Option<LocalModificationEstimate>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub is_agent_branch: bool,
    pub is_worktree: bool,
    pub worktrees: Vec<WorktreeInfo>,
    pub hygiene: RepositoryHygiene,
    #[serde(default)]
    pub branches: BranchHygieneSummary,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub submodule_count: usize,
    #[serde(default, skip_serializing_if = "SubmoduleHygieneSummary::is_empty")]
    pub submodules: SubmoduleHygieneSummary,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub stash_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worktree_overlaps: Vec<WorktreeOverlap>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_path: Option<String>,
    pub status: String,
    pub staged: bool,
    pub unstaged: bool,
    pub untracked: bool,
    pub conflicted: bool,
    pub additions: u64,
    pub deletions: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommitInfo {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author: String,
    pub authored_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryCommits {
    pub recent: Vec<CommitInfo>,
    pub ahead: Vec<CommitInfo>,
    pub behind: Vec<CommitInfo>,
    pub ahead_truncated: bool,
    pub behind_truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryDetail {
    pub repository: RepositorySummary,
    pub files: Vec<FileChange>,
    pub refs: Vec<String>,
    #[serde(default)]
    pub commits: RepositoryCommits,
    #[serde(default)]
    pub branches: Vec<LocalBranchInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branches_base_ref: Option<String>,
    #[serde(default)]
    pub branches_truncated: bool,
    #[serde(default)]
    pub submodules: Vec<SubmoduleInfo>,
    #[serde(default)]
    pub submodules_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<ProjectStack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stashes: Vec<StashInfo>,
    #[serde(default)]
    pub stashes_truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiffResult {
    pub patch: String,
    pub binary: bool,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CarbonDiffResult {
    pub net_diff: DiffResult,
    pub staged_added: usize,
    pub staged_removed: usize,
    pub unstaged_added: usize,
    pub unstaged_removed: usize,
    pub net_added: usize,
    pub net_removed: usize,
    pub cancelled_lines: usize,
    pub fully_cancelled: bool,
    pub indeterminate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffMode {
    #[serde(rename = "unstaged")]
    Unstaged,
    #[serde(rename = "staged")]
    Staged,
    #[serde(rename = "untracked")]
    Untracked,
    #[serde(rename = "compare")]
    Compare,
}

impl DiffMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "unstaged" => Some(Self::Unstaged),
            "staged" => Some(Self::Staged),
            "untracked" => Some(Self::Untracked),
            "compare" => Some(Self::Compare),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityThreshold {
    #[serde(rename = "1h")]
    OneHour,
    #[serde(rename = "24h")]
    OneDay,
    #[serde(rename = "7d")]
    SevenDays,
}

impl Default for ActivityThreshold {
    fn default() -> Self {
        Self::OneDay
    }
}

impl ActivityThreshold {
    pub fn duration(self) -> chrono::Duration {
        match self {
            Self::OneHour => chrono::Duration::hours(1),
            Self::OneDay => chrono::Duration::hours(24),
            Self::SevenDays => chrono::Duration::days(7),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[serde(rename = "system")]
    System,
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "light")]
    Light,
}

impl Default for Theme {
    fn default() -> Self {
        Self::System
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RadarSort {
    Priority,
    Recent,
    Name,
}

impl Default for RadarSort {
    fn default() -> Self {
        Self::Priority
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EditorPreference {
    Auto,
    Antigravity,
    Cursor,
    Zed,
    Vscode,
    Intellij,
}

impl Default for EditorPreference {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledEditor {
    pub id: EditorPreference,
    pub name: String,
    pub installed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaybookTarget {
    Tern,
    Clipboard,
    Terminal,
}

impl Default for PlaybookTarget {
    fn default() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::Tern
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self::Clipboard
        }
    }
}

/// A named repository group rooted at its own local workspace folder. `repos` is the ordered
/// explicit member list of repository paths relative to `root`; an empty list has no members.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoGroup {
    pub id: String,
    pub name: String,
    pub root: String,
    #[serde(default)]
    pub repos: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSubmoduleConsumer {
    pub repository_id: String,
    pub repository_name: String,
    pub relative_path: String,
    pub submodule_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_out_commit: Option<String>,
    pub state: SubmoduleState,
    #[serde(default)]
    pub behind_linked_head: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedSubmoduleMismatch {
    pub submodule_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_repository_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_repository_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_head_commit: Option<String>,
    #[serde(default)]
    pub commits_diverge_between_consumers: bool,
    #[serde(default)]
    pub differs_from_linked_head: bool,
    #[serde(default)]
    pub consumers: Vec<GroupSubmoduleConsumer>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupConsistencySummary {
    #[serde(default)]
    pub distinct_branches: Vec<String>,
    #[serde(default)]
    pub branches_aligned: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_submodule_mismatches: Vec<SharedSubmoduleMismatch>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupScope {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub configured_repos: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_repos: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_repos: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consistency: Option<GroupConsistencySummary>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupsList {
    #[serde(default)]
    pub root: Option<String>,
    #[serde(default)]
    pub groups: Vec<RepoGroup>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub root: Option<String>,
    pub show_tray_icon: bool,
    pub activity_threshold: ActivityThreshold,
    pub theme: Theme,
    pub radar_sort: RadarSort,
    pub preferred_editor: EditorPreference,
    pub playbook_target: PlaybookTarget,
    pub recent_roots: Vec<String>,
    pub excluded_folders: Vec<String>,
    pub pinned_repos: Vec<String>,
    #[serde(default)]
    pub repo_groups: Vec<RepoGroup>,
    pub watch_workspace: bool,
    pub detect_local_agents: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            root: None,
            show_tray_icon: true,
            activity_threshold: ActivityThreshold::OneDay,
            theme: Theme::System,
            radar_sort: RadarSort::Priority,
            preferred_editor: EditorPreference::Auto,
            playbook_target: PlaybookTarget::default(),
            recent_roots: Vec::new(),
            excluded_folders: Vec::new(),
            pinned_repos: Vec::new(),
            repo_groups: Vec::new(),
            watch_workspace: true,
            detect_local_agents: true,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    #[serde(default, deserialize_with = "deserialize_optional_option")]
    pub root: Option<Option<String>>,
    pub show_tray_icon: Option<bool>,
    pub activity_threshold: Option<ActivityThreshold>,
    pub theme: Option<Theme>,
    pub radar_sort: Option<RadarSort>,
    pub preferred_editor: Option<EditorPreference>,
    pub playbook_target: Option<PlaybookTarget>,
    #[serde(default)]
    pub excluded_folders: Option<Vec<String>>,
    #[serde(default)]
    pub pinned_repos: Option<Vec<String>>,
    #[serde(default)]
    pub repo_groups: Option<Vec<RepoGroup>>,
    pub watch_workspace: Option<bool>,
    pub detect_local_agents: Option<bool>,
}

/// Distinguishes an absent field (outer None) from an explicit JSON null (Some(None)).
fn deserialize_optional_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WatcherStatus {
    pub active: bool,
    pub watching_root: Option<String>,
    pub last_event_at: Option<String>,
    pub error: Option<String>,
}

impl Default for WatcherStatus {
    fn default() -> Self {
        Self {
            active: false,
            watching_root: None,
            last_event_at: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoUpdatedPayload {
    pub repository: RepositorySummary,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SelectRepoPayload {
    pub id: String,
}
