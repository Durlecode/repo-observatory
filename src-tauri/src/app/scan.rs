use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::Runtime;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::activity::ActivityStore;
use crate::contracts::{
    DiffMode, NonGitFolder, RepositoryDetail, RepositorySummary, Settings, WorkspaceSnapshot,
};
use crate::error::AppError;
use crate::git;
use crate::metadata::{self, Discovery, GitMetadata};
use crate::settings;
use crate::time_util::now_iso;
use crate::watcher::{self, RouteRepo};

use super::agents::agent_scope_from_inner;
use super::{AppState, Inner, RepoMetadata};

#[cfg(windows)]
const SCAN_CONCURRENCY: usize = 4;
#[cfg(not(windows))]
const SCAN_CONCURRENCY: usize = 6;
#[cfg(windows)]
const SCAN_DEADLINE: Duration = Duration::from_secs(120);
#[cfg(not(windows))]
const SCAN_DEADLINE: Duration = Duration::from_secs(30);
#[cfg(windows)]
const WATCHER_CONCURRENCY: usize = 4;
#[cfg(not(windows))]
const WATCHER_CONCURRENCY: usize = 6;
#[cfg(windows)]
const WATCHER_DEADLINE: Duration = Duration::from_secs(60);
#[cfg(not(windows))]
const WATCHER_DEADLINE: Duration = Duration::from_secs(25);
#[cfg(windows)]
const WATCHER_RESCAN_COOLDOWN: Duration = Duration::from_secs(30);
#[cfg(not(windows))]
const WATCHER_RESCAN_COOLDOWN: Duration = Duration::from_secs(5);

pub(super) struct ScanOutcome {
    pub(super) snapshot: WorkspaceSnapshot,
    pub(super) repositories: Vec<RepositorySummary>,
    pub(super) metadata: HashMap<String, RepoMetadata>,
    pub(super) non_git_folders: Vec<NonGitFolder>,
    pub(super) fingerprints: HashMap<String, String>,
    pub(super) changed_paths: HashMap<String, Vec<String>>,
    pub(super) base_warnings: Vec<String>,
}

