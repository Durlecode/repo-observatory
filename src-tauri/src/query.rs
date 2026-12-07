use std::cmp::Reverse;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::activity;
use crate::contracts::{
    ActivityThreshold, BranchHygieneSummary, DiffResult, NonGitFolder, RepositoryActivity,
    RepositoryDetail, RepositoryHygiene, RepositorySummary, Settings, SubmoduleHygieneSummary,
};
use crate::error::AppError;
use crate::git::{self, DiffRequest};
use crate::harness::{self, ActiveAgents, AgentSource, AgentState};
use crate::metadata;
use crate::settings::SettingsStore;
use crate::time_util::{now_iso, parse_iso};

const SCAN_CONCURRENCY: usize = 6;
const LIVE_OBSERVED_WINDOW_MS: i64 = 120_000;
const MAX_QUERY_LENGTH: usize = 4_096;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverviewFilter {
    #[default]
    All,
    Dirty,
    Align,
    Agents,
    Conflicts,
}

impl OverviewFilter {
    pub fn parse(value: &str) -> Option<Self> {
        if value.eq_ignore_ascii_case("all") {
            Some(Self::All)
        } else if value.eq_ignore_ascii_case("dirty") {
            Some(Self::Dirty)
        } else if value.eq_ignore_ascii_case("align") {
            Some(Self::Align)
        } else if value.eq_ignore_ascii_case("agents") {
            Some(Self::Agents)
        } else if value.eq_ignore_ascii_case("conflicts") {
            Some(Self::Conflicts)
        } else {
            None
        }
    }

