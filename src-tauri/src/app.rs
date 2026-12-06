use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Runtime, State, Wry};
use tokio::sync::{Mutex, RwLock, Semaphore};
use tokio::task::JoinSet;

use crate::activity::ActivityStore;
use crate::contracts::{
    DiffMode, InstalledEditor, NonGitFolder, RepoUpdatedPayload, RepositoryDetail,
    RepositorySummary, Settings, SettingsPatch, WatcherStatus, WorkspaceSnapshot,
};
use crate::editor;
use crate::error::AppError;
use crate::fs_util::create_private_dir;
use crate::git;
use crate::harness::{
    self, ActiveAgents, AgentSource, HarnessKind, PlaybookId, AGENTS_UPDATED_EVENT,
};
use crate::metadata::{self, Discovery, GitMetadata};
use crate::settings::{self, SettingsStore};
use crate::time_util::now_iso;
use crate::tray;
use crate::watcher::{self, RouteRepo};

const SCAN_CONCURRENCY: usize = 6;
const SCAN_DEADLINE: Duration = Duration::from_secs(30);
const WATCHER_CONCURRENCY: usize = 6;

#[derive(Debug, Clone)]
pub struct RepoMetadata {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    pub is_worktree: bool,
}

impl RepoMetadata {
    fn from_discovery(path: &Path, metadata: &GitMetadata) -> Self {
        Self {
            path: path.to_path_buf(),
            git_dir: metadata.git_dir.clone(),
            common_dir: metadata.common_dir.clone(),
            is_worktree: metadata.is_worktree,
        }
    }
}

struct Inner {
    root: Option<PathBuf>,
    revision: u64,
    snapshot: Option<WorkspaceSnapshot>,
    repositories: HashMap<String, RepositorySummary>,
    metadata: HashMap<String, RepoMetadata>,
    non_git_folders: Vec<NonGitFolder>,
    fingerprints: HashMap<String, String>,
    base_warnings: Vec<String>,
}

impl Inner {
    fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            revision: 0,
            snapshot: None,
            repositories: HashMap::new(),
            metadata: HashMap::new(),
            non_git_folders: Vec::new(),
            fingerprints: HashMap::new(),
            base_warnings: Vec::new(),
        }
    }

    fn clear_workspace(&mut self) {
        self.snapshot = None;
        self.repositories.clear();
        self.metadata.clear();
        self.non_git_folders.clear();
        self.fingerprints.clear();
        self.base_warnings.clear();
    }
}

fn agent_scope_from_inner(inner: &Inner) -> Option<AgentScope> {
    let root = inner.root.clone()?;
    let mut repositories: Vec<(String, PathBuf)> = inner
        .metadata
        .iter()
        .map(|(id, metadata)| (id.clone(), metadata.path.clone()))
        .collect();
    repositories.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.cmp(&right.1))
    });
    Some(AgentScope {
        root,
        repositories,
        non_git_folders: inner.non_git_folders.clone(),
    })
}

struct ScanOutcome {
    snapshot: WorkspaceSnapshot,
    repositories: Vec<RepositorySummary>,
    metadata: HashMap<String, RepoMetadata>,
    non_git_folders: Vec<NonGitFolder>,
    fingerprints: HashMap<String, String>,
    base_warnings: Vec<String>,
}

#[derive(Default)]
struct WatcherHealth {
    generation: u64,
    status: WatcherStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AgentScope {
    root: PathBuf,
    repositories: Vec<(String, PathBuf)>,
    non_git_folders: Vec<NonGitFolder>,
}

#[derive(Default)]
struct AgentRegistry {
    scope: Option<AgentScope>,
    payload: ActiveAgents,
}

pub struct AppState<R: Runtime = Wry> {
    pub app: AppHandle<R>,
    pub data_dir: PathBuf,
    pub settings: RwLock<Settings>,
    pub initial_settings: Settings,
    pub settings_store: SettingsStore,
    pub activity: Arc<ActivityStore>,
    scan_lock: Mutex<()>,
    inner: Mutex<Inner>,
    watcher: Mutex<watcher::WatcherManager>,
    watcher_health: StdMutex<WatcherHealth>,
    agents: StdMutex<AgentRegistry>,
    settings_warnings: StdMutex<Vec<String>>,
}

impl<R: Runtime> AppState<R> {
    pub fn new(app: AppHandle<R>) -> Result<Arc<Self>, String> {
        let data_dir = app
            .path()
            .app_data_dir()
            .map_err(|_| "Could not resolve the application data folder".to_string())?;
        create_private_dir(&data_dir)
            .map_err(|_| "Could not create the application data folder".to_string())?;

        let settings_store = SettingsStore::new(data_dir.clone());
        let (settings, warnings) = settings_store.load();
        let root = settings
            .root
            .as_deref()
            .map(PathBuf::from)
            .filter(|path| path.is_dir());
        let activity = Arc::new(ActivityStore::new(data_dir.clone()));
        Ok(Arc::new(Self {
            app,
            data_dir,
            initial_settings: settings.clone(),
            settings: RwLock::new(settings),
            settings_store,
            activity,
            scan_lock: Mutex::new(()),
            inner: Mutex::new(Inner::new(root)),
            watcher: Mutex::new(watcher::WatcherManager::new()),
            watcher_health: StdMutex::new(WatcherHealth::default()),
            agents: StdMutex::new(AgentRegistry::default()),
            settings_warnings: StdMutex::new(warnings),
        }))
    }