impl<R: Runtime> AppState<R> {
    /// Runs discovery and inspections without mutating shared state. Callers hold the scan lock
    /// while they decide whether to commit, so a candidate is never exposed as a newer revision
    /// before persistence succeeds.
    pub(super) async fn scan_candidate(self: &Arc<Self>, root: PathBuf) -> ScanOutcome {
        // Startup and the first IPC refresh compete for scan_lock. Whichever wins installs the
        // watcher before discovering anything; a later initializer must not replace that watch.
        if self.watcher_generation() == 0 {
            self.restart_watcher_locked().await;
        }
        let discovery = self.discover(root.clone()).await;
        let base_warnings = self.combined_warnings(&discovery.warnings);
        let mut metadata_map: HashMap<String, RepoMetadata> = HashMap::new();
        for path in &discovery.paths {
            if let Some(meta) = discovery.metadata.get(path) {
                metadata_map.insert(
                    git::repository_id(path),
                    RepoMetadata::from_discovery(path, meta),
                );
            }
        }

        let semaphore = Arc::new(Semaphore::new(SCAN_CONCURRENCY));
        let start = Instant::now();
        let mut tasks = JoinSet::new();
        for path in &discovery.paths {
            let permit = match Arc::clone(&semaphore).acquire_owned().await {
                Ok(permit) => permit,
                Err(_) => break,
            };
            let repo = path.clone();
            let metadata = discovery.metadata.get(path).cloned();
            let activity = Arc::clone(&self.activity);
            tasks.spawn(async move {
                let _permit = permit;
                if start.elapsed() > SCAN_DEADLINE {
                    return (
                        git::failed_summary(
                            &repo,
                            "Scan deadline exceeded",
                            metadata.as_ref().map_or(false, |meta| meta.is_worktree),
                        ),
                        format!("unavailable:scan-deadline:{}", repo.to_string_lossy()),
                        Vec::new(),
                    );
                }
                inspect_one(repo, metadata, activity).await
            });
        }

        let mut summaries = Vec::with_capacity(discovery.paths.len());
        let mut fingerprints = HashMap::with_capacity(discovery.paths.len());
        let mut changed_paths = HashMap::with_capacity(discovery.paths.len());
        while let Some(joined) = tasks.join_next().await {
            if let Ok((summary, fingerprint, paths)) = joined {
                fingerprints.insert(summary.id.clone(), fingerprint);
                if !paths.is_empty() {
                    changed_paths.insert(summary.id.clone(), paths);
                }
                summaries.push(summary);
            }
        }
        let flush_activity = Arc::clone(&self.activity);
        let _ = tokio::task::spawn_blocking(move || flush_activity.flush()).await;
        let common_dirs: HashMap<String, PathBuf> = metadata_map
            .iter()
            .map(|(id, meta)| (id.clone(), meta.common_dir.clone()))
            .collect();
        crate::worktree_overlap::attach_worktree_overlaps(
            &mut summaries,
            &common_dirs,
            &changed_paths,
        );
        summaries.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.path.cmp(&right.path))
        });

        ScanOutcome {
            snapshot: WorkspaceSnapshot {
                revision: 0,
                root: Some(root.to_string_lossy().into_owned()),
                repositories: summaries.clone(),
                non_git_folders: discovery.non_git_folders.clone(),
                warnings: base_warnings.clone(),
                scanned_at: Some(now_iso()),
            },
            repositories: summaries,
            metadata: metadata_map,
            non_git_folders: discovery.non_git_folders,
            fingerprints,
            changed_paths,
            base_warnings,
        }
    }

    /// Commits a full scan. The revision advances exactly once, under the inner lock, so all
    /// concurrent readers observe either the previous or the new snapshot.
    pub(super) fn commit_scan_locked(
        &self,
        inner: &mut Inner,
        root: &Path,
        outcome: ScanOutcome,
    ) -> WorkspaceSnapshot {
        let revision = inner.revision.saturating_add(1);
        let ScanOutcome {
            mut snapshot,
            repositories,
            metadata,
            non_git_folders,
            fingerprints,
            changed_paths,
            base_warnings,
        } = outcome;
        snapshot.revision = revision;
        inner.revision = revision;
        inner.root = Some(root.to_path_buf());
        inner.snapshot = Some(snapshot.clone());
        inner.repositories = repositories
            .into_iter()
            .map(|summary| (summary.id.clone(), summary))
            .collect();
        inner.metadata = metadata;
        inner.non_git_folders = non_git_folders;
        inner.fingerprints = fingerprints;
        inner.changed_paths = changed_paths;
        inner.base_warnings = base_warnings;
        let scope = agent_scope_from_inner(inner);
        self.reconcile_agents(scope);
        self.record_full_scan_completed();
        snapshot
    }

    pub(super) fn commit_empty_locked(&self, inner: &mut Inner) -> WorkspaceSnapshot {
        let revision = inner.revision.saturating_add(1);
        let snapshot = WorkspaceSnapshot {
            revision,
            root: None,
            repositories: Vec::new(),
            non_git_folders: Vec::new(),
            warnings: Vec::new(),
            scanned_at: None,
        };
        inner.revision = revision;
        inner.root = None;
        inner.snapshot = Some(snapshot.clone());
        inner.repositories.clear();
        inner.metadata.clear();
        inner.non_git_folders.clear();
        inner.fingerprints.clear();
        inner.changed_paths.clear();
        inner.base_warnings.clear();
        self.reconcile_agents(None);
        self.clear_remote_cache();
        snapshot
    }

    async fn discover(&self, root: PathBuf) -> Discovery {
        let excluded = {
            let settings = self.settings.read().await;
            metadata::ExcludedFolders::from_values(&settings.excluded_folders)
        };
        Self::discover_excluded(root, excluded).await
    }

    async fn discover_excluded(
        root: PathBuf,
        excluded: metadata::ExcludedFolders,
    ) -> Discovery {
        match tokio::task::spawn_blocking(move || {
            metadata::discover_repositories_filtered(&root, &excluded)
        })
        .await
        {
            Ok(discovery) => discovery,
            Err(_) => Discovery {
                paths: Vec::new(),
                warnings: vec!["Could not scan the selected folder".to_string()],
                metadata: std::collections::BTreeMap::new(),
                non_git_folders: Vec::new(),
            },
        }
    }

    /// Repository ids of the workspace a pending settings patch would produce. Reuses the
    /// committed metadata when root and exclusions are unchanged; otherwise runs discovery only,
    /// never a full inspection.
    pub(super) async fn workspace_repository_ids(
        &self,
        candidate: &Settings,
        root_changed: bool,
        exclusions_changed: bool,
    ) -> HashSet<String> {
        let current_root = {
            let inner = self.inner.lock().await;
            inner.root.clone()
        };
        let candidate_root = candidate.root.as_deref().map(PathBuf::from);
        if !root_changed && !exclusions_changed {
            if current_root.is_some() && candidate_root == current_root {
                let inner = self.inner.lock().await;
                return inner.metadata.keys().cloned().collect();
            }
            return HashSet::new();
        }
        let Some(root) = candidate_root else {
            return HashSet::new();
        };
        let excluded = metadata::ExcludedFolders::from_values(&candidate.excluded_folders);
        let discovery = Self::discover_excluded(root, excluded).await;
        discovery
            .paths
            .iter()
            .map(|path| git::repository_id(path))
            .collect()
    }

    pub async fn get_workspace(self: &Arc<Self>) -> WorkspaceSnapshot {
        if let Some((snapshot, base)) = self.cached_snapshot().await {
            return self.decorate_snapshot(&snapshot, &base);
        }
        let _guard = self.scan_lock.lock().await;
        if let Some((snapshot, base)) = self.cached_snapshot().await {
            return self.decorate_snapshot(&snapshot, &base);
        }
        let root = {
            let inner = self.inner.lock().await;
            inner.root.clone()
        };
        let Some(root) = root else {
            return self.empty_snapshot().await;
        };
        let outcome = self.scan_candidate(root.clone()).await;
        let (snapshot, base) = {
            let mut inner = self.inner.lock().await;
            let snapshot = self.commit_scan_locked(&mut inner, &root, outcome);
            (snapshot, inner.base_warnings.clone())
        };
        let decorated = self.decorate_snapshot(&snapshot, &base);
        self.refresh_tray().await;
        self.sync_remote_cache().await;
        decorated
    }

    async fn activate_root_locked(
        self: &Arc<Self>,
        input: &str,
    ) -> Result<WorkspaceSnapshot, AppError> {
        let root = resolve_root(input)?;
        let root_string = root
            .to_str()
            .ok_or_else(|| AppError::new("Folder path is not valid UTF-8"))?
            .to_string();

        // Persist the candidate under the settings guard before exposing any new state. A failed
        // write therefore leaves the previous root and snapshot completely untouched.
        {
            let mut settings_guard = self.settings.write().await;
            let mut candidate = settings_guard.clone();
            settings::record_recent_root(&mut candidate.recent_roots, &root_string);
            candidate.root = Some(root_string);
            self.settings_store
                .save(&candidate)
                .map_err(|_| AppError::new("Could not persist settings"))?;
            {
                let mut inner = self.inner.lock().await;
                inner.root = Some(root.clone());
                inner.clear_workspace();
            }
            *settings_guard = candidate;
        }

        // Watch before scanning so changes during discovery are queued rather than lost.
        self.restart_watcher_locked().await;
        let outcome = self.scan_candidate(root.clone()).await;
        let (snapshot, base) = {
            let mut inner = self.inner.lock().await;
            let snapshot = self.commit_scan_locked(&mut inner, &root, outcome);
            (snapshot, inner.base_warnings.clone())
        };
        let decorated = self.decorate_snapshot(&snapshot, &base);
        self.publish_workspace(decorated.clone()).await;
        self.sync_remote_cache().await;
        Ok(decorated)
    }

    pub async fn activate_root(
        self: &Arc<Self>,
        input: &str,
    ) -> Result<WorkspaceSnapshot, AppError> {
        let _guard = self.scan_lock.lock().await;
        self.activate_root_locked(input).await
    }

    pub async fn clear_root(self: &Arc<Self>) -> Result<WorkspaceSnapshot, AppError> {
        let _guard = self.scan_lock.lock().await;
        let mut settings_guard = self.settings.write().await;
        let mut candidate = settings_guard.clone();
        candidate.root = None;
        self.settings_store
            .save(&candidate)
            .map_err(|_| AppError::new("Could not persist settings"))?;
        let snapshot = {
            let mut inner = self.inner.lock().await;
            self.commit_empty_locked(&mut inner)
        };
        *settings_guard = candidate;
        drop(settings_guard);
        self.restart_watcher_locked().await;
        self.publish_workspace(snapshot.clone()).await;
        Ok(snapshot)
    }

    pub async fn refresh_workspace(self: &Arc<Self>) -> Result<WorkspaceSnapshot, AppError> {
        let _guard = self.scan_lock.lock().await;
        let root = {
            let inner = self.inner.lock().await;
            inner.root.clone()
        };
        let Some(root) = root else {
            return Ok(self.empty_snapshot().await);
        };
        let outcome = self.scan_candidate(root.clone()).await;
        let (snapshot, base) = {
            let mut inner = self.inner.lock().await;
            let snapshot = self.commit_scan_locked(&mut inner, &root, outcome);
            (snapshot, inner.base_warnings.clone())
        };
        let decorated = self.decorate_snapshot(&snapshot, &base);
        self.publish_workspace(decorated.clone()).await;
        self.sync_remote_cache().await;
        Ok(decorated)
    }

    /// Lightweight path lookup for non-Git working-tree reads (`TreeViewer`): validates repository
    /// id and canonical confinement inside the active root on a blocking thread without scanning
    /// `.git/objects/`, `refs/`, or `logs/`.
    pub(super) async fn lookup_repository_path(&self, id: &str) -> Result<PathBuf, AppError> {
        if !git::is_repository_id(id) {
            return Err(AppError::new("Repository id is invalid"));
        }
        let root = self
            .current_root()
            .await
            .ok_or_else(|| AppError::not_found("Repository not found"))?;
        let repo_path = {
            let inner = self.inner.lock().await;
            inner
                .metadata
                .get(id)
                .map(|meta| meta.path.clone())
                .ok_or_else(|| AppError::not_found("Repository not found"))?
        };
        tokio::task::spawn_blocking(move || {
            let canonical = crate::platform::canonicalize_path(&repo_path)
                .map_err(|_| AppError::not_found("Repository folder is no longer available"))?;
            if !crate::platform::path_is_within(&root, &canonical) || !canonical.is_dir() {
                return Err(AppError::new(
                    "Repository path is outside the selected folder",
                ));
            }
            Ok(canonical)
        })
        .await
        .map_err(|_| AppError::new("Could not validate repository path"))?
    }

    pub(super) async fn lookup_metadata(&self, id: &str) -> Result<(PathBuf, GitMetadata), AppError> {
        if !git::is_repository_id(id) {
            return Err(AppError::new("Repository id is invalid"));
        }
        let root = self
            .current_root()
            .await
            .ok_or_else(|| AppError::not_found("Repository not found"))?;
        let metadata = {
            let inner = self.inner.lock().await;
            inner
                .metadata
                .get(id)
                .cloned()
                .ok_or_else(|| AppError::not_found("Repository not found"))?
        };
        if !metadata.path.starts_with(&root) {
            return Err(AppError::new(
                "Repository Git metadata is outside the selected folder",
            ));
        }
        let path_for_check = metadata.path.clone();
        let validated = tokio::task::spawn_blocking(move || {
            metadata::validate_repository_metadata_checked(&path_for_check, &root)
        })
        .await
        .map_err(|_| AppError::new("Could not validate repository Git metadata"))?
        .map_err(|error| AppError::new(error.user_message()))?;
        Ok((metadata.path, validated))
    }

    pub async fn repository_detail(
        self: &Arc<Self>,
        id: &str,
    ) -> Result<RepositoryDetail, AppError> {
        let _ = self.get_workspace().await;
        let (revision, workspace_repos) = {
            let inner = self.inner.lock().await;
            let revision = inner.snapshot.as_ref().map(|snapshot| snapshot.revision);
            let repos = inner
                .metadata
                .iter()
                .map(|(repo_id, meta)| {
                    let name = inner
                        .repositories
                        .get(repo_id)
                        .map(|summary| summary.name.clone())
                        .unwrap_or_else(|| {
                            meta.path
                                .file_name()
                                .map(|value| value.to_string_lossy().into_owned())
                                .unwrap_or_else(|| meta.path.to_string_lossy().into_owned())
                        });
                    crate::submodules::WorkspaceRepoRef {
                        id: repo_id.clone(),
                        name,
                        path: meta.path.clone(),
                        common_dir: meta.common_dir.clone(),
                    }
                })
                .collect::<Vec<_>>();
            (revision, repos)
        };
        let (path, binding) = self.lookup_metadata(id).await?;
        git::ensure_config_safe(Some(&binding)).await?;
        let git::StatusObservation {
            status,
            fingerprint,
            activity_fingerprint,
        } = git::observe_status(&path, Some(&binding)).await?;
        let inspection =
            git::inspect_observed_repository_without_submodules(&path, Some(&binding), status)
                .await?;
        let mut detail = git::assemble_repository_detail(
            inspection,
            &path,
            Some(&binding),
            &workspace_repos,
        )
        .await?;
        detail.repository.activity = self
            .activity
            .observe(&detail.repository.path, &activity_fingerprint);

        let detail_changed_paths =
            crate::worktree_overlap::extract_changed_paths(&detail.files);
        self.reinject_summary(
            &mut detail.repository,
            &fingerprint,
            detail_changed_paths,
            revision,
        )
        .await;
        Ok(detail)
    }

    async fn reinject_summary(
        &self,
        summary: &mut RepositorySummary,
        fingerprint: &str,
        changed_paths: Vec<String>,
        revision: Option<u64>,
    ) {
        let mut inner = self.inner.lock().await;
        if inner.snapshot.as_ref().map(|snapshot| snapshot.revision) != revision {
            return;
        }
        let present = inner.snapshot.as_ref().map_or(false, |snapshot| {
            snapshot
                .repositories
                .iter()
                .any(|repository| repository.id == summary.id)
        });
        if !present {
            return;
        }
        if changed_paths.is_empty() {
            inner.changed_paths.remove(&summary.id);
        } else {
            inner.changed_paths.insert(summary.id.clone(), changed_paths);
        }
        inner
            .repositories
            .insert(summary.id.clone(), summary.clone());
        inner
            .fingerprints
            .insert(summary.id.clone(), fingerprint.to_string());

        let common_dirs: HashMap<String, PathBuf> = inner
            .metadata
            .iter()
            .map(|(id, meta)| (id.clone(), meta.common_dir.clone()))
            .collect();
        let Inner {
            snapshot,
            repositories,
            changed_paths: changed_paths_map,
            ..
        } = &mut *inner;
        if let Some(snapshot) = snapshot.as_mut() {
            for repository in &mut snapshot.repositories {
                if repository.id == summary.id {
                    *repository = summary.clone();
                }
            }
            crate::worktree_overlap::attach_worktree_overlaps(
                &mut snapshot.repositories,
                &common_dirs,
                changed_paths_map,
            );
            for repository in &snapshot.repositories {
                repositories.insert(repository.id.clone(), repository.clone());
                if repository.id == summary.id {
                    summary.worktree_overlaps = repository.worktree_overlaps.clone();
                }
            }
        }
    }

    pub async fn repository_carbon_diff(
        self: &Arc<Self>,
        id: &str,
        file_path: String,
    ) -> Result<crate::contracts::CarbonDiffResult, AppError> {
        let _ = self.get_workspace().await;
        let (path, binding) = self.lookup_metadata(id).await?;
        git::ensure_config_safe(Some(&binding)).await?;
        crate::carbon::file_carbon_diff(&path, Some(&binding), &file_path).await
    }

    pub async fn repository_diff(
        self: &Arc<Self>,
        id: &str,
        mode: String,
        file_path: Option<String>,
        compare_ref: Option<String>,
    ) -> Result<crate::contracts::DiffResult, AppError> {
        let _ = self.get_workspace().await;
        let (path, binding) = self.lookup_metadata(id).await?;
        git::ensure_config_safe(Some(&binding)).await?;
        let mode = DiffMode::parse(&mode).ok_or_else(|| {
            AppError::new("Diff mode must be unstaged, staged, untracked or compare")
        })?;
        git::repository_diff(
            &path,
            Some(&binding),
            git::DiffRequest {
                mode,
                path: file_path,
                reference: compare_ref,
            },
        )
        .await
    }

    pub async fn repository_commit_graph(
        self: &Arc<Self>,
        id: &str,
        scope: Option<String>,
        limit: Option<usize>,
    ) -> Result<crate::commit_graph::CommitGraphPage, AppError> {
        let _ = self.get_workspace().await;
        let (path, binding) = self.lookup_metadata(id).await?;
        git::ensure_config_safe(Some(&binding)).await?;
        let parsed_scope = match scope.as_deref() {
            Some(value) => crate::commit_graph::CommitGraphScope::parse(value)
                .ok_or_else(|| AppError::new("Commit graph scope must be all or current"))?,
            None => crate::commit_graph::CommitGraphScope::All,
        };
        crate::commit_graph::commit_graph(&path, Some(&binding), parsed_scope, limit).await
    }

    pub async fn repository_commit_detail(
        self: &Arc<Self>,
        id: &str,
        hash: String,
    ) -> Result<crate::commit_graph::CommitDetail, AppError> {
        let _ = self.get_workspace().await;
        let (path, binding) = self.lookup_metadata(id).await?;
        git::ensure_config_safe(Some(&binding)).await?;
        crate::commit_graph::commit_detail(&path, Some(&binding), &hash).await
    }

    pub async fn repository_commit_file_diff(
        self: &Arc<Self>,
        id: &str,
        hash: String,
        file_path: String,
        previous_path: Option<String>,
    ) -> Result<crate::contracts::DiffResult, AppError> {
        let _ = self.get_workspace().await;
        let (path, binding) = self.lookup_metadata(id).await?;
        git::ensure_config_safe(Some(&binding)).await?;
        crate::commit_graph::commit_file_diff(
            &path,
            Some(&binding),
            &hash,
            &file_path,
            previous_path.as_deref(),
        )
        .await
    }

    pub async fn repository_stash_diff(
        self: &Arc<Self>,
        id: &str,
        index: usize,
    ) -> Result<crate::contracts::DiffResult, AppError> {
        let _ = self.get_workspace().await;
        let (path, binding) = self.lookup_metadata(id).await?;
        git::ensure_config_safe(Some(&binding)).await?;
        crate::stash::stash_diff(&path, Some(&binding), index).await
    }

    pub async fn handle_watcher_batch(
        self: &Arc<Self>,
        generation: u64,
        paths: Vec<PathBuf>,
        rescan: bool,
    ) {
        // Serialize routing, observations (including activity writes) and publication with scans.
        let _guard = self.scan_lock.lock().await;
        if self.watcher_generation() != generation {
            return;
        }
        if !self.settings.read().await.watch_workspace {
            return;
        }
        let Some(root) = self.current_root().await else {
            self.clear_watcher_error_if_needed(generation);
            return;
        };
        let excluded = {
            let settings = self.settings.read().await;
            metadata::ExcludedFolders::from_values(&settings.excluded_folders)
        };
        let (route_repos, metadata_map, previous_fingerprints, retry_ids, committed) = {
            let inner = self.inner.lock().await;
            let mut route_repos = Vec::with_capacity(inner.metadata.len());
            for (id, metadata) in &inner.metadata {
                route_repos.push(RouteRepo {
                    id: id.clone(),
                    path: metadata.path.clone(),
                    git_dir: metadata.git_dir.clone(),
                    common_dir: metadata.common_dir.clone(),
                });
            }
            let retry_ids: HashSet<String> = inner
                .repositories
                .iter()
                .filter(|(_, summary)| summary.error.is_some())
                .map(|(id, _)| id.clone())
                .collect();
            (
                route_repos,
                inner.metadata.clone(),
                inner.fingerprints.clone(),
                retry_ids,
                inner.snapshot.is_some(),
            )
        };
        if !committed {
            self.watcher_full_rescan_locked(root).await;
            self.note_watcher_event(generation);
            return;
        }

        // Exclusion is applied against the current repository map: a file that merely shares an
        // excluded folder's name stays a real event, and a visible worktree keeps its shared
        // metadata events even when its common directory belongs to an excluded repository.
        let mut filtered = Vec::new();
        for path in paths {
            if path.starts_with(&self.data_dir)
                || !watcher::keep_event_path(&root, &path, &excluded, &route_repos)
            {
                continue;
            }
            filtered.push(path);
        }
        if filtered.is_empty() && !rescan {
            self.clear_watcher_error_if_needed(generation);
            return;
        }
        if rescan {
            match self.remaining_full_rescan_cooldown(WATCHER_RESCAN_COOLDOWN) {
                None => {
                    self.watcher_full_rescan_locked(root).await;
                    self.note_watcher_event(generation);
                    return;
                }
                Some(remaining) => {
                    self.schedule_deferred_rescan(generation, remaining);
                    if filtered.is_empty() {
                        self.clear_watcher_error_if_needed(generation);
                        return;
                    }
                    // Continue routing the already-captured paths immediately so active
                    // repositories refresh without waiting for cooldown to expire.
                }
            }
        }

        let discovery_needed = filtered.iter().any(|path| {
            let inside_known = route_repos.iter().any(|repo| path.starts_with(&repo.path));
            let candidate_git = std::fs::symlink_metadata(path)
                .map(|metadata| metadata.is_dir())
                .unwrap_or(false)
                && std::fs::symlink_metadata(path.join(".git")).is_ok()
                && !inside_known;
            let exact_known = route_repos.iter().any(|repo| repo.path == *path);
            let missing_known = exact_known && std::fs::symlink_metadata(path).is_err();
            let lost_marker = exact_known && std::fs::symlink_metadata(path.join(".git")).is_err();
            let removed_git_marker = path.file_name() == Some(std::ffi::OsStr::new(".git"))
                && std::fs::symlink_metadata(path).is_err();
            candidate_git || missing_known || lost_marker || removed_git_marker
        });
        if discovery_needed {
            self.watcher_full_rescan_locked(root).await;
            self.note_watcher_event(generation);
            return;
        }

        let route = watcher::route_paths(&route_repos, &filtered);
        if route.rescan {
            self.watcher_full_rescan_locked(root).await;
            self.note_watcher_event(generation);
            return;
        }
        if route.ids.is_empty() {
            self.clear_watcher_error_if_needed(generation);
            return;
        }
        // Refs and worktree HEAD changes can leave a repository's status fingerprint unchanged
        // while changing the worktree list, so metadata events force inspection only for the
        // repositories that own that metadata.
        let force_ids: HashSet<String> = route
            .ids
            .iter()
            .filter(|id| {
                metadata_map.get(*id).is_some_and(|metadata| {
                    filtered.iter().any(|path| {
                        path.starts_with(&metadata.common_dir)
                            || path.starts_with(&metadata.git_dir)
                    })
                })
            })
            .cloned()
            .collect();

        let semaphore = Arc::new(Semaphore::new(WATCHER_CONCURRENCY));
        let start = Instant::now();
        let mut tasks = JoinSet::new();
        for id in route.ids {
            let Some(metadata) = metadata_map.get(&id).cloned() else {
                continue;
            };
            let permit = match Arc::clone(&semaphore).acquire_owned().await {
                Ok(permit) => permit,
                Err(_) => break,
            };
            let root = root.clone();
            let activity = Arc::clone(&self.activity);
            let previous_fingerprint = previous_fingerprints.get(&id).cloned();
            let retry = retry_ids.contains(&id);
            let force = force_ids.contains(&id);
            tasks.spawn(async move {
                let _permit = permit;
                if start.elapsed() > WATCHER_DEADLINE {
                    // Keep an already healthy repository summary intact rather than overwriting it
                    // with an unknown error state when a large watcher burst exceeds its budget.
                    if let Some(previous) = previous_fingerprint
                        .as_deref()
                        .filter(|fp| !fp.starts_with("unavailable:"))
                    {
                        return (id, None, previous.to_string(), None);
                    }
                    return (
                        id,
                        Some(git::failed_summary(
                            &metadata.path,
                            "Watcher refresh deadline exceeded",
                            metadata.is_worktree,
                        )),
                        format!(
                            "unavailable:watcher-deadline:{}",
                            metadata.path.to_string_lossy()
                        ),
                        Some(Vec::new()),
                    );
                }
                let path_for_check = metadata.path.clone();
                let root_for_check = root.clone();
                let validation = tokio::task::spawn_blocking(move || {
                    metadata::validate_repository_metadata_checked(&path_for_check, &root_for_check)
                })
                .await;
                match validation {
                    Ok(Ok(validated)) => {
                        let (summary, fingerprint, paths) = inspect_watcher_one(
                            metadata.path.clone(),
                            Some(validated),
                            activity,
                            previous_fingerprint,
                            retry,
                            force,
                        )
                        .await;
                        (id, summary, fingerprint, paths)
                    }
                    Ok(Err(error)) => (
                        id,
                        Some(git::failed_summary(
                            &metadata.path,
                            error.user_message(),
                            metadata.is_worktree,
                        )),
                        format!("unavailable:metadata:{}", metadata.path.to_string_lossy()),
                        Some(Vec::new()),
                    ),
                    Err(_) => (
                        id,
                        Some(git::failed_summary(
                            &metadata.path,
                            "Could not validate repository Git metadata",
                            metadata.is_worktree,
                        )),
                        format!("unavailable:metadata:{}", metadata.path.to_string_lossy()),
                        Some(Vec::new()),
                    ),
                }
            });
        }

        let mut updates = Vec::new();
        while let Some(joined) = tasks.join_next().await {
            if let Ok(value) = joined {
                updates.push(value);
            }
        }
        let flush_activity = Arc::clone(&self.activity);
        let _ = tokio::task::spawn_blocking(move || flush_activity.flush()).await;

        let (published, changed) = {
            let mut inner = self.inner.lock().await;
            let Some(snapshot) = inner.snapshot.clone() else {
                return;
            };
            if inner.root.as_deref() != Some(root.as_path()) {
                return;
            }
            let mut updated_by_id = HashMap::new();
            let mut informative = false;
            for (id, summary, fingerprint, paths) in updates {
                let Some(summary) = summary else {
                    continue;
                };
                if let Some(paths) = paths {
                    if paths.is_empty() {
                        inner.changed_paths.remove(&id);
                    } else {
                        inner.changed_paths.insert(id.clone(), paths);
                    }
                }
                let previous = inner.repositories.get(&id);
                let previous_fingerprint = inner.fingerprints.get(&id);
                let signature_changed = previous.map_or(true, |previous| {
                    summary_signature(previous) != summary_signature(&summary)
                });
                let fingerprint_changed =
                    previous_fingerprint.map_or(true, |previous| previous != &fingerprint);
                if !signature_changed && !fingerprint_changed {
                    continue;
                }
                informative = true;
                inner.repositories.insert(id.clone(), summary.clone());
                inner.fingerprints.insert(id.clone(), fingerprint);
                updated_by_id.insert(id, summary);
            }
            if !informative {
                drop(inner);
                self.clear_watcher_error_if_needed(generation);
                return;
            }
            let mut repositories: Vec<RepositorySummary> = snapshot
                .repositories
                .iter()
                .map(|repository| {
                    updated_by_id
                        .get(&repository.id)
                        .cloned()
                        .unwrap_or_else(|| repository.clone())
                })
                .collect();
            let common_dirs: HashMap<String, PathBuf> = inner
                .metadata
                .iter()
                .map(|(id, meta)| (id.clone(), meta.common_dir.clone()))
                .collect();
            crate::worktree_overlap::attach_worktree_overlaps(
                &mut repositories,
                &common_dirs,
                &inner.changed_paths,
            );
            let mut changed_ids: HashSet<String> = updated_by_id.keys().cloned().collect();
            for repository in &repositories {
                let overlap_changed = inner
                    .repositories
                    .get(&repository.id)
                    .map_or(false, |prev| prev.worktree_overlaps != repository.worktree_overlaps);
                if overlap_changed {
                    changed_ids.insert(repository.id.clone());
                }
                inner
                    .repositories
                    .insert(repository.id.clone(), repository.clone());
            }
            let changed: Vec<RepositorySummary> = repositories
                .iter()
                .filter(|repository| changed_ids.contains(&repository.id))
                .cloned()
                .collect();
            let revision = inner.revision.saturating_add(1);
            let next_snapshot = WorkspaceSnapshot {
                revision,
                root: snapshot.root.clone(),
                repositories,
                non_git_folders: snapshot.non_git_folders.clone(),
                warnings: snapshot.warnings.clone(),
                scanned_at: snapshot.scanned_at.clone(),
            };
            inner.revision = revision;
            inner.snapshot = Some(next_snapshot.clone());
            let base = inner.base_warnings.clone();
            (self.decorate_snapshot(&next_snapshot, &base), changed)
        };

        for summary in &changed {
            self.publish_repository(summary);
        }
        self.publish_workspace(published).await;
        self.note_watcher_event(generation);
    }

    async fn watcher_full_rescan_locked(self: &Arc<Self>, root: PathBuf) {
        let outcome = self.scan_candidate(root.clone()).await;
        let (snapshot, base) = {
            let mut inner = self.inner.lock().await;
            let snapshot = self.commit_scan_locked(&mut inner, &root, outcome);
            (snapshot, inner.base_warnings.clone())
        };
        let decorated = self.decorate_snapshot(&snapshot, &base);
        self.publish_workspace(decorated).await;
    }
}