    fn matches(self, repository: &OverviewRepository) -> bool {
        match self {
            Self::All => true,
            Self::Dirty => is_modified(&repository.summary),
            Self::Align => needs_alignment(&repository.summary.hygiene),
            Self::Agents => {
                is_agent_tracked(&repository.summary, repository.active_agents > 0)
            }
            Self::Conflicts => has_conflict_or_error(&repository.summary),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewRepository {
    #[serde(flatten)]
    pub summary: RepositorySummary,
    pub relative_path: String,
    pub pinned: bool,
    pub active_agents: usize,
    pub recently_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub root: Option<String>,
    pub scanned_at: String,
    pub excluded_folders: Vec<String>,
    pub warnings: Vec<String>,
    pub total_repositories: usize,
    pub activity_threshold: ActivityThreshold,
    pub repositories: Vec<OverviewRepository>,
    #[serde(default)]
    pub non_git_folders: Vec<NonGitFolder>,
    pub active_agents: Option<ActiveAgents>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlignmentCounts {
    pub conflicts_or_errors: usize,
    pub legacy_master: usize,
    pub behind_upstream: usize,
    pub can_fast_forward: usize,
    pub detached_head: usize,
    pub agent_branches: usize,
    pub linked_worktrees: usize,
    pub dirty: usize,
    pub missing_agents_doc: usize,
    pub active_omp_sessions: usize,
    #[serde(default)]
    pub merged_branches: usize,
    #[serde(default)]
    pub gone_branches: usize,
    #[serde(default)]
    pub non_git_folders: usize,
    #[serde(default)]
    pub unversioned_agent_sessions: usize,
    #[serde(default)]
    pub outside_root_worktrees: usize,
    #[serde(default)]
    pub prunable_worktrees: usize,
    #[serde(default)]
    pub dirty_submodules: usize,
    #[serde(default)]
    pub drifted_submodules: usize,
    #[serde(default)]
    pub uninitialized_submodules: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportItem {
    pub id: String,
    pub name: String,
    pub relative_path: String,
    pub path: String,
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: i64,
    pub behind: i64,
    pub staged: u64,
    pub unstaged: u64,
    pub untracked: u64,
    pub conflicts: u64,
    pub hygiene: RepositoryHygiene,
    #[serde(default)]
    pub branches: BranchHygieneSummary,
    pub worktrees_count: usize,
    #[serde(default)]
    pub outside_root_worktrees: usize,
    #[serde(default)]
    pub prunable_worktrees: usize,
    #[serde(default)]
    pub submodule_count: usize,
    #[serde(default, skip_serializing_if = "SubmoduleHygieneSummary::is_empty")]
    pub submodules: SubmoduleHygieneSummary,
    pub is_agent_branch: bool,
    pub is_worktree: bool,
    pub pinned: bool,
    pub active_agents: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlignmentReport {
    pub root: Option<String>,
    pub scanned_at: String,
    pub excluded_folders: Vec<String>,
    pub warnings: Vec<String>,
    pub total_repositories: usize,
    pub counts: AlignmentCounts,
    pub conflicts_or_errors: Vec<ReportItem>,
    pub legacy_master: Vec<ReportItem>,
    pub behind_upstream: Vec<ReportItem>,
    pub detached_head: Vec<ReportItem>,
    pub agent_work: Vec<ReportItem>,
    pub dirty: Vec<ReportItem>,
    #[serde(default)]
    pub stale_branches: Vec<ReportItem>,
    #[serde(default)]
    pub submodule_issues: Vec<ReportItem>,
    pub missing_agents_doc: Vec<ReportItem>,
    #[serde(default)]
    pub non_git_folders: Vec<NonGitFolder>,
    pub active_agents: Option<ActiveAgents>,
}

pub struct QueryContext {
    data_dir: PathBuf,
    root: Option<PathBuf>,
    settings: Settings,
    load_warnings: Vec<String>,
}

impl QueryContext {
    /// Resolves the read-only query context. `data_dir` defaults to the application support
    /// folder and `root` overrides the stored workspace root. No file is created or modified.
    pub fn load(data_dir: Option<&Path>, root: Option<&Path>) -> Result<Self, AppError> {
        let data_dir = match data_dir {
            Some(directory) => directory.to_path_buf(),
            None => default_data_dir()?,
        };
        let settings_store = SettingsStore::new(data_dir.clone());
        let (settings, mut load_warnings) = settings_store.load();
        let root = match root {
            Some(input) => Some(resolve_root(input)?),
            None => match settings.root.as_deref() {
                Some(stored) => match resolve_root(Path::new(stored)) {
                    Ok(root) => Some(root),
                    Err(_) => {
                        load_warnings.push(
                            "The configured workspace folder was not found; no repository was analyzed"
                                .to_string(),
                        );
                        None
                    }
                },
                None => None,
            },
        };
        Ok(Self {
            data_dir,
            root,
            settings,
            load_warnings,
        })
    }

    pub async fn overview(
        &self,
        filter: OverviewFilter,
        query: Option<&str>,
        include_agents: bool,
    ) -> Result<Overview, AppError> {
        let WorkspaceScan {
            root,
            repositories: summaries,
            non_git_folders,
            agents,
            excluded_folders,
            warnings,
            scanned_at,
            activity_threshold,
        } = self.scan(include_agents).await?;
        let total_repositories = summaries.len();
        let root_path = root.as_deref();
        let pins = pin_ranks(&self.settings.pinned_repos);
        let sessions = count_sessions(agents.as_ref());
        let now = parsed_millis(&scanned_at);
        let threshold_ms = activity_threshold.duration().num_milliseconds();
        let needle = query
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_lowercase);

        let mut repositories: Vec<OverviewRepository> = summaries
            .into_iter()
            .map(|summary| {
                let active_agents = sessions.get(&summary.id).copied().unwrap_or(0);
                OverviewRepository {
                    relative_path: root_path
                        .map(|root| relative_path(root, Path::new(&summary.path)))
                        .unwrap_or_default(),
                    pinned: pins.contains_key(&summary.id),
                    active_agents,
                    recently_active: is_recently_active(&summary, now, threshold_ms),
                    summary,
                }
            })
            .collect();

        repositories.retain(|repository| filter.matches(repository));
        if let Some(needle) = needle.as_deref() {
            repositories.retain(|repository| matches_query(repository, needle));
        }
        repositories.sort_by_cached_key(|repository| {
            let summary = &repository.summary;
            (
                rank_of(&pins, &summary.id),
                Reverse(overview_severity(repository, now)),
                recency_order_key(summary, now),
                activity_rank(summary),
                summary.name.to_lowercase(),
                repository.relative_path.clone(),
                summary.id.clone(),
            )
        });

        Ok(Overview {
            root: root.map(|path| path.to_string_lossy().into_owned()),
            scanned_at,
            excluded_folders,
            warnings,
            total_repositories,
            activity_threshold,
            repositories,
            non_git_folders,
            active_agents: agents,
        })
    }

    pub async fn report(&self, include_agents: bool) -> Result<AlignmentReport, AppError> {
        let WorkspaceScan {
            root,
            repositories: summaries,
            non_git_folders,
            agents,
            excluded_folders,
            warnings,
            scanned_at,
            activity_threshold: _,
        } = self.scan(include_agents).await?;
        let total_repositories = summaries.len();
        let root_path = root.as_deref();
        let pins = pin_ranks(&self.settings.pinned_repos);
        let sessions = count_sessions(agents.as_ref());

        let mut unique_outside_root_worktrees = std::collections::HashSet::new();
        let mut unique_prunable_worktrees = std::collections::HashSet::new();
        for summary in &summaries {
            for worktree in &summary.worktrees {
                if worktree.outside_root {
                    unique_outside_root_worktrees.insert(worktree.path.clone());
                }
                if worktree.prunable {
                    unique_prunable_worktrees.insert(worktree.path.clone());
                }
            }
        }

        let items: Vec<ReportItem> = summaries
            .into_iter()
            .map(|summary| {
                let outside_root_worktrees = summary
                    .worktrees
                    .iter()
                    .filter(|worktree| worktree.outside_root)
                    .count();
                let prunable_worktrees = summary
                    .worktrees
                    .iter()
                    .filter(|worktree| worktree.prunable)
                    .count();
                ReportItem {
                    relative_path: root_path
                        .map(|root| relative_path(root, Path::new(&summary.path)))
                        .unwrap_or_default(),
                    pinned: pins.contains_key(&summary.id),
                    active_agents: sessions.get(&summary.id).copied().unwrap_or(0),
                    worktrees_count: summary.worktrees.len(),
                    outside_root_worktrees,
                    prunable_worktrees,
                    submodule_count: summary.submodule_count,
                    submodules: summary.submodules,
                    id: summary.id,
                    name: summary.name,
                    path: summary.path,
                    branch: summary.branch,
                    upstream: summary.upstream,
                    ahead: summary.ahead,
                    behind: summary.behind,
                    staged: summary.staged,
                    unstaged: summary.unstaged,
                    untracked: summary.untracked,
                    conflicts: summary.conflicts,
                    hygiene: summary.hygiene,
                    branches: summary.branches,
                    is_agent_branch: summary.is_agent_branch,
                    is_worktree: summary.is_worktree,
                    error: summary.error,
                }
            })
            .collect();

        let conflicts_or_errors = collect_report_items(
            &items,
            has_conflict_or_error_item,
            &pins,
            |item| item.conflicts as i64 + i64::from(item.error.is_some()),
        );
        let legacy_master = collect_report_items(
            &items,
            |item| item.hygiene.uses_legacy_master,
            &pins,
            |_| 0,
        );
        let behind_upstream = collect_report_items(
            &items,
            |item| item.hygiene.behind_upstream,
            &pins,
            |item| item.behind,
        );
        let detached_head = collect_report_items(
            &items,
            |item| item.hygiene.has_detached_head,
            &pins,
            |_| 0,
        );
        let agent_work = collect_report_items(
            &items,
            |item| item.is_agent_branch || item.is_worktree || item.worktrees_count > 1,
            &pins,
            |item| item.active_agents as i64 + item.worktrees_count as i64,
        );
        let dirty = collect_report_items(&items, is_modified_item, &pins, |item| {
            (item.staged + item.unstaged + item.untracked + item.conflicts) as i64
        });
        let stale_branches = collect_report_items(
            &items,
            |item| item.branches.merged_count > 0 || item.branches.gone_count > 0,
            &pins,
            |item| (item.branches.merged_count + item.branches.gone_count) as i64,
        );
        let submodule_issues = collect_report_items(
            &items,
            |item| item.submodules.has_attention(),
            &pins,
            |item| {
                (item.submodules.dirty + item.submodules.drifted + item.submodules.uninitialized)
                    as i64
            },
        );
        let missing_agents_doc = collect_report_items(&items, missing_agents_doc, &pins, |item| {
            item.active_agents as i64
        });

        let merged_branches: usize = items
            .iter()
            .map(|item| item.branches.merged_count)
            .sum();
        let gone_branches: usize = items
            .iter()
            .map(|item| item.branches.gone_count)
            .sum();
        let dirty_submodules: usize = items.iter().map(|item| item.submodules.dirty).sum();
        let drifted_submodules: usize = items.iter().map(|item| item.submodules.drifted).sum();
        let uninitialized_submodules: usize = items
            .iter()
            .map(|item| item.submodules.uninitialized)
            .sum();

        let counts = AlignmentCounts {
            conflicts_or_errors: conflicts_or_errors.len(),
            legacy_master: legacy_master.len(),
            behind_upstream: behind_upstream.len(),
            can_fast_forward: items
                .iter()
                .filter(|item| item.hygiene.can_fast_forward)
                .count(),
            detached_head: detached_head.len(),
            agent_branches: items
                .iter()
                .filter(|item| item.is_agent_branch)
                .count(),
            linked_worktrees: items.iter().filter(|item| item.is_worktree).count(),
            dirty: dirty.len(),
            missing_agents_doc: missing_agents_doc.len(),
            active_omp_sessions: agents
                .as_ref()
                .map_or(0, |agents| agents.sessions.len()),
            merged_branches,
            gone_branches,
            non_git_folders: non_git_folders.len(),
            unversioned_agent_sessions: agents
                .as_ref()
                .map_or(0, |agents| agents.unversioned_sessions.len()),
            outside_root_worktrees: unique_outside_root_worktrees.len(),
            prunable_worktrees: unique_prunable_worktrees.len(),
            dirty_submodules,
            drifted_submodules,
            uninitialized_submodules,
        };

        Ok(AlignmentReport {
            root: root.map(|path| path.to_string_lossy().into_owned()),
            scanned_at,
            excluded_folders,
            warnings,
            total_repositories,
            counts,
            conflicts_or_errors,
            legacy_master,
            behind_upstream,
            detached_head,
            agent_work,
            dirty,
            stale_branches,
            submodule_issues,
            missing_agents_doc,
            non_git_folders,
            active_agents: agents,
        })
    }

    pub async fn repo(&self, repository: &str) -> Result<RepositoryDetail, AppError> {
        let (root, candidates) = self.discovered_candidates().await?;
        let candidate = resolve_candidate(&candidates, repository)?;
        // The headless detail entry point owns the configuration preflight, so it runs once.
        let validated = resolve_discovered_metadata(&candidate.path, &root)?;
        let workspace_repos = if crate::submodules::count_submodules(&candidate.path) > 0 {
            candidates
                .iter()
                .filter_map(|other| {
                    let meta = metadata::validate_repository_metadata(&other.path, &root)?;
                    Some(crate::submodules::WorkspaceRepoRef {
                        id: other.id.clone(),
                        name: other.name.clone(),
                        path: other.path.clone(),
                        common_dir: meta.common_dir,
                    })
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut detail =
            git::repository_detail_with_workspace(&candidate.path, &validated, &workspace_repos)
                .await?;
        let (activity, warnings) = activity::load_readonly_records(&self.data_dir);
        if let Some(snapshot) = activity.get(&detail.repository.path) {
            detail.repository.activity = Some(snapshot.clone());
        }
        for warning in warnings {
            if !detail.repository.warnings.contains(&warning) {
                detail.repository.warnings.push(warning);
            }
        }
        Ok(detail)
    }

    pub async fn diff(
        &self,
        repository: &str,
        request: DiffRequest,
    ) -> Result<DiffResult, AppError> {
        let (root, candidates) = self.discovered_candidates().await?;
        let candidate = resolve_candidate(&candidates, repository)?;
        let validated = prepare_candidate(&candidate.path, &root).await?;
        git::repository_diff(&candidate.path, Some(&validated), request).await
    }

    pub async fn agents(&self) -> Result<ActiveAgents, AppError> {
        let Some(root) = self.root.clone() else {
            return Ok(ActiveAgents::default());
        };
        if !root.is_dir() {
            return Ok(ActiveAgents::default());
        }
        let discovery = discover_workspace(&root, &self.settings.excluded_folders).await?;
        let scope: Vec<(String, PathBuf)> = discovery
            .paths
            .iter()
            .map(|path| (git::repository_id(path), path.clone()))
            .collect();
        Ok(harness::inspect_active_agents_with_folders(
            &root,
            &scope,
            &discovery.non_git_folders,
        )
        .await)
    }

    async fn discovered_candidates(&self) -> Result<(PathBuf, Vec<Candidate>), AppError> {
        let root = self
            .root
            .clone()
            .ok_or_else(|| AppError::not_found("No workspace folder is configured"))?;
        if !root.is_dir() {
            return Err(AppError::not_found("The workspace folder no longer exists"));
        }
        let candidates = discover_candidates(&root, &self.settings.excluded_folders).await?;
        Ok((root, candidates))
    }

    /// Bounded discovery and inspection of the selected workspace. Individual repository
    /// failures become summaries with an error and never fail the whole snapshot.
    async fn scan(&self, include_agents: bool) -> Result<WorkspaceScan, AppError> {
        let scanned_at = now_iso();
        let Some(root) = self.root.clone() else {
            return Ok(self.scan_without_repositories(
                None,
                self.load_warnings.clone(),
                scanned_at,
                include_agents,
            ));
        };
        let mut warnings = self.load_warnings.clone();
        if !root.is_dir() {
            warnings.push(
                "The workspace folder no longer exists; no repository was analyzed".to_string(),
            );
            return Ok(self.scan_without_repositories(
                Some(root),
                warnings,
                scanned_at,
                include_agents,
            ));
        }

        let discovery = match discover_workspace(&root, &self.settings.excluded_folders).await {
            Ok(discovery) => discovery,
            Err(_) => {
                warnings.push("Folder analysis failed".to_string());
                return Ok(self.scan_without_repositories(
                    Some(root),
                    warnings,
                    scanned_at,
                    include_agents,
                ));
            }
        };
        warnings.extend(discovery.warnings.iter().cloned());

        let (activity_records, activity_warnings) =
            activity::load_readonly_records(&self.data_dir);
        warnings.extend(activity_warnings);

        // The Tern scope is only materialized when sessions are requested.
        let candidates: Option<Vec<(String, PathBuf)>> = if include_agents {
            Some(
                discovery
                    .paths
                    .iter()
                    .map(|path| (git::repository_id(path), path.clone()))
                    .collect(),
            )
        } else {
            None
        };
        let mut inputs = Vec::with_capacity(discovery.paths.len());
        for path in &discovery.paths {
            let is_worktree = discovery
                .metadata
                .get(path)
                .map_or(false, |metadata| metadata.is_worktree);
            inputs.push((path.clone(), is_worktree));
        }
        let total = inputs.len();

        let semaphore = Arc::new(Semaphore::new(SCAN_CONCURRENCY));
        let mut tasks = JoinSet::new();
        for (path, is_worktree) in inputs {
            let permit = match Arc::clone(&semaphore).acquire_owned().await {
                Ok(permit) => permit,
                Err(_) => break,
            };
            let workspace_root = root.clone();
            tasks.spawn(async move {
                let _permit = permit;
                let validated = match prepare_candidate(&path, &workspace_root).await {
                    Ok(validated) => validated,
                    Err(error) => {
                        return git::failed_summary(&path, error.message(), is_worktree);
                    }
                };
                match git::inspect_repository(&path, Some(&validated)).await {
                    Ok(inspection) => inspection.summary,
                    Err(error) => {
                        git::failed_summary(&path, error.message(), is_worktree)
                    }
                }
            });
        }

        let mut repositories = Vec::with_capacity(total);
        while let Some(joined) = tasks.join_next().await {
            if let Ok(summary) = joined {
                repositories.push(summary);
            }
        }
        for summary in &mut repositories {
            summary.activity = activity_records.get(&summary.path).cloned();
        }

        let agents = match candidates {
            Some(candidates) => Some(
                harness::inspect_active_agents_with_folders(
                    &root,
                    &candidates,
                    &discovery.non_git_folders,
                )
                .await,
            ),
            None => None,
        };

        Ok(WorkspaceScan {
            root: Some(root),
            repositories,
            non_git_folders: discovery.non_git_folders,
            agents,
            excluded_folders: self.settings.excluded_folders.clone(),
            warnings,
            scanned_at,
            activity_threshold: self.settings.activity_threshold,
        })
    }

    fn scan_without_repositories(
        &self,
        root: Option<PathBuf>,
        warnings: Vec<String>,
        scanned_at: String,
        include_agents: bool,
    ) -> WorkspaceScan {
        WorkspaceScan {
            root,
            repositories: Vec::new(),
            non_git_folders: Vec::new(),
            agents: if include_agents {
                Some(ActiveAgents::default())
            } else {
                None
            },
            excluded_folders: self.settings.excluded_folders.clone(),
            warnings,
            scanned_at,
            activity_threshold: self.settings.activity_threshold,
        }
    }
}

struct WorkspaceScan {
    root: Option<PathBuf>,
    repositories: Vec<RepositorySummary>,
    non_git_folders: Vec<NonGitFolder>,
    agents: Option<ActiveAgents>,
    excluded_folders: Vec<String>,
    warnings: Vec<String>,
    scanned_at: String,
    activity_threshold: ActivityThreshold,
}

#[derive(Debug, Clone)]
struct Candidate {
    id: String,
    path: PathBuf,
    relative: String,
    name: String,
}

fn default_data_dir() -> Result<PathBuf, AppError> {
    crate::platform::default_app_data_dir()
        .ok_or_else(|| AppError::new("The application data directory could not be found"))
}

fn resolve_root(input: &Path) -> Result<PathBuf, AppError> {
    let value = input
        .to_str()
        .ok_or_else(|| AppError::new("The folder path is not valid UTF-8"))?;
    if value.trim().is_empty() {
        return Err(AppError::new("A folder path is required"));
    }
    if value.len() > 4_096 || value.contains('\0') {
        return Err(AppError::new("The folder path is invalid"));
    }
    if !input.is_absolute() {
        return Err(AppError::new("The folder path must be absolute"));
    }
    let canonical = crate::platform::canonicalize_path(input)
        .map_err(|_| AppError::not_found("Folder not found"))?;
    let metadata =
        fs::metadata(&canonical).map_err(|_| AppError::not_found("Folder not found"))?;
    if !metadata.is_dir() {
        return Err(AppError::new("The selected path is not a folder"));
    }
    if canonical.to_str().is_none() {
        return Err(AppError::new("The folder path is not valid UTF-8"));
    }
    Ok(canonical)
}

async fn discover_workspace(
    root: &Path,
    excluded_folders: &[String],
) -> Result<metadata::Discovery, AppError> {
    let excluded = metadata::ExcludedFolders::from_values(excluded_folders);
    let discovery_root = root.to_path_buf();
    tokio::task::spawn_blocking(move || {
        metadata::discover_repositories_filtered(&discovery_root, &excluded)
    })
    .await
    .map_err(|_| AppError::new("Folder analysis failed"))
}

async fn discover_candidates(
    root: &Path,
    excluded_folders: &[String],
) -> Result<Vec<Candidate>, AppError> {
    let discovery = discover_workspace(root, excluded_folders).await?;
    Ok(discovery
        .paths
        .iter()
        .map(|path| Candidate {
            id: git::repository_id(path),
            path: path.clone(),
            relative: relative_path(root, path),
            name: path
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned()),
        })
        .collect())
}

/// Re-resolves the discovered path and requires the same canonical identity before any Git read.
/// A path replaced by a symlink, inside or outside the workspace, is refused instead of being
/// rebound to another repository; the existing TOCTOU window after this check is unchanged.
fn resolve_discovered_metadata(
    path: &Path,
    root: &Path,
) -> Result<metadata::GitMetadata, AppError> {
    let canonical = crate::platform::canonicalize_path(path)
        .map_err(|_| AppError::new("The repository is no longer accessible"))?;
    if canonical != path {
        return Err(AppError::new(
            "The repository path changed since discovery",
        ));
    }
    metadata::validate_repository_metadata(&canonical, root).ok_or_else(|| {
        AppError::new("The repository's Git metadata is outside the selected folder")
    })
}

async fn prepare_candidate(
    path: &Path,
    root: &Path,
) -> Result<metadata::GitMetadata, AppError> {
    let metadata = resolve_discovered_metadata(path, root)?;
    git::ensure_config_safe(Some(&metadata)).await?;
    Ok(metadata)
}

fn relative_path(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let mut parts = Vec::new();
    for component in relative.components() {
        if let Component::Normal(value) = component {
            parts.push(value.to_string_lossy());
        }
    }
    parts.join("/")
}

/// Resolves a repository from the discovered candidates. Ids win, then an exact relative path,
/// then an exact case-sensitive name, then a case-insensitive Unicode name when unambiguous.
/// A one-segment name that is also a top-level relative path resolves to the path, so `./name`
/// always selects the top-level repository; nested duplicates require `parent/name` or the id.
fn resolve_candidate<'a>(
    candidates: &'a [Candidate],
    query: &str,
) -> Result<&'a Candidate, AppError> {
    if query.is_empty() || query.len() > MAX_QUERY_LENGTH || query.chars().any(char::is_control) {
        return Err(AppError::new("Invalid repository reference"));
    }
    if git::is_repository_id(query) {
        if let Some(candidate) = candidates.iter().find(|candidate| candidate.id == query) {
            return Ok(candidate);
        }
    }

    if query == "." {
        return candidates
            .iter()
            .find(|candidate| candidate.relative.is_empty())
            .ok_or_else(|| AppError::not_found("No repository at the selected root"));
    }

    let path_like = query.starts_with("./") || query.contains('/');
    if path_like {
        let normalized = normalize_query_path(query).ok_or_else(|| {
            AppError::new("Invalid repository path; use a simple relative path")
        })?;
        let matched: Vec<&Candidate> = candidates
            .iter()
            .filter(|candidate| candidate.relative == normalized)
            .collect();
        return match matched.len() {
            0 => Err(not_found_error()),
            1 => Ok(matched[0]),
            _ => Err(ambiguous_error(&matched)),
        };
    }

    if let Some(candidate) = candidates
        .iter()
        .find(|candidate| candidate.relative == query)
    {
        return Ok(candidate);
    }

    let exact: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| candidate.name == query)
        .collect();
    match exact.len() {
        0 => {}
        1 => return Ok(exact[0]),
        _ => return Err(ambiguous_error(&exact)),
    }

    let folded = query.to_lowercase();
    let insensitive: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| candidate.name.to_lowercase() == folded)
        .collect();
    match insensitive.len() {
        0 => Err(not_found_error()),
        1 => Ok(insensitive[0]),
        _ => Err(ambiguous_error(&insensitive)),
    }
}

fn normalize_query_path(query: &str) -> Option<String> {
    let mut value = query;
    while let Some(rest) = value.strip_prefix("./") {
        value = rest;
    }
    if value.is_empty()
        || value.starts_with('/')
        || value.contains('\\')
        || value.chars().any(char::is_control)
    {
        return None;
    }
    let mut segments = Vec::new();
    for segment in value.split('/') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.eq_ignore_ascii_case(".git")
        {
            return None;
        }
        segments.push(segment);
    }
    Some(segments.join("/"))
}

const MAX_SUGGESTIONS: usize = 5;

fn not_found_error() -> AppError {
    AppError::not_found("Repository not found")
}

fn ambiguous_error(matches: &[&Candidate]) -> AppError {
    let mut listed: Vec<String> = matches
        .iter()
        .take(MAX_SUGGESTIONS)
        .map(|candidate| {
            let label = if candidate.relative.is_empty() {
                ".".to_string()
            } else {
                clean_text(&candidate.relative)
            };
            format!("{label} ({})", candidate.id)
        })
        .collect();
    listed.sort();
    let remaining = matches.len().saturating_sub(MAX_SUGGESTIONS);
    let suffix = if remaining > 0 {
        format!(" and {remaining} more")
    } else {
        String::new()
    };
    AppError::new(format!(
        "Several repositories match the reference; specify the id or a relative path: {}{suffix}.",
        listed.join(", ")
    ))
}

fn pin_ranks(pinned: &[String]) -> HashMap<String, usize> {
    let mut ranks = HashMap::with_capacity(pinned.len());
    for (index, id) in pinned.iter().enumerate() {
        ranks.entry(id.clone()).or_insert(index);
    }
    ranks
}

fn rank_of(pins: &HashMap<String, usize>, id: &str) -> usize {
    pins.get(id).copied().unwrap_or(usize::MAX)
}

fn parsed_millis(value: &str) -> Option<i64> {
    parse_iso(value).map(|date| date.timestamp_millis())
}

fn changed_millis(summary: &RepositorySummary) -> Option<i64> {
    summary
        .activity
        .as_ref()
        .and_then(|activity| activity.last_changed_at.as_deref())
        .and_then(parsed_millis)
}

fn recency_millis(summary: &RepositorySummary) -> Option<i64> {
    if let Some(changed) = changed_millis(summary) {
        return Some(changed);
    }
    if summary.error.is_some() {
        return None;
    }
    summary
        .local_modification_estimate
        .as_ref()
        .and_then(|estimate| parsed_millis(&estimate.at))
}

/// A future timestamp is not a usable activity signal: it is treated as unknown rather than
/// sorting ahead of real observations.
fn bounded_recency(summary: &RepositorySummary, now: Option<i64>) -> Option<i64> {
    let value = recency_millis(summary)?;
    match now {
        Some(now) if value > now => None,
        _ => Some(value),
    }
}

fn recency_order_key(summary: &RepositorySummary, now: Option<i64>) -> i64 {
    match bounded_recency(summary, now) {
        Some(value) => value.saturating_neg(),
        None => i64::MAX,
    }
}

/// Matches the radar's dated > inspected > missing activity priority.
fn activity_rank(summary: &RepositorySummary) -> u8 {
    if recency_millis(summary).is_some() {
        0
    } else if summary.activity.is_some() || summary.local_modification_estimate.is_some() {
        1
    } else {
        2
    }
}

fn is_recently_active(
    summary: &RepositorySummary,
    now: Option<i64>,
    threshold_ms: i64,
) -> bool {
    let (Some(now), Some(changed)) = (now, bounded_recency(summary, now)) else {
        return false;
    };
    now - changed < threshold_ms
}

fn count_sessions(agents: Option<&ActiveAgents>) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    if let Some(agents) = agents {
        for session in &agents.sessions {
            *counts.entry(session.repository_id.clone()).or_insert(0) += 1;
        }
    }
    counts
}

fn is_modified(summary: &RepositorySummary) -> bool {
    summary.staged + summary.unstaged + summary.untracked > 0 || summary.conflicts > 0
}

fn is_modified_item(item: &ReportItem) -> bool {
    item.staged + item.unstaged + item.untracked > 0 || item.conflicts > 0
}

fn needs_alignment(hygiene: &RepositoryHygiene) -> bool {
    hygiene.uses_legacy_master || hygiene.behind_upstream || hygiene.has_detached_head
}

fn has_conflict_or_error(summary: &RepositorySummary) -> bool {
    summary.conflicts > 0 || summary.error.is_some()
}

fn has_conflict_or_error_item(item: &ReportItem) -> bool {
    item.conflicts > 0 || item.error.is_some()
}

fn is_agent_tracked(summary: &RepositorySummary, has_session: bool) -> bool {
    has_session || summary.is_agent_branch || summary.is_worktree || summary.worktrees.len() > 1
}

fn missing_agents_doc(item: &ReportItem) -> bool {
    // An inspection error leaves hygiene at its defaults: never report a missing document
    // that was not actually observed.
    item.error.is_none() && !item.hygiene.has_agents_doc
}

fn matches_query(repository: &OverviewRepository, needle: &str) -> bool {
    let summary = &repository.summary;
    [
        summary.name.as_str(),
        summary.id.as_str(),
        summary.path.as_str(),
        summary.branch.as_str(),
        repository.relative_path.as_str(),
    ]
    .into_iter()
    .chain(summary.upstream.as_deref())
    .any(|value| value.to_lowercase().contains(needle))
}

fn overview_severity(repository: &OverviewRepository, now: Option<i64>) -> u8 {
    let live = matches!((now, changed_millis(&repository.summary)), (Some(now), Some(changed))
        if changed <= now && now - changed < LIVE_OBSERVED_WINDOW_MS);
    // Conflicts outrank a live signal, matching the radar's operational priority.
    if has_conflict_or_error(&repository.summary) {
        4
    } else if live {
        3
    } else if is_modified(&repository.summary) {
        2
    } else if repository.summary.ahead > 0 || repository.summary.behind > 0 {
        1
    } else {
        0
    }
}

fn report_severity(item: &ReportItem) -> u8 {
    if has_conflict_or_error_item(item) {
        2
    } else if is_modified_item(item) {
        1
    } else {
        0
    }
}

fn collect_report_items(
    items: &[ReportItem],
    predicate: impl Fn(&ReportItem) -> bool,
    pins: &HashMap<String, usize>,
    signal: impl Fn(&ReportItem) -> i64,
) -> Vec<ReportItem> {
    let mut selected: Vec<ReportItem> = items
        .iter()
        .filter(|item| predicate(item))
        .cloned()
        .collect();
    selected.sort_by_cached_key(|item| {
        (
            rank_of(pins, &item.id),
            Reverse(report_severity(item)),
            signal(item).saturating_neg(),
            item.name.to_lowercase(),
            item.relative_path.clone(),
            item.id.clone(),
        )
    });
    selected
}

fn clean_text(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_control() {
                if matches!(character, '\n' | '\r' | '\t') {
                    ' '
                } else {
                    '\u{FFFD}'
                }
            } else {
                character
            }
        })
        .collect()
}