    fn settings_warnings(&self) -> Vec<String> {
        self.settings_warnings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn add_settings_warning(&self, warning: &str) {
        let mut warnings = self
            .settings_warnings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !warnings.iter().any(|existing| existing == warning) {
            warnings.push(warning.to_string());
        }
    }

    fn combined_warnings(&self, base: &[String]) -> Vec<String> {
        let mut warnings = self.settings_warnings();
        for warning in base {
            if !warnings.contains(warning) {
                warnings.push(warning.clone());
            }
        }
        warnings
    }

    fn decorate_snapshot(
        &self,
        snapshot: &WorkspaceSnapshot,
        base: &[String],
    ) -> WorkspaceSnapshot {
        let mut decorated = snapshot.clone();
        decorated.warnings = self.combined_warnings(base);
        for warning in self.activity.warnings() {
            if !decorated.warnings.contains(&warning) {
                decorated.warnings.push(warning);
            }
        }
        decorated
    }

    async fn empty_snapshot(&self) -> WorkspaceSnapshot {
        let inner = self.inner.lock().await;
        WorkspaceSnapshot {
            revision: inner.revision,
            root: None,
            repositories: Vec::new(),
            non_git_folders: Vec::new(),
            warnings: Vec::new(),
            scanned_at: None,
        }
    }

    async fn current_root(&self) -> Option<PathBuf> {
        self.inner.lock().await.root.clone()
    }

    async fn agents_scope(&self) -> Option<AgentScope> {
        let inner = self.inner.lock().await;
        agent_scope_from_inner(&inner)
    }

    /// Returns the registry payload only when it belongs to the exact workspace (root and
    /// discovered repositories) currently displayed. A repository removed by a rescan is enough
    /// to invalidate every cached session, even when the root is unchanged.
    pub async fn active_agents(&self) -> ActiveAgents {
        let scope = self.agents_scope().await;
        let registry = self
            .agents
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if registry.scope == scope {
            registry.payload.clone()
        } else {
            ActiveAgents::default()
        }
    }

    fn commit_agents(&self, scope: Option<AgentScope>, payload: ActiveAgents) {
        let changed = {
            let mut registry = self
                .agents
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let changed = registry.payload != payload;
            registry.scope = scope;
            registry.payload = payload.clone();
            changed
        };
        if changed {
            let _ = self.app.emit(AGENTS_UPDATED_EVENT, &payload);
        }
    }

    /// Drops cached sessions as soon as the committed workspace scope differs. The event is only
    /// emitted when the previous payload actually carried something, so no empty event is sent
    /// on every scan of an unchanged workspace.
    fn reconcile_agents(&self, scope: Option<AgentScope>) {
        let cleared = {
            let mut registry = self
                .agents
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if registry.scope == scope {
                return;
            }
            let had_payload = !registry.payload.sessions.is_empty()
                || !registry.payload.unversioned_sessions.is_empty()
                || registry.payload.tern_available;
            registry.scope = scope;
            registry.payload = ActiveAgents::default();
            had_payload
        };
        if cleared {
            let _ = self.app.emit(AGENTS_UPDATED_EVENT, &ActiveAgents::default());
        }
    }

    async fn telemetry_tick(self: &Arc<Self>) {
        let Some(scope) = self.agents_scope().await else {
            // Serialize the invalidation with scans so a root appearing at the same time is not
            // mistaken for the absent workspace this tick observed.
            let _guard = self.scan_lock.lock().await;
            if self.agents_scope().await.is_none() {
                self.reconcile_agents(None);
            }
            return;
        };
        let payload = harness::inspect_active_agents_with_folders(
            &scope.root,
            &scope.repositories,
            &scope.non_git_folders,
        )
        .await;
        // A scan may have changed the root or its repositories while Tern was inspected. The
        // comparison and the commit share the scan lock, so no rescan can interleave.
        let _guard = self.scan_lock.lock().await;
        if self.agents_scope().await.as_ref() != Some(&scope) {
            return;
        }
        self.commit_agents(Some(scope), payload);
    }

    pub async fn run_agent_telemetry(self: Arc<Self>) {
        let mut ticker = tokio::time::interval(Duration::from_secs(4));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            self.telemetry_tick().await;
        }
    }

    pub async fn focus_agent_session(&self, block_id: u64) -> Result<(), AppError> {
        // Hold the scan lock across validation, the fresh inspection and the focus call so a
        // rescan cannot replace the workspace between the authorization and the action.
        let _guard = self.scan_lock.lock().await;
        let scope = self
            .agents_scope()
            .await
            .ok_or_else(|| AppError::new("No workspace is active."))?;
        enum FocusTarget {
            Repository(String),
            Unversioned(String),
        }
        let target = {
            let registry = self
                .agents
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if registry.scope.as_ref() != Some(&scope) {
                return Err(AppError::new(
                    "This agent session is no longer active in the current workspace.",
                ));
            }
            registry
                .payload
                .sessions
                .iter()
                .find(|session| {
                    session.source == AgentSource::Tern && session.block_id == Some(block_id)
                })
                .map(|session| FocusTarget::Repository(session.repository_id.clone()))
                .or_else(|| {
                    registry
                        .payload
                        .unversioned_sessions
                        .iter()
                        .find(|session| {
                            session.source == AgentSource::Tern
                                && session.block_id == Some(block_id)
                        })
                        .map(|session| FocusTarget::Unversioned(session.folder_path.clone()))
                })
        }
        .ok_or_else(|| {
            AppError::new("This agent session is no longer active in the current workspace.")
        })?;
        match &target {
            FocusTarget::Repository(repository_id) => {
                if !scope
                    .repositories
                    .iter()
                    .any(|(id, _)| id == repository_id)
                {
                    return Err(AppError::new(
                        "This agent session is no longer active in the current workspace.",
                    ));
                }
            }
            FocusTarget::Unversioned(folder_path) => {
                if !scope
                    .non_git_folders
                    .iter()
                    .any(|folder| &folder.path == folder_path)
                {
                    return Err(AppError::new(
                        "This agent session is no longer active in the current workspace.",
                    ));
                }
            }
        }

        let tern = harness::resolve_tern().ok_or_else(|| {
            AppError::new("Tern was not found; install it or check PATH.")
        })?;
        // Block identifiers are not globally stable across Tern restarts: require a fresh
        // inspection that binds the same block to the same repository or folder before acting.
        let fresh = harness::inspect_active_agents_with_folders(
            &scope.root,
            &scope.repositories,
            &scope.non_git_folders,
        )
        .await;
        if !fresh.tern_available {
            return Err(AppError::new(
                "The Tern daemon could not be queried; no action was performed.",
            ));
        }
        let matches_target = match &target {
            FocusTarget::Repository(repository_id) => {
                let same = fresh.sessions.iter().any(|session| {
                    session.source == AgentSource::Tern
                        && session.block_id == Some(block_id)
                        && &session.repository_id == repository_id
                });
                let other_repo = fresh.sessions.iter().any(|session| {
                    session.source == AgentSource::Tern
                        && session.block_id == Some(block_id)
                        && &session.repository_id != repository_id
                });
                let other_folder = fresh.unversioned_sessions.iter().any(|session| {
                    session.source == AgentSource::Tern && session.block_id == Some(block_id)
                });
                same && !other_repo && !other_folder
            }
            FocusTarget::Unversioned(folder_path) => {
                let same = fresh.unversioned_sessions.iter().any(|session| {
                    session.source == AgentSource::Tern
                        && session.block_id == Some(block_id)
                        && &session.folder_path == folder_path
                });
                let other_folder = fresh.unversioned_sessions.iter().any(|session| {
                    session.source == AgentSource::Tern
                        && session.block_id == Some(block_id)
                        && &session.folder_path != folder_path
                });
                let other_repo = fresh.sessions.iter().any(|session| {
                    session.source == AgentSource::Tern && session.block_id == Some(block_id)
                });
                same && !other_folder && !other_repo
            }
        };
        if !matches_target {
            return Err(AppError::new(
                "This agent session is no longer active in the expected repository; no action was performed.",
            ));
        }
        harness::focus_block(&tern, &scope.root, block_id).await
    }