async fn inspect_one(
    repo: PathBuf,
    metadata: Option<GitMetadata>,
    activity: Arc<ActivityStore>,
) -> (RepositorySummary, String, Vec<String>) {
    let is_worktree = metadata.as_ref().map_or(false, |meta| meta.is_worktree);
    let observation = match observe_repository_status(&repo, metadata.as_ref()).await {
        Ok(observation) => observation,
        Err(error) => {
            return (
                git::failed_summary(&repo, error.message(), is_worktree),
                format!("unavailable:{}", error.message()),
                Vec::new(),
            );
        }
    };
    let git::StatusObservation {
        status,
        fingerprint,
        activity_fingerprint,
    } = observation;
    match git::inspect_observed_repository(&repo, metadata.as_ref(), status).await {
        Ok(inspection) => {
            let paths = crate::worktree_overlap::extract_changed_paths(&inspection.files);
            let mut summary = inspection.summary;
            summary.activity =
                activity.observe_deferred(&repo.to_string_lossy(), &activity_fingerprint);
            (summary, fingerprint, paths)
        }
        Err(error) => (
            git::failed_summary(&repo, error.message(), is_worktree),
            fingerprint,
            Vec::new(),
        ),
    }
}

/// Watcher refresh: a fingerprint that still matches the last observed value is only a probe, so
/// it does not run a second inspection or advance `lastObservedAt`. Repositories with a previous
/// error are retried even when their fingerprint is unchanged.
async fn inspect_watcher_one(
    repo: PathBuf,
    metadata: Option<GitMetadata>,
    activity: Arc<ActivityStore>,
    previous_fingerprint: Option<String>,
    retry: bool,
    force: bool,
) -> (Option<RepositorySummary>, String, Option<Vec<String>>) {
    let is_worktree = metadata.as_ref().map_or(false, |meta| meta.is_worktree);
    let observation = match observe_repository_status(&repo, metadata.as_ref()).await {
        Ok(observation) => observation,
        Err(error) => {
            let fingerprint = format!("unavailable:{}", error.message());
            if !retry && !force && previous_fingerprint.as_deref() == Some(fingerprint.as_str()) {
                return (None, fingerprint, None);
            }
            return (
                Some(git::failed_summary(&repo, error.message(), is_worktree)),
                fingerprint,
                Some(Vec::new()),
            );
        }
    };
    let git::StatusObservation {
        status,
        fingerprint,
        activity_fingerprint,
    } = observation;
    if !retry && !force && previous_fingerprint.as_deref() == Some(fingerprint.as_str()) {
        return (None, fingerprint, None);
    }
    match git::inspect_observed_repository(&repo, metadata.as_ref(), status).await {
        Ok(inspection) => {
            let paths = crate::worktree_overlap::extract_changed_paths(&inspection.files);
            let mut summary = inspection.summary;
            summary.activity =
                activity.observe_deferred(&repo.to_string_lossy(), &activity_fingerprint);
            (Some(summary), fingerprint, Some(paths))
        }
        Err(error) => (
            Some(git::failed_summary(&repo, error.message(), is_worktree)),
            fingerprint,
            Some(Vec::new()),
        ),
    }
}