fn threshold_label(threshold: ActivityThreshold) -> &'static str {
    match threshold {
        ActivityThreshold::OneHour => "1 h",
        ActivityThreshold::OneDay => "24 h",
        ActivityThreshold::SevenDays => "7 d",
    }
}

fn state_text(summary: &RepositorySummary) -> String {
    if summary.error.is_some() {
        return "inspection error".to_string();
    }
    if is_modified(summary) {
        format!(
            "{} staged, {} unstaged, {} untracked, {} conflicts",
            summary.staged, summary.unstaged, summary.untracked, summary.conflicts
        )
    } else {
        "clean".to_string()
    }
}

fn alignment_text(hygiene: &RepositoryHygiene) -> String {
    let mut signals = Vec::new();
    if hygiene.uses_legacy_master {
        signals.push("legacy master".to_string());
    }
    if hygiene.behind_upstream {
        signals.push("behind upstream".to_string());
    }
    if hygiene.can_fast_forward {
        signals.push("local fast-forward possible".to_string());
    }
    if hygiene.has_detached_head {
        signals.push("detached HEAD".to_string());
    }
    if signals.is_empty() {
        "aligned".to_string()
    } else {
        signals.join("; ")
    }
}

fn activity_text(activity: Option<&RepositoryActivity>) -> String {
    match activity {
        Some(activity) => format!(
            "first observed {}, last observed {}, last change {}",
            clean_text(&activity.first_observed_at),
            clean_text(&activity.last_observed_at),
            activity
                .last_changed_at
                .as_deref()
                .map(clean_text)
                .unwrap_or_else(|| "none".to_string())
        ),
        None => "unknown".to_string(),
    }
}