    pub async fn launch_agent_playbook(
        &self,
        repository_id: Option<&str>,
        playbook: PlaybookId,
        harness_kind: Option<HarnessKind>,
        custom_prompt: Option<String>,
    ) -> Result<(), AppError> {
        if harness_kind.unwrap_or(HarnessKind::OmpTern) != HarnessKind::OmpTern {
            return Err(AppError::new("Only the omp harness is supported."));
        }
        harness::validate_custom_prompt(custom_prompt.as_deref())?;
        // Keep the validated metadata and the Tern launch in one workspace generation: a rescan
        // cannot slip between the checks and the external action.
        let _guard = self.scan_lock.lock().await;
        let root = self
            .current_root()
            .await
            .ok_or_else(|| AppError::new("No workspace is active."))?;

        if playbook.is_workspace_scoped() {
            if repository_id.is_some() {
                return Err(AppError::new(
                    "Workspace playbooks target the active workspace root, not a single repository.",
                ));
            }
            let canonical = std::fs::canonicalize(&root)
                .map_err(|_| AppError::new("The active workspace root no longer exists."))?;
            if canonical != root {
                return Err(AppError::new(
                    "The active workspace root changed since the last scan.",
                ));
            }
            let (repositories, non_git_folders) = {
                let inner = self.inner.lock().await;
                inner
                    .snapshot
                    .as_ref()
                    .map(|snapshot| {
                        (
                            snapshot.repositories.clone(),
                            snapshot.non_git_folders.clone(),
                        )
                    })
                    .unwrap_or_default()
            };
            let agents = self.active_agents().await;
            let workspace_context = harness::format_workspace_playbook_context(
                playbook,
                &canonical,
                &repositories,
                &non_git_folders,
                &agents,
            );
            let tern = harness::resolve_tern().ok_or_else(|| {
                AppError::new("Tern was not found; install it or check PATH.")
            })?;
            let name = canonical
                .file_name()
                .and_then(|value| value.to_str())
                .filter(|value| !value.is_empty())
                .unwrap_or("workspace");
            return harness::launch_playbook_with_context(
                &tern,
                &canonical,
                name,
                playbook,
                custom_prompt.as_deref(),
                workspace_context.as_deref(),
            )
            .await;
        }

        let repository_id = repository_id
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| AppError::new("A target repository is required for this playbook."))?;
        let (path, _) = self
            .lookup_metadata(repository_id)
            .await
            .map_err(|_| AppError::new("Repository not found in the current workspace."))?;
        let canonical = std::fs::canonicalize(&path)
            .map_err(|_| AppError::new("The repository no longer exists."))?;
        if !metadata::is_contained(&root, &canonical) {
            return Err(AppError::new(
                "The repository is outside the current workspace.",
            ));
        }
        if git::repository_id(&canonical) != repository_id {
            return Err(AppError::new(
                "The repository changed since the last discovery.",
            ));
        }
        let (current_path, _) = self
            .lookup_metadata(repository_id)
            .await
            .map_err(|_| AppError::new("Repository not found in the current workspace."))?;
        if current_path != path {
            return Err(AppError::new(
                "The repository changed since the last discovery.",
            ));
        }
        let tern = harness::resolve_tern().ok_or_else(|| {
            AppError::new("Tern was not found; install it or check PATH.")
        })?;
        let name = canonical
            .file_name()
            .and_then(|value| value.to_str())
            .filter(|value| !value.is_empty())
            .unwrap_or("repository");
        harness::launch_playbook(
            &tern,
            &canonical,
            name,
            playbook,
            custom_prompt.as_deref(),
        )
        .await
    }

    async fn cached_snapshot(&self) -> Option<(WorkspaceSnapshot, Vec<String>)> {
        let inner = self.inner.lock().await;
        inner
            .snapshot
            .as_ref()
            .map(|snapshot| (snapshot.clone(), inner.base_warnings.clone()))
    }