async fn observe_repository_status(
    repo: &Path,
    metadata: Option<&GitMetadata>,
) -> Result<git::StatusObservation, AppError> {
    git::ensure_config_safe(metadata).await?;
    git::observe_status(repo, metadata).await
}

fn summary_signature(summary: &RepositorySummary) -> String {
    serde_json::json!([
        summary.id,
        summary.name,
        summary.path,
        summary.branch,
        summary.upstream,
        summary.ahead,
        summary.behind,
        summary.staged,
        summary.unstaged,
        summary.untracked,
        summary.conflicts,
        summary.additions,
        summary.deletions,
        summary.last_fetch,
        summary.error,
        summary.warnings,
        summary.is_agent_branch,
        summary.is_worktree,
        summary.worktrees,
        summary.hygiene,
        summary.branches,
        summary.submodule_count,
        summary.submodules,
        summary.stash_count,
        summary.worktree_overlaps,
        summary
            .activity
            .as_ref()
            .map(|activity| (&activity.first_observed_at, &activity.last_changed_at)),
        summary
            .local_modification_estimate
            .as_ref()
            .map(|estimate| (&estimate.at, estimate.partial)),
    ])
    .to_string()
}

pub(super) fn resolve_root(input: &str) -> Result<PathBuf, AppError> {
    if input.trim().is_empty() {
        return Err(AppError::new("A folder path is required"));
    }
    let value = input.trim();
    if value.len() > 4_096 || value.contains('\0') {
        return Err(AppError::new("Folder path is invalid"));
    }
    if !Path::new(value).is_absolute() {
        return Err(AppError::new("Folder path must be absolute"));
    }
    let canonical = crate::platform::canonicalize_path(Path::new(value))
        .map_err(|_| AppError::not_found("Folder not found"))?;
    let metadata =
        std::fs::metadata(&canonical).map_err(|_| AppError::not_found("Folder not found"))?;
    if !metadata.is_dir() {
        return Err(AppError::new("Selected path is not a folder"));
    }
    if canonical.to_str().is_none() {
        return Err(AppError::new("Folder path is not valid UTF-8"));
    }
    Ok(canonical)
}