fn agent_state_label(state: AgentState) -> &'static str {
    match state {
        AgentState::Working => "working",
        AgentState::Idle => "idle",
        AgentState::Unknown => "unknown",
    }
}

pub fn format_overview(overview: &Overview) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "# Overview\n");
    let _ = writeln!(
        output,
        "- Root: {}",
        overview
            .root
            .as_deref()
            .map(clean_text)
            .unwrap_or_else(|| "none".to_string())
    );
    let _ = writeln!(output, "- Scanned: {}", clean_text(&overview.scanned_at));
    let _ = writeln!(output, "- Repositories: {}", overview.total_repositories);
    let _ = writeln!(
        output,
        "- Repositories shown: {}",
        overview.repositories.len()
    );
    let _ = writeln!(
        output,
        "- Activity threshold: {}",
        threshold_label(overview.activity_threshold)
    );
    match &overview.active_agents {
        Some(agents) => {
            let _ = writeln!(
                output,
                "- Active agents: {} session(s){}",
                agents.sessions.len(),
                if agents.tern_available {
                    ""
                } else {
                    " (Tern unavailable)"
                }
            );
        }
        None => {
            let _ = writeln!(output, "- Active agents: not queried");
        }
    }
    if !overview.excluded_folders.is_empty() {
        let _ = writeln!(
            output,
            "- Excluded folders: {}",
            overview
                .excluded_folders
                .iter()
                .map(|value| clean_text(value))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }

    if !overview.warnings.is_empty() {
        let _ = writeln!(output, "\n## Warnings\n");
        for warning in &overview.warnings {
            let _ = writeln!(output, "- {}", clean_text(warning));
        }
    }

    let _ = writeln!(
        output,
        "\n## Repositories ({})\n",
        overview.repositories.len()
    );
    if overview.repositories.is_empty() {
        let _ = writeln!(output, "_No repositories._");
        return output;
    }
    for repository in &overview.repositories {
        let summary = &repository.summary;
        let _ = writeln!(output, "### {}", clean_text(&summary.name));
        let _ = writeln!(
            output,
            "- Path: `{}`",
            clean_text(&repository.relative_path)
        );
        let _ = writeln!(output, "- ID: `{}`", summary.id);
        let _ = writeln!(
            output,
            "- Branch: `{}`{}",
            clean_text(&summary.branch),
            summary
                .upstream
                .as_deref()
                .map(|upstream| format!(" (upstream `{}`)", clean_text(upstream)))
                .unwrap_or_default()
        );
        let _ = writeln!(output, "- State: {}", state_text(summary));
        let _ = writeln!(
            output,
            "- Alignment: {}{}",
            alignment_text(&summary.hygiene),
            if summary.hygiene.has_agents_doc || summary.error.is_some() {
                ""
            } else {
                "; AGENTS.md missing"
            }
        );
        let _ = writeln!(
            output,
            "- Worktrees: {}{}",
            summary.worktrees.len(),
            if summary.is_worktree {
                " (linked worktree)"
            } else {
                ""
            }
        );
        let _ = writeln!(output, "- Active agents: {}", repository.active_agents);
        let _ = writeln!(
            output,
            "- Recently active: {}",
            if repository.recently_active {
                "yes"
            } else {
                "no"
            }
        );
        if repository.pinned {
            let _ = writeln!(output, "- Pinned: yes");
        }
        if let Some(error) = summary.error.as_deref() {
            let _ = writeln!(output, "- Error: {}", clean_text(error));
        }
    }
    if !overview.non_git_folders.is_empty() {
        let _ = writeln!(
            output,
            "\n## Unversioned folders ({})\n",
            overview.non_git_folders.len()
        );
        for folder in &overview.non_git_folders {
            let _ = writeln!(
                output,
                "- `{}` (`{}`)",
                clean_text(&folder.name),
                clean_text(&folder.path)
            );
        }
    }
    output
}