    /// Runs discovery and inspections without mutating shared state. Callers hold the scan lock
    /// while they decide whether to commit, so a candidate is never exposed as a newer revision
    /// before persistence succeeds.
    async fn scan_candidate(self: &Arc<Self>, root: PathBuf) -> ScanOutcome {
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
                    );
                }
                inspect_one(repo, metadata, activity).await
            });
        }

        let mut summaries = Vec::with_capacity(discovery.paths.len());
        let mut fingerprints = HashMap::with_capacity(discovery.paths.len());
        while let Some(joined) = tasks.join_next().await {
            if let Ok((summary, fingerprint)) = joined {
                fingerprints.insert(summary.id.clone(), fingerprint);
                summaries.push(summary);
            }
        }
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
            base_warnings,
        }
    }

    /// Commits a full scan. The revision advances exactly once, under the inner lock, so all
    /// concurrent readers observe either the previous or the new snapshot.
    fn commit_scan_locked(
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
        inner.base_warnings = base_warnings;
        let scope = agent_scope_from_inner(inner);
        self.reconcile_agents(scope);
        snapshot
    }

    fn commit_empty_locked(&self, inner: &mut Inner) -> WorkspaceSnapshot {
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
        inner.base_warnings.clear();
        self.reconcile_agents(None);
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
    async fn workspace_repository_ids(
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
        Ok(decorated)
    }

    pub async fn settings_snapshot(&self) -> Settings {
        self.settings.read().await.clone()
    }

    pub async fn update_settings(
        self: &Arc<Self>,
        patch: SettingsPatch,
    ) -> Result<Settings, AppError> {
        let _guard = self.scan_lock.lock().await;
        let SettingsPatch {
            root,
            show_tray_icon,
            activity_threshold,
            theme,
            radar_sort,
            preferred_editor,
            playbook_target,
            excluded_folders,
            pinned_repos,
        } = patch;

        let excluded_folders = match excluded_folders {
            Some(values) => Some(
                metadata::validate_excluded_folders(&values)
                    .map_err(|message| AppError::new(message))?,
            ),
            None => None,
        };
        let pinned_repos = match pinned_repos {
            Some(values) => Some(
                settings::validate_pinned_repos(&values)
                    .map_err(|message| AppError::new(message))?,
            ),
            None => None,
        };
        let root_change = match root {
            Some(Some(input)) => {
                let root = resolve_root(&input)?;
                let root_string = root
                    .to_str()
                    .ok_or_else(|| AppError::new("Folder path is not valid UTF-8"))?
                    .to_string();
                Some(Some((root, root_string)))
            }
            Some(None) => Some(None),
            None => None,
        };

        let (candidate, previous_pinned, exclusions_changed) = {
            let settings_guard = self.settings.read().await;
            let mut candidate = settings_guard.clone();
            let previous_excluded = candidate.excluded_folders.clone();
            if let Some(show_tray_icon) = show_tray_icon {
                candidate.show_tray_icon = show_tray_icon;
            }
            if let Some(activity_threshold) = activity_threshold {
                candidate.activity_threshold = activity_threshold;
            }
            if let Some(theme) = theme {
                candidate.theme = theme;
            }
            if let Some(radar_sort) = radar_sort {
                candidate.radar_sort = radar_sort;
            }
            if let Some(preferred_editor) = preferred_editor {
                candidate.preferred_editor = preferred_editor;
            }
            if let Some(playbook_target) = playbook_target {
                candidate.playbook_target = playbook_target;
            }
            if let Some(excluded_folders) = &excluded_folders {
                candidate.excluded_folders = excluded_folders.clone();
            }
            if let Some(pinned_repos) = &pinned_repos {
                candidate.pinned_repos = pinned_repos.clone();
            }
            if let Some(change) = &root_change {
                if let Some((_, root_string)) = change.as_ref() {
                    settings::record_recent_root(&mut candidate.recent_roots, root_string);
                }
                candidate.root = change.as_ref().map(|(_, root_string)| root_string.clone());
            }
            let exclusions_changed = candidate.excluded_folders.len()
                != previous_excluded.len()
                || !candidate
                    .excluded_folders
                    .iter()
                    .all(|value| previous_excluded.contains(value));
            (candidate, settings_guard.pinned_repos.clone(), exclusions_changed)
        };

        // Only newly added pins must exist in the resulting workspace. A pin that was already
        // stored survives a root change or an exclusion even when its repository is no longer
        // discovered, so the user never loses pins implicitly.
        let additions: Vec<&String> = candidate
            .pinned_repos
            .iter()
            .filter(|id| !previous_pinned.contains(*id))
            .collect();
        if !additions.is_empty() {
            let known = self
                .workspace_repository_ids(
                    &candidate,
                    root_change.is_some(),
                    exclusions_changed,
                )
                .await;
            if additions.iter().any(|id| !known.contains(*id)) {
                return Err(AppError::new(
                    "Pinned repository is not part of the current workspace",
                ));
            }
        }

        {
            let mut settings_guard = self.settings.write().await;
            self.settings_store
                .save(&candidate)
                .map_err(|_| AppError::new("Could not persist settings"))?;
            if let Some(Some((root, _))) = root_change.as_ref() {
                let mut inner = self.inner.lock().await;
                inner.root = Some(root.clone());
                inner.clear_workspace();
            }
            *settings_guard = candidate.clone();
        }

        match root_change {
            Some(Some((root, _))) => {
                self.restart_watcher_locked().await;
                let outcome = self.scan_candidate(root.clone()).await;
                let (snapshot, base) = {
                    let mut inner = self.inner.lock().await;
                    let snapshot = self.commit_scan_locked(&mut inner, &root, outcome);
                    (snapshot, inner.base_warnings.clone())
                };
                let decorated = self.decorate_snapshot(&snapshot, &base);
                self.publish_workspace(decorated).await;
            }
            Some(None) => {
                let snapshot = {
                    let mut inner = self.inner.lock().await;
                    self.commit_empty_locked(&mut inner)
                };
                self.restart_watcher_locked().await;
                self.publish_workspace(snapshot).await;
            }
            None => {
                if exclusions_changed {
                    self.restart_watcher_locked().await;
                    if let Some(root) = self.current_root().await {
                        let outcome = self.scan_candidate(root.clone()).await;
                        let (snapshot, base) = {
                            let mut inner = self.inner.lock().await;
                            let snapshot = self.commit_scan_locked(&mut inner, &root, outcome);
                            (snapshot, inner.base_warnings.clone())
                        };
                        let decorated = self.decorate_snapshot(&snapshot, &base);
                        self.publish_workspace(decorated).await;
                    } else {
                        self.refresh_tray().await;
                    }
                } else {
                    self.refresh_tray().await;
                }
            }
        }
        Ok(candidate)
    }

    pub async fn watcher_status(&self) -> WatcherStatus {
        self.watcher_health
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .status
            .clone()
    }

    pub(crate) fn watcher_generation(&self) -> u64 {
        self.watcher_health
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .generation
    }

    async fn restart_watcher_locked(self: &Arc<Self>) {
        let root = self.current_root().await;
        let mut manager = self.watcher.lock().await;
        let generation = {
            let mut health = self
                .watcher_health
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            health.generation += 1;
            health.generation
        };
        manager.restart(self.clone(), root, generation);
    }

    fn update_watcher_status(&self, generation: u64, update: impl FnOnce(&mut WatcherStatus)) {
        let mut health = self
            .watcher_health
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if health.generation == generation {
            update(&mut health.status);
            let _ = self.app.emit("observatory:watcher-status", &health.status);
        }
    }

    pub(crate) fn set_watcher_status(&self, generation: u64, status: WatcherStatus) {
        self.update_watcher_status(generation, |current| *current = status);
    }

    fn note_watcher_event(&self, generation: u64) {
        self.update_watcher_status(generation, |current| {
            current.last_event_at = Some(now_iso());
            if current.active {
                current.error = None;
            }
        });
    }

    pub(crate) fn note_watcher_error(&self, generation: u64, message: String) {
        self.update_watcher_status(generation, |current| current.error = Some(message));
    }

    async fn refresh_tray(&self) {
        let settings = self.settings.read().await.clone();
        let repositories = {
            let inner = self.inner.lock().await;
            inner
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.repositories.clone())
                .unwrap_or_default()
        };
        tray::refresh(&self.app, &settings, &repositories);
    }

    pub async fn publish_workspace(&self, snapshot: WorkspaceSnapshot) -> bool {
        let current = {
            let inner = self.inner.lock().await;
            inner.snapshot.as_ref().is_some_and(|current| {
                current.revision == snapshot.revision && current.root == snapshot.root
            })
        };
        if !current {
            return false;
        }
        let settings = self.settings.read().await.clone();
        tray::refresh(&self.app, &settings, &snapshot.repositories);
        let _ = self.app.emit("observatory:workspace-updated", &snapshot);
        true
    }

    fn publish_repository(&self, summary: &RepositorySummary) {
        let payload = RepoUpdatedPayload {
            repository: summary.clone(),
            reason: "fsevents".to_string(),
        };
        let _ = self.app.emit("observatory:repo-updated", &payload);
    }

    pub async fn initialize(self: &Arc<Self>) {
        let _guard = self.scan_lock.lock().await;
        let root = {
            let inner = self.inner.lock().await;
            inner.root.clone()
        };
        let Some(root) = root else {
            self.restart_watcher_locked().await;
            self.refresh_tray().await;
            return;
        };
        if !root.is_dir() {
            self.add_settings_warning("Selected folder is no longer available");
            let mut settings_guard = self.settings.write().await;
            let mut candidate = settings_guard.clone();
            candidate.root = None;
            if self.settings_store.save(&candidate).is_ok() {
                *settings_guard = candidate;
            }
            let mut inner = self.inner.lock().await;
            self.commit_empty_locked(&mut inner);
            drop(inner);
            drop(settings_guard);
            self.restart_watcher_locked().await;
            self.refresh_tray().await;
            return;
        }

        if self.cached_snapshot().await.is_some() {
            self.refresh_tray().await;
            return;
        }
        let outcome = self.scan_candidate(root.clone()).await;
        {
            let mut inner = self.inner.lock().await;
            let _ = self.commit_scan_locked(&mut inner, &root, outcome);
        }
        self.refresh_tray().await;
    }

    async fn lookup_metadata(&self, id: &str) -> Result<(PathBuf, GitMetadata), AppError> {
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
        let validated =
            metadata::validate_repository_metadata(&metadata.path, &root).ok_or_else(|| {
                AppError::new("Repository Git metadata is outside the selected folder")
            })?;
        Ok((metadata.path, validated))
    }

    pub async fn repository_detail(
        self: &Arc<Self>,
        id: &str,
    ) -> Result<RepositoryDetail, AppError> {
        let _ = self.get_workspace().await;
        let revision = {
            let inner = self.inner.lock().await;
            inner.snapshot.as_ref().map(|snapshot| snapshot.revision)
        };
        let (path, binding) = self.lookup_metadata(id).await?;
        git::ensure_config_safe(Some(&binding)).await?;
        let git::StatusObservation {
            status,
            fingerprint,
            activity_fingerprint,
        } = git::observe_status(&path, Some(&binding)).await?;
        let inspection =
            git::inspect_observed_repository(&path, Some(&binding), status).await?;
        let mut detail =
            git::assemble_repository_detail(inspection, &path, Some(&binding)).await?;
        detail.repository.activity = self
            .activity
            .observe(&detail.repository.path, &activity_fingerprint);

        self.reinject_summary(&detail.repository, &fingerprint, revision)
            .await;
        Ok(detail)
    }

    async fn reinject_summary(
        &self,
        summary: &RepositorySummary,
        fingerprint: &str,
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
        inner
            .repositories
            .insert(summary.id.clone(), summary.clone());
        inner
            .fingerprints
            .insert(summary.id.clone(), fingerprint.to_string());
        if let Some(snapshot) = inner.snapshot.as_mut() {
            for repository in &mut snapshot.repositories {
                if repository.id == summary.id {
                    *repository = summary.clone();
                }
            }
        }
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

    async fn validate_confined_path(&self, input: &str) -> Result<PathBuf, AppError> {
        let root = self
            .current_root()
            .await
            .ok_or_else(|| AppError::new("No workspace folder is selected"))?;
        if input.is_empty() || input.len() > 4_096 || input.contains('\0') {
            return Err(AppError::new("Path is invalid"));
        }
        let path =
            std::fs::canonicalize(input).map_err(|_| AppError::new("Path does not exist"))?;
        if path != root && !path.starts_with(&root) {
            return Err(AppError::new(
                "Path is outside the selected workspace folder",
            ));
        }
        Ok(path)
    }

    pub async fn open_path(&self, input: &str, terminal: bool) -> Result<(), AppError> {
        let path = self.validate_confined_path(input).await?;
        if !Path::new("/usr/bin/open").is_file() {
            return Err(AppError::new("Finder integration is unavailable"));
        }
        let mut command = Command::new("/usr/bin/open");
        if terminal {
            command.arg("-a").arg("Terminal").arg(&path);
        } else {
            command.arg("-R").arg(&path);
        }
        let status = command
            .status()
            .map_err(|_| AppError::new("Could not open the path"))?;
        if !status.success() {
            return Err(AppError::new("Could not open the path"));
        }
        Ok(())
    }

    pub async fn open_in_editor(&self, input: &str) -> Result<(), AppError> {
        let path = self.validate_confined_path(input).await?;
        let preference = self.settings.read().await.preferred_editor;
        tokio::task::spawn_blocking(move || editor::open_path_in_editor(&path, preference))
            .await
            .map_err(|_| AppError::new("Could not open the path in the editor"))?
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
        let Some(root) = self.current_root().await else {
            self.note_watcher_event(generation);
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
            self.note_watcher_event(generation);
            return;
        }
        if rescan {
            self.watcher_full_rescan_locked(root).await;
            self.note_watcher_event(generation);
            return;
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
            candidate_git || missing_known || lost_marker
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
            self.note_watcher_event(generation);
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
                if start.elapsed() > Duration::from_secs(25) {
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
                    );
                }
                match metadata::validate_repository_metadata(&metadata.path, &root) {
                    None => (
                        id,
                        Some(git::failed_summary(
                            &metadata.path,
                            "Repository Git metadata is outside the selected folder",
                            metadata.is_worktree,
                        )),
                        format!("unavailable:metadata:{}", metadata.path.to_string_lossy()),
                    ),
                    Some(validated) => {
                        let (summary, fingerprint) = inspect_watcher_one(
                            metadata.path.clone(),
                            Some(validated),
                            activity,
                            previous_fingerprint,
                            retry,
                            force,
                        )
                        .await;
                        (id, summary, fingerprint)
                    }
                }
            });
        }

        let mut updates = Vec::new();
        while let Some(joined) = tasks.join_next().await {
            if let Ok(value) = joined {
                updates.push(value);
            }
        }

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
            for (id, summary, fingerprint) in updates {
                let Some(summary) = summary else {
                    continue;
                };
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
                self.note_watcher_event(generation);
                return;
            }
            let repositories: Vec<RepositorySummary> = snapshot
                .repositories
                .iter()
                .map(|repository| {
                    updated_by_id
                        .get(&repository.id)
                        .cloned()
                        .unwrap_or_else(|| repository.clone())
                })
                .collect();
            let changed: Vec<RepositorySummary> = updated_by_id.values().cloned().collect();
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
) -> (RepositorySummary, String) {
    let is_worktree = metadata.as_ref().map_or(false, |meta| meta.is_worktree);
    let observation = match observe_repository_status(&repo, metadata.as_ref()).await {
        Ok(observation) => observation,
        Err(error) => {
            return (
                git::failed_summary(&repo, error.message(), is_worktree),
                format!("unavailable:{}", error.message()),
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
            let mut summary = inspection.summary;
            summary.activity = activity.observe(&repo.to_string_lossy(), &activity_fingerprint);
            (summary, fingerprint)
        }
        Err(error) => (
            git::failed_summary(&repo, error.message(), is_worktree),
            fingerprint,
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
) -> (Option<RepositorySummary>, String) {
    let is_worktree = metadata.as_ref().map_or(false, |meta| meta.is_worktree);
    let observation = match observe_repository_status(&repo, metadata.as_ref()).await {
        Ok(observation) => observation,
        Err(error) => {
            let fingerprint = format!("unavailable:{}", error.message());
            if !retry && !force && previous_fingerprint.as_deref() == Some(fingerprint.as_str()) {
                return (None, fingerprint);
            }
            return (
                Some(git::failed_summary(&repo, error.message(), is_worktree)),
                fingerprint,
            );
        }
    };
    let git::StatusObservation {
        status,
        fingerprint,
        activity_fingerprint,
    } = observation;
    if !retry && !force && previous_fingerprint.as_deref() == Some(fingerprint.as_str()) {
        return (None, fingerprint);
    }
    match git::inspect_observed_repository(&repo, metadata.as_ref(), status).await {
        Ok(inspection) => {
            let mut summary = inspection.summary;
            summary.activity = activity.observe(&repo.to_string_lossy(), &activity_fingerprint);
            (Some(summary), fingerprint)
        }
        Err(error) => (
            Some(git::failed_summary(&repo, error.message(), is_worktree)),
            fingerprint,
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

fn resolve_root(input: &str) -> Result<PathBuf, AppError> {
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
    let canonical =
        std::fs::canonicalize(value).map_err(|_| AppError::not_found("Folder not found"))?;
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

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[tauri::command]
pub async fn get_workspace(state: State<'_, Arc<AppState>>) -> Result<WorkspaceSnapshot, AppError> {
    let state = Arc::clone(state.inner());
    Ok(state.get_workspace().await)
}

#[tauri::command]
pub async fn scan_workspace(
    state: State<'_, Arc<AppState>>,
    root: String,
) -> Result<WorkspaceSnapshot, AppError> {
    let state = Arc::clone(state.inner());
    state.activate_root(&root).await
}

#[tauri::command]
pub async fn refresh_workspace(
    state: State<'_, Arc<AppState>>,
) -> Result<WorkspaceSnapshot, AppError> {
    let state = Arc::clone(state.inner());
    state.refresh_workspace().await
}

#[tauri::command]
pub async fn get_repository_detail(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<RepositoryDetail, AppError> {
    let state = Arc::clone(state.inner());
    state.repository_detail(&id).await
}

#[tauri::command]
pub async fn get_repository_diff(
    state: State<'_, Arc<AppState>>,
    id: String,
    mode: String,
    file_path: Option<String>,
    compare_ref: Option<String>,
) -> Result<crate::contracts::DiffResult, AppError> {
    let state = Arc::clone(state.inner());
    state
        .repository_diff(&id, mode, file_path, compare_ref)
        .await
}

#[tauri::command]
pub async fn get_settings(state: State<'_, Arc<AppState>>) -> Result<Settings, AppError> {
    let state = Arc::clone(state.inner());
    Ok(state.settings_snapshot().await)
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, Arc<AppState>>,
    patch: SettingsPatch,
) -> Result<Settings, AppError> {
    let state = Arc::clone(state.inner());
    state.update_settings(patch).await
}

#[tauri::command]
pub async fn open_in_finder(state: State<'_, Arc<AppState>>, path: String) -> Result<(), AppError> {
    let state = Arc::clone(state.inner());
    state.open_path(&path, false).await
}

#[tauri::command]
pub async fn open_in_terminal(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<(), AppError> {
    let state = Arc::clone(state.inner());
    state.open_path(&path, true).await
}

#[tauri::command]
pub async fn open_in_editor(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<(), AppError> {
    let state = Arc::clone(state.inner());
    state.open_in_editor(&path).await
}

#[tauri::command]
pub async fn get_available_editors() -> Result<Vec<InstalledEditor>, AppError> {
    tokio::task::spawn_blocking(editor::detect_installed_editors)
        .await
        .map_err(|_| AppError::new("Could not detect installed editors"))
}

#[tauri::command]
pub async fn get_watcher_status(
    state: State<'_, Arc<AppState>>,
) -> Result<WatcherStatus, AppError> {
    let state = Arc::clone(state.inner());
    Ok(state.watcher_status().await)
}

#[tauri::command]
pub async fn get_active_agents(
    state: State<'_, Arc<AppState>>,
) -> Result<ActiveAgents, AppError> {
    let state = Arc::clone(state.inner());
    Ok(state.active_agents().await)
}

#[tauri::command]
pub async fn focus_agent_session(
    state: State<'_, Arc<AppState>>,
    block_id: u64,
) -> Result<(), AppError> {
    let state = Arc::clone(state.inner());
    state.focus_agent_session(block_id).await
}

#[tauri::command]
pub async fn launch_agent_playbook(
    state: State<'_, Arc<AppState>>,
    repository_id: Option<String>,
    playbook: PlaybookId,
    harness: Option<HarnessKind>,
    custom_prompt: Option<String>,
) -> Result<(), AppError> {
    let state = Arc::clone(state.inner());
    state
        .launch_agent_playbook(repository_id.as_deref(), playbook, harness, custom_prompt)
        .await
}

fn navigation_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::<tauri::Wry, ()>::new("navigation-guard")
        .on_navigation(|_webview, url| is_local_app_url(url))
        .build()
}

fn is_local_app_url(url: &tauri::Url) -> bool {
    match url.scheme() {
        "tauri" => matches!(url.host_str(), Some("localhost") | None),
        "http" | "https" => url.host_str() == Some("tauri.localhost"),
        "about" => url.path() == "blank",
        _ => false,
    }
}

pub fn build() -> tauri::Builder<tauri::Wry> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(navigation_plugin())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Regular);

            let state = AppState::new(app.handle().clone()).map_err(|error| {
                Box::new(std::io::Error::other(error)) as Box<dyn std::error::Error>
            })?;
            app.manage(state.clone());
            if tray::init(app.handle(), &state).is_err() {
                state.add_settings_warning("Menu bar icon is unavailable");
            }
            let telemetry_state = state.clone();
            tauri::async_runtime::spawn(async move {
                telemetry_state.run_agent_telemetry().await;
            });
            tauri::async_runtime::spawn(async move {
                state.initialize().await;
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_workspace,
            scan_workspace,
            refresh_workspace,
            get_repository_detail,
            get_repository_diff,
            get_settings,
            update_settings,
            open_in_finder,
            open_in_terminal,
            open_in_editor,
            get_available_editors,
            get_watcher_status,
            get_active_agents,
            focus_agent_session,
            launch_agent_playbook
        ])
}

pub fn run() {
    let app = build()
        .build(tauri::generate_context!())
        .expect("error while building Repo Observatory");
    app.run(|app_handle, event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = event {
            show_main(app_handle);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app_handle, event);
    });
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use super::*;
    use crate::contracts::{Settings, SettingsPatch};
    fn test_state(
        temp: &tempfile::TempDir,
        root: Option<PathBuf>,
    ) -> Arc<AppState<tauri::test::MockRuntime>> {
        let app = tauri::test::mock_app();
        let data_dir = temp.path().join("app-data");
        create_private_dir(&data_dir).unwrap();
        let settings_store = SettingsStore::new(data_dir.clone());
        let settings = Settings {
            root: root.as_ref().map(|path| path.to_string_lossy().into_owned()),
            ..Settings::default()
        };
        settings_store.save(&settings).unwrap();
        let activity = Arc::new(ActivityStore::new(data_dir.clone()));
        Arc::new(AppState {
            app: app.handle().clone(),
            data_dir,
            initial_settings: settings.clone(),
            settings: RwLock::new(settings),
            settings_store,
            activity,
            scan_lock: Mutex::new(()),
            inner: Mutex::new(Inner::new(root)),
            watcher: Mutex::new(watcher::WatcherManager::new()),
            watcher_health: StdMutex::new(WatcherHealth::default()),
            agents: StdMutex::new(AgentRegistry::default()),
            settings_warnings: StdMutex::new(Vec::new()),
        })
    }

    fn test_git_command(repo: &Path) -> std::process::Command {
        // Match tests/common: clear inherited Git variables so no GIT_DIR, GIT_WORK_TREE or
        // GIT_INDEX_FILE can redirect writes outside the fixture, and neutralize user config.
        let mut command = std::process::Command::new(git::git_binary());
        command
            .current_dir(repo)
            .env_clear()
            .env(
                "PATH",
                "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
            )
            .env("HOME", "/tmp")
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0");
        command
    }

    fn run_test_git(repo: &Path, args: &[&str]) {
        let status = test_git_command(repo).args(args).status().unwrap();
        assert!(status.success(), "git {:?} failed", args);
    }

    fn init_git_repo(root: &Path, name: &str) -> PathBuf {
        let repo = root.join(name);
        std::fs::create_dir_all(&repo).unwrap();
        let repo = std::fs::canonicalize(repo).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.name", "Test User"][..],
            &["config", "user.email", "test@example.com"][..],
            &["config", "commit.gpgSign", "false"][..],
        ] {
            let status = test_git_command(&repo).args(args).status().unwrap();
            assert!(status.success());
        }
        std::fs::write(repo.join("file.txt"), "one\n").unwrap();
        for args in [&["add", "."][..], &["commit", "-q", "-m", "initial"][..]] {
            let status = test_git_command(&repo).args(args).status().unwrap();
            assert!(status.success());
        }
        repo
    }

    #[tokio::test]
    async fn first_ipc_get_workspace_starts_watcher_before_initialize() {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = std::fs::canonicalize(workspace).unwrap();
        let _repo = init_git_repo(&workspace, "alpha");

        let state = test_state(&temp, Some(workspace.clone()));
        let first = state.get_workspace().await;
        assert_eq!(first.repositories.len(), 1);
        let status = state.watcher_status().await;
        assert!(status.active);
        assert_eq!(
            status.watching_root.as_deref(),
            Some(workspace.to_string_lossy().as_ref())
        );
        let generation_after_ipc = state.watcher_generation();
        assert!(generation_after_ipc >= 1);

        state.initialize().await;
        assert_eq!(state.watcher_generation(), generation_after_ipc);
    }

    #[tokio::test]
    async fn manual_refresh_is_not_overwritten_by_stale_watcher_batch_and_unaffected_repo_keeps_baseline(
    ) {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = std::fs::canonicalize(workspace).unwrap();
        let alpha = init_git_repo(&workspace, "alpha");
        let beta = init_git_repo(&workspace, "beta");

        let state = test_state(&temp, Some(workspace.clone()));
        let initial = state.get_workspace().await;
        let generation = state.watcher_generation();
        assert_eq!(initial.repositories.len(), 2);
        let beta_initial = initial
            .repositories
            .iter()
            .find(|repo| repo.path == beta.to_string_lossy())
            .unwrap()
            .clone();
        assert!(beta_initial
            .activity
            .as_ref()
            .is_some_and(|activity| activity.last_changed_at.is_none()));

        std::fs::write(alpha.join("file.txt"), "one\nmanual-refresh\n").unwrap();
        let refreshed = state.refresh_workspace().await.unwrap();
        assert!(refreshed.revision > initial.revision);
        let alpha_refreshed = refreshed
            .repositories
            .iter()
            .find(|repo| repo.path == alpha.to_string_lossy())
            .unwrap()
            .clone();
        assert_eq!(alpha_refreshed.unstaged, 1);
        let beta_refreshed = refreshed
            .repositories
            .iter()
            .find(|repo| repo.path == beta.to_string_lossy())
            .unwrap()
            .clone();
        assert!(beta_refreshed
            .activity
            .as_ref()
            .is_some_and(|activity| activity.last_changed_at.is_none()));

        state
            .handle_watcher_batch(generation, vec![alpha.join("file.txt")], false)
            .await;

        let after_batch = state.get_workspace().await;
        assert_eq!(after_batch.revision, refreshed.revision);
        let alpha_after = after_batch
            .repositories
            .iter()
            .find(|repo| repo.path == alpha.to_string_lossy())
            .unwrap();
        assert_eq!(alpha_after.unstaged, 1);
        let beta_after = after_batch
            .repositories
            .iter()
            .find(|repo| repo.path == beta.to_string_lossy())
            .unwrap();
        assert_eq!(beta_after.activity, beta_refreshed.activity);
    }
    #[tokio::test]
    async fn exclusion_patch_rescans_but_pin_patch_does_not() {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = std::fs::canonicalize(workspace).unwrap();
        let _alpha = init_git_repo(&workspace, "alpha");
        let _beta = init_git_repo(&workspace, "beta");

        let state = test_state(&temp, Some(workspace.clone()));
        let initial = state.get_workspace().await;
        assert_eq!(initial.repositories.len(), 2);

        let settings = state
            .update_settings(SettingsPatch {
                excluded_folders: Some(vec!["alpha".to_string()]),
                ..SettingsPatch::default()
            })
            .await
            .unwrap();
        assert_eq!(settings.excluded_folders, vec!["alpha"]);
        let filtered = state.get_workspace().await;
        assert!(filtered.revision > initial.revision);
        assert_eq!(filtered.repositories.len(), 1);
        assert_eq!(filtered.repositories[0].name, "beta");

        let revision = filtered.revision;
        let pin = filtered.repositories[0].id.clone();
        let settings = state
            .update_settings(SettingsPatch {
                pinned_repos: Some(vec![pin.clone()]),
                ..SettingsPatch::default()
            })
            .await
            .unwrap();
        assert_eq!(settings.pinned_repos, vec![pin]);
        let unchanged = state.get_workspace().await;
        assert_eq!(unchanged.revision, revision);
    }

    #[tokio::test]
    async fn watcher_hygiene_refresh_does_not_touch_activity_timestamp() {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = std::fs::canonicalize(workspace).unwrap();
        let repo = init_git_repo(&workspace, "alpha");
        std::fs::write(repo.join(".gitignore"), "/AGENTS.md\n").unwrap();
        run_test_git(&repo, &["add", ".gitignore"]);
        run_test_git(&repo, &["commit", "-q", "-m", "ignore agents doc"]);

        let state = test_state(&temp, Some(workspace.clone()));
        let initial = state.get_workspace().await;
        let generation = state.watcher_generation();
        let path = repo.to_string_lossy().into_owned();
        let before = initial
            .repositories
            .iter()
            .find(|summary| summary.path == path)
            .unwrap()
            .clone();
        assert!(before
            .activity
            .as_ref()
            .is_some_and(|activity| activity.last_changed_at.is_none()));
        assert!(!before.hygiene.has_agents_doc);

        std::fs::write(repo.join("AGENTS.md"), "doc\n").unwrap();
        state
            .handle_watcher_batch(generation, vec![repo.join("AGENTS.md")], false)
            .await;

        let after = state.get_workspace().await;
        assert!(after.revision > initial.revision);
        let summary = after
            .repositories
            .iter()
            .find(|summary| summary.path == path)
            .unwrap();
        assert!(summary.hygiene.has_agents_doc);
        assert_eq!(summary.untracked, 0);
        assert_eq!(
            summary
                .activity
                .as_ref()
                .and_then(|activity| activity.last_changed_at.clone()),
            before
                .activity
                .as_ref()
                .and_then(|activity| activity.last_changed_at.clone())
        );
    }

    #[tokio::test]
    async fn stale_watcher_generation_cannot_publish_health_error() {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = std::fs::canonicalize(workspace).unwrap();

        let state = test_state(&temp, Some(workspace));
        state.initialize().await;
        let old_generation = state.watcher_generation();
        state.restart_watcher_locked().await;
        let new_generation = state.watcher_generation();
        assert!(new_generation > old_generation);

        state.note_watcher_error(old_generation, "stale error".to_string());
        assert!(state.watcher_status().await.error.is_none());

        state.note_watcher_error(new_generation, "live error".to_string());
        assert_eq!(
            state.watcher_status().await.error.as_deref(),
            Some("live error")
        );
    }
    #[tokio::test]
    async fn agent_registry_discards_sessions_from_another_root() {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = std::fs::canonicalize(workspace).unwrap();
        let state = test_state(&temp, Some(workspace.clone()));
        let payload = ActiveAgents::new(
            true,
            vec![crate::harness::ActiveAgentSession {
                repository_id: "repo".to_string(),
                harness: crate::harness::HarnessKind::OmpTern,
                source: crate::harness::AgentSource::Tern,
                block_id: Some(7),
                pid: None,
                tab_name: "Repo // omp".to_string(),
                title: "omp".to_string(),
                state: crate::harness::AgentState::Working,
            }],
        );

        let scope = AgentScope {
            root: workspace,
            repositories: Vec::new(),
            non_git_folders: Vec::new(),
        };
        state.commit_agents(Some(scope), payload.clone());
        assert_eq!(state.active_agents().await, payload);

        state.commit_agents(
            Some(AgentScope {
                root: temp.path().join("other"),
                repositories: Vec::new(),
                non_git_folders: Vec::new(),
            }),
            payload,
        );
        assert_eq!(state.active_agents().await, ActiveAgents::default());
    }

    #[tokio::test]
    async fn removing_a_repository_invalidates_cached_sessions_at_the_same_root() {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = std::fs::canonicalize(workspace).unwrap();
        let alpha = init_git_repo(&workspace, "alpha");
        let _beta = init_git_repo(&workspace, "beta");
        let state = test_state(&temp, Some(workspace.clone()));
        let initial = state.get_workspace().await;
        assert_eq!(initial.repositories.len(), 2);
        let scope = state.agents_scope().await.unwrap();
        let payload = ActiveAgents::new(
            true,
            vec![crate::harness::ActiveAgentSession {
                repository_id: git::repository_id(&alpha),
                harness: crate::harness::HarnessKind::OmpTern,
                source: crate::harness::AgentSource::Tern,
                block_id: Some(7),
                pid: None,
                tab_name: "alpha // omp".to_string(),
                title: "omp".to_string(),
                state: crate::harness::AgentState::Working,
            }],
        );
        state.commit_agents(Some(scope), payload.clone());
        assert_eq!(state.active_agents().await, payload);

        state
            .update_settings(SettingsPatch {
                excluded_folders: Some(vec!["alpha".to_string()]),
                ..SettingsPatch::default()
            })
            .await
            .unwrap();
        assert_eq!(state.active_agents().await, ActiveAgents::default());
    }

    #[tokio::test]
    async fn rejects_unknown_well_formed_pin_and_keeps_stored_pins() {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let workspace = std::fs::canonicalize(workspace).unwrap();
        let alpha = init_git_repo(&workspace, "alpha");
        let _beta = init_git_repo(&workspace, "beta");
        let state = test_state(&temp, Some(workspace));
        let initial = state.get_workspace().await;

        let unknown = "0123456789abcdef0123".to_string();
        assert_ne!(unknown, git::repository_id(&alpha));
        let error = state
            .update_settings(SettingsPatch {
                pinned_repos: Some(vec![unknown]),
                ..SettingsPatch::default()
            })
            .await
            .unwrap_err();
        assert!(error.message().contains("not part of the current workspace"));
        assert!(state.settings_snapshot().await.pinned_repos.is_empty());

        let alpha_id = git::repository_id(&alpha);
        state
            .update_settings(SettingsPatch {
                pinned_repos: Some(vec![alpha_id.clone()]),
                ..SettingsPatch::default()
            })
            .await
            .unwrap();
        // The old pin survives even when its repository leaves the discovered workspace.
        let settings = state
            .update_settings(SettingsPatch {
                excluded_folders: Some(vec!["alpha".to_string()]),
                ..SettingsPatch::default()
            })
            .await
            .unwrap();
        assert_eq!(settings.pinned_repos, vec![alpha_id]);
        let filtered = state.get_workspace().await;
        assert_eq!(filtered.repositories.len(), initial.repositories.len() - 1);
    }

    #[tokio::test]
    async fn combined_root_exclusions_and_pin_patch_uses_resulting_workspace() {
        let temp = tempfile::TempDir::new().unwrap();
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let first = std::fs::canonicalize(first).unwrap();
        let second = std::fs::canonicalize(second).unwrap();
        let _alpha = init_git_repo(&first, "alpha");
        let gamma = init_git_repo(&second, "gamma");
        let delta = init_git_repo(&second, "delta");
        let state = test_state(&temp, Some(first.clone()));
        state.get_workspace().await;

        let gamma_id = git::repository_id(&gamma);
        let delta_id = git::repository_id(&delta);
        let settings = state
            .update_settings(SettingsPatch {
                root: Some(Some(second.to_string_lossy().into_owned())),
                excluded_folders: Some(Vec::new()),
                pinned_repos: Some(vec![gamma_id.clone()]),
                ..SettingsPatch::default()
            })
            .await
            .unwrap();
        assert_eq!(settings.pinned_repos, vec![gamma_id.clone()]);
        assert_eq!(
            settings.root.as_deref(),
            Some(second.to_string_lossy().as_ref())
        );

        // The same patch shape is rejected when the new pin's repository is excluded.
        let error = state
            .update_settings(SettingsPatch {
                root: Some(Some(second.to_string_lossy().into_owned())),
                excluded_folders: Some(vec!["delta".to_string()]),
                pinned_repos: Some(vec![gamma_id.clone(), delta_id]),
                ..SettingsPatch::default()
            })
            .await
            .unwrap_err();
        assert!(error.message().contains("not part of the current workspace"));
        let unchanged = state.settings_snapshot().await;
        assert_eq!(unchanged.pinned_repos, vec![gamma_id]);
        assert_eq!(
            unchanged.root.as_deref(),
            Some(second.to_string_lossy().as_ref())
        );
    }

    #[tokio::test]
    async fn exclusion_and_tray_patch_without_root_is_persisted() {
        let temp = tempfile::TempDir::new().unwrap();
        let state = test_state(&temp, None);
        let settings = state
            .update_settings(SettingsPatch {
                excluded_folders: Some(vec!["archive".to_string()]),
                show_tray_icon: Some(false),
                ..SettingsPatch::default()
            })
            .await
            .unwrap();
        assert_eq!(settings.excluded_folders, vec!["archive"]);
        assert!(!settings.show_tray_icon);
        assert!(state.settings_snapshot().await.root.is_none());
    }

    #[tokio::test]
    async fn focus_rejects_a_block_that_is_not_active() {
        let temp = tempfile::TempDir::new().unwrap();
        let workspace = temp.path().join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let state = test_state(&temp, Some(workspace));
        let error = state.focus_agent_session(42).await.unwrap_err();
        assert!(error.message().contains("no longer active"));
    }

    #[tokio::test]
    async fn activate_root_tracks_recent_roots_mru_capped_at_five_and_open_editor_enforces_root_confinement(
    ) {
        let temp = tempfile::TempDir::new().unwrap();
        let mut dirs = Vec::new();
        for index in 0..6 {
            let dir = temp.path().join(format!("ws-{index}"));
            std::fs::create_dir_all(&dir).unwrap();
            dirs.push(std::fs::canonicalize(dir).unwrap());
        }
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let outside = std::fs::canonicalize(outside).unwrap();

        let state = test_state(&temp, None);
        for dir in &dirs {
            state
                .activate_root(&dir.to_string_lossy())
                .await
                .unwrap();
        }
        let settings = state.settings_snapshot().await;
        assert_eq!(settings.recent_roots.len(), 5);
        assert_eq!(settings.recent_roots[0], dirs[5].to_string_lossy());
        assert!(!settings
            .recent_roots
            .contains(&dirs[0].to_string_lossy().into_owned()));

        // Re-activating an older root promotes it to the top.
        state
            .activate_root(&dirs[2].to_string_lossy())
            .await
            .unwrap();
        let settings = state.settings_snapshot().await;
        assert_eq!(settings.recent_roots[0], dirs[2].to_string_lossy());

        // Clearing root keeps recent_roots intact.
        state.clear_root().await.unwrap();
        let cleared = state.settings_snapshot().await;
        assert!(cleared.root.is_none());
        assert_eq!(cleared.recent_roots.len(), 5);

        // open_in_editor rejects paths outside the active workspace root.
        state
            .activate_root(&dirs[5].to_string_lossy())
            .await
            .unwrap();
        let error = state
            .open_in_editor(&outside.to_string_lossy())
            .await
            .unwrap_err();
        assert!(error.message().contains("outside the selected workspace"));
    }

    #[test]
    fn navigation_guard_allows_only_local_app_urls() {
        for allowed in [
            "tauri://localhost/index.html",
            "http://tauri.localhost/index.html",
            "https://tauri.localhost/index.html",
            "about:blank",
        ] {
            assert!(
                is_local_app_url(&tauri::Url::parse(allowed).unwrap()),
                "{allowed} should be allowed"
            );
        }
        for rejected in [
            "https://example.com/",
            "http://localhost:1420/",
            "http://ipc.localhost/",
            "file:///etc/passwd",
            "data:text/html,hello",
            "tauri://evil.example/index.html",
        ] {
            assert!(
                !is_local_app_url(&tauri::Url::parse(rejected).unwrap()),
                "{rejected} should be blocked"
            );
        }
    }
}