pub fn format_report(report: &AlignmentReport) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "# Alignment report\n");
    let _ = writeln!(
        output,
        "- Root: {}",
        report
            .root
            .as_deref()
            .map(clean_text)
            .unwrap_or_else(|| "none".to_string())
    );
    let _ = writeln!(output, "- Scanned: {}", clean_text(&report.scanned_at));
    let _ = writeln!(output, "- Repositories: {}", report.total_repositories);
    match &report.active_agents {
        Some(agents) => {
            let _ = writeln!(
                output,
                "- Active agents: {} session(s){}",
                agents.sessions.len(),
                if agents.tern_available {
                    ""
                } else {
                    " (Tern unavailable)"
                }
            );
        }
        None => {
            let _ = writeln!(output, "- Active agents: not queried");
        }
    }

    if !report.warnings.is_empty() {
        let _ = writeln!(output, "\n## Warnings\n");
        for warning in &report.warnings {
            let _ = writeln!(output, "- {}", clean_text(warning));
        }
    }

    let counts = &report.counts;
    let _ = writeln!(output, "\n## Counts\n");
    let _ = writeln!(
        output,
        "- Conflicts or errors: {}",
        counts.conflicts_or_errors
    );
    let _ = writeln!(output, "- Legacy master: {}", counts.legacy_master);
    let _ = writeln!(output, "- Behind upstream: {}", counts.behind_upstream);
    let _ = writeln!(
        output,
        "- Local fast-forward possible: {}",
        counts.can_fast_forward
    );
    let _ = writeln!(output, "- Detached HEAD: {}", counts.detached_head);
    let _ = writeln!(output, "- Agent branches: {}", counts.agent_branches);
    let _ = writeln!(
        output,
        "- Linked worktrees: {}",
        counts.linked_worktrees
    );
    let _ = writeln!(output, "- Modified repositories: {}", counts.dirty);
    let _ = writeln!(
        output,
        "- Missing AGENTS.md: {}",
        counts.missing_agents_doc
    );
    let _ = writeln!(
        output,
        "- Active omp sessions: {}",
        counts.active_omp_sessions
    );
    let _ = writeln!(
        output,
        "- Merged local branches: {}",
        counts.merged_branches
    );
    let _ = writeln!(
        output,
        "- Upstream gone branches: {}",
        counts.gone_branches
    );
    if counts.outside_root_worktrees > 0 {
        let _ = writeln!(
            output,
            "- Outside-root worktrees: {}",
            counts.outside_root_worktrees
        );
    }
    if counts.prunable_worktrees > 0 {
        let _ = writeln!(output, "- Prunable worktrees: {}", counts.prunable_worktrees);
    }
    if counts.dirty_submodules > 0
        || counts.drifted_submodules > 0
        || counts.uninitialized_submodules > 0
    {
        let _ = writeln!(
            output,
            "- Submodule issues: {} dirty, {} drifted, {} uninitialized",
            counts.dirty_submodules, counts.drifted_submodules, counts.uninitialized_submodules
        );
    }

    write_report_list(
        &mut output,
        "Conflicts or errors",
        &report.conflicts_or_errors,
    );
    write_report_list(&mut output, "Legacy master", &report.legacy_master);
    write_report_list(&mut output, "Behind upstream", &report.behind_upstream);
    write_report_list(&mut output, "Detached HEAD", &report.detached_head);
    write_report_list(&mut output, "Agent work", &report.agent_work);
    write_report_list(&mut output, "Modified repositories", &report.dirty);
    write_report_list(&mut output, "Stale branches", &report.stale_branches);
    if !report.submodule_issues.is_empty() {
        write_report_list(&mut output, "Submodule issues", &report.submodule_issues);
    }
    write_report_list(
        &mut output,
        "Missing AGENTS.md",
        &report.missing_agents_doc,
    );
    if !report.non_git_folders.is_empty() {
        let _ = writeln!(
            output,
            "\n## Unversioned folders ({})\n",
            report.non_git_folders.len()
        );
        for folder in &report.non_git_folders {
            let _ = writeln!(
                output,
                "- `{}` (`{}`)",
                clean_text(&folder.name),
                clean_text(&folder.path)
            );
        }
    }
    output
}

fn write_report_list(output: &mut String, title: &str, items: &[ReportItem]) {
    let _ = writeln!(output, "\n## {} ({})\n", title, items.len());
    if items.is_empty() {
        let _ = writeln!(output, "_None._");
        return;
    }
    for item in items {
        let mut line = format!(
            "- **{}** (`{}`) — branch `{}`",
            clean_text(&item.name),
            clean_text(&item.relative_path),
            clean_text(&item.branch)
        );
        if let Some(upstream) = item.upstream.as_deref() {
            let _ = write!(line, " (upstream `{}`)", clean_text(upstream));
        }
        if let Some(error) = item.error.as_deref() {
            let _ = write!(line, " — error: {}", clean_text(error));
        } else {
            let _ = write!(
                line,
                " — {} staged, {} unstaged, {} untracked, {} conflicts",
                item.staged, item.unstaged, item.untracked, item.conflicts
            );
        }
        if item.ahead > 0 || item.behind > 0 {
            let _ = write!(line, " — ahead {}, behind {}", item.ahead, item.behind);
        }
        if item.is_agent_branch {
            let _ = write!(line, " — agent branch");
        }
        if item.is_worktree {
            let _ = write!(line, " — linked worktree");
        }
        if item.worktrees_count > 1 {
            let _ = write!(line, " — {} worktrees", item.worktrees_count);
        }
        if item.outside_root_worktrees > 0 {
            let _ = write!(line, " ({} outside root)", item.outside_root_worktrees);
        }
        if item.prunable_worktrees > 0 {
            let _ = write!(line, " ({} prunable)", item.prunable_worktrees);
        }
        if item.active_agents > 0 {
            let _ = write!(line, " — {} agent session(s)", item.active_agents);
        }
        if item.branches.merged_count > 0 || item.branches.gone_count > 0 {
            let _ = write!(
                line,
                " — {} merged, {} upstream gone ({} local)",
                item.branches.merged_count, item.branches.gone_count, item.branches.local_count
            );
        }
        if item.submodules.has_attention() {
            let mut sub_parts = Vec::new();
            if item.submodules.dirty > 0 {
                sub_parts.push(format!("{} dirty", item.submodules.dirty));
            }
            if item.submodules.drifted > 0 {
                sub_parts.push(format!("{} drifted", item.submodules.drifted));
            }
            if item.submodules.uninitialized > 0 {
                sub_parts.push(format!("{} uninitialized", item.submodules.uninitialized));
            }
            let _ = write!(
                line,
                " — submodules ({} total): {}",
                item.submodules.total,
                sub_parts.join(", ")
            );
        }
        if item.pinned {
            let _ = write!(line, " — pinned");
        }
        let _ = writeln!(output, "{line}");
    }
}

pub fn format_repo(detail: &RepositoryDetail) -> String {
    let repository = &detail.repository;
    let mut output = String::new();
    let _ = writeln!(output, "# {}\n", clean_text(&repository.name));
    let _ = writeln!(output, "- ID: `{}`", repository.id);
    let _ = writeln!(output, "- Path: `{}`", clean_text(&repository.path));
    let _ = writeln!(
        output,
        "- Branch: `{}`{}",
        clean_text(&repository.branch),
        repository
            .upstream
            .as_deref()
            .map(|upstream| format!(" (upstream `{}`)", clean_text(upstream)))
            .unwrap_or_default()
    );
    let _ = writeln!(
        output,
        "- Ahead / behind: {} / {}",
        repository.ahead, repository.behind
    );
    let _ = writeln!(
        output,
        "- Staged / unstaged / untracked / conflicts: {} / {} / {} / {}",
        repository.staged,
        repository.unstaged,
        repository.untracked,
        repository.conflicts
    );
    let _ = writeln!(
        output,
        "- Alignment: {}{}",
        alignment_text(&repository.hygiene),
        if repository.hygiene.has_agents_doc || repository.error.is_some() {
            ""
        } else {
            "; AGENTS.md missing"
        }
    );
    let _ = writeln!(
        output,
        "- Worktrees: {}{}",
        repository.worktrees.len(),
        if repository.is_worktree {
            " (linked worktree)"
        } else {
            ""
        }
    );
    let _ = writeln!(
        output,
        "- Activity: {}",
        activity_text(repository.activity.as_ref())
    );
    if let Some(fetch) = repository.last_fetch.as_deref() {
        let _ = writeln!(output, "- Last fetch: {}", clean_text(fetch));
    }
    if let Some(error) = repository.error.as_deref() {
        let _ = writeln!(output, "- Error: {}", clean_text(error));
    }
    for warning in &repository.warnings {
        let _ = writeln!(output, "- Warning: {}", clean_text(warning));
    }

    let _ = writeln!(output, "\n## Files ({})\n", detail.files.len());
    if detail.files.is_empty() {
        let _ = writeln!(output, "_No modified files._");
    } else {
        for file in &detail.files {
            let _ = writeln!(
                output,
                "- `{}` — {} — +{} −{}{}{}{}",
                clean_text(&file.path),
                clean_text(&file.status),
                file.additions,
                file.deletions,
                if file.staged { " — staged" } else { "" },
                if file.unstaged { " — unstaged" } else { "" },
                if file.conflicted { " — conflicted" } else { "" }
            );
        }
    }

    let _ = writeln!(
        output,
        "\n## Local branches ({}{})\n",
        detail.branches.len(),
        if detail.branches_truncated { "+" } else { "" }
    );
    if detail.branches.is_empty() {
        let _ = writeln!(output, "_No local branches._");
    } else {
        let base_label = detail.branches_base_ref.as_deref();
        for branch in &detail.branches {
            let mut line = format!(
                "- `{}` (`{}`)",
                clean_text(&branch.name),
                clean_text(&branch.short_hash)
            );
            if branch.is_current {
                let _ = write!(line, " [current]");
            }
            if branch.merged_into_base {
                if let Some(base) = base_label {
                    let _ = write!(line, " [merged into {}]", clean_text(base));
                } else {
                    let _ = write!(line, " [merged]");
                }
            }
            if branch.upstream_gone {
                let _ = write!(line, " [upstream gone]");
            }
            if branch.is_agent_branch {
                let _ = write!(line, " [agent]");
            }
            if let Some(worktree_path) = branch.worktree_path.as_deref() {
                let _ = write!(line, " [worktree `{}`]", clean_text(worktree_path));
            }
            if let Some(upstream) = branch.upstream.as_deref() {
                let _ = write!(line, " — upstream `{}`", clean_text(upstream));
                if branch.ahead > 0 || branch.behind > 0 {
                    let _ = write!(line, " (+{}, -{})", branch.ahead, branch.behind);
                }
            }
            if let Some(committed_at) = branch.committed_at.as_deref() {
                let _ = write!(line, " ({})", clean_text(committed_at));
            }
            let _ = writeln!(output, "{line}");
        }
    }

    let _ = writeln!(output, "\n## References ({})\n", detail.refs.len());
    if detail.refs.is_empty() {
        let _ = writeln!(output, "_No references._");
    } else {
        for reference in &detail.refs {
            let _ = writeln!(output, "- `{}`", clean_text(reference));
        }
    }

    if !detail.submodules.is_empty() {
        let _ = writeln!(
            output,
            "\n## Submodules ({}{})\n",
            detail.submodules.len(),
            if detail.submodules_truncated { "+" } else { "" }
        );
        for submodule in &detail.submodules {
            let state = match submodule.state {
                crate::contracts::SubmoduleState::Clean => "clean",
                crate::contracts::SubmoduleState::Dirty => "dirty",
                crate::contracts::SubmoduleState::Drifted => "drifted",
                crate::contracts::SubmoduleState::Uninitialized => "uninitialized",
            };
            let mut line = format!("- `{}` [{}]", clean_text(&submodule.path), state);
            if let Some(commit) = submodule
                .checked_out_commit
                .as_deref()
                .or(submodule.expected_commit.as_deref())
            {
                let short: String = commit.chars().take(7).collect();
                let _ = write!(line, " (`{short}`)");
            }
            if let Some(branch) = submodule.branch.as_deref() {
                let _ = write!(line, " on `{}`", clean_text(branch));
            }
            if let Some(linked_name) = submodule.linked_repository_name.as_deref() {
                let _ = write!(
                    line,
                    " — linked to workspace repo `{}`{}",
                    clean_text(linked_name),
                    if submodule.behind_linked_head {
                        " (differs from root HEAD)"
                    } else {
                        ""
                    }
                );
            }
            let _ = writeln!(output, "{line}");
        }
    }

    let commits = &detail.commits;
    if !commits.ahead.is_empty() {
        let _ = writeln!(
            output,
            "\n## Commits ahead ({}{})\n",
            commits.ahead.len(),
            if commits.ahead_truncated { "+" } else { "" }
        );
        for commit in &commits.ahead {
            let _ = writeln!(
                output,
                "- `{}` {} — {} ({})",
                clean_text(&commit.short_hash),
                clean_text(&commit.subject),
                clean_text(&commit.author),
                clean_text(&commit.authored_at)
            );
        }
    }
    if !commits.behind.is_empty() {
        let _ = writeln!(
            output,
            "\n## Commits behind ({}{})\n",
            commits.behind.len(),
            if commits.behind_truncated { "+" } else { "" }
        );
        for commit in &commits.behind {
            let _ = writeln!(
                output,
                "- `{}` {} — {} ({})",
                clean_text(&commit.short_hash),
                clean_text(&commit.subject),
                clean_text(&commit.author),
                clean_text(&commit.authored_at)
            );
        }
    }
    let _ = writeln!(output, "\n## Recent commits ({})\n", commits.recent.len());
    if commits.recent.is_empty() {
        let _ = writeln!(output, "_No commits._");
    } else {
        for commit in &commits.recent {
            let _ = writeln!(
                output,
                "- `{}` {} — {} ({})",
                clean_text(&commit.short_hash),
                clean_text(&commit.subject),
                clean_text(&commit.author),
                clean_text(&commit.authored_at)
            );
        }
    }
    output
}

pub fn format_agents(agents: &ActiveAgents) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "# Active agents\n");
    let _ = writeln!(
        output,
        "- Tern: {}",
        if agents.tern_available {
            "available"
        } else {
            "unavailable"
        }
    );
    let _ = writeln!(output, "- Sessions: {}", agents.sessions.len());
    if !agents.unversioned_sessions.is_empty() {
        let _ = writeln!(
            output,
            "- Unversioned folder sessions: {}",
            agents.unversioned_sessions.len()
        );
    }

    let _ = writeln!(output, "\n## Sessions\n");
    if agents.sessions.is_empty() {
        let _ = writeln!(output, "_No active sessions._");
    } else {
        for session in &agents.sessions {
            let identity = match (session.source, session.block_id, session.pid) {
                (AgentSource::Tern, Some(block_id), _) => format!("Block `{block_id}`"),
                (AgentSource::Process, _, Some(pid)) => format!("PID `{pid}`"),
                _ => "Local".to_string(),
            };
            let _ = writeln!(
                output,
                "- {} — harness `{}` — repository `{}` — state {} — tab {} — {}",
                identity,
                session.harness.label(),
                clean_text(&session.repository_id),
                agent_state_label(session.state),
                clean_text(&session.tab_name),
                clean_text(&session.title)
            );
        }
    }

    if !agents.unversioned_sessions.is_empty() {
        let _ = writeln!(output, "\n## Unversioned folders\n");
        for session in &agents.unversioned_sessions {
            let identity = match (session.source, session.block_id, session.pid) {
                (AgentSource::Tern, Some(block_id), _) => format!("Block `{block_id}`"),
                (AgentSource::Process, _, Some(pid)) => format!("PID `{pid}`"),
                _ => "Local".to_string(),
            };
            let _ = writeln!(
                output,
                "- {} — harness `{}` — folder `{}` (`{}`) — state {} — {}",
                identity,
                session.harness.label(),
                clean_text(&session.folder_name),
                clean_text(&session.folder_path),
                agent_state_label(session.state),
                clean_text(&session.title)
            );
        }
    }
    output
}
