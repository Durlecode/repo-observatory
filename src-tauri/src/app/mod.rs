mod agents;
mod commands;
mod demo;
mod remote;
mod scan;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Runtime, Wry};
use tokio::sync::{Mutex, RwLock};

use crate::activity::ActivityStore;
use crate::contracts::{
    NonGitFolder, RepoUpdatedPayload, RepositorySummary, Settings, WatcherStatus, WorkspaceSnapshot,
};
use crate::fs_util::create_private_dir;
use crate::metadata::GitMetadata;
use crate::settings::SettingsStore;
use crate::time_util::now_iso;
use crate::tray;
use crate::watcher;

use self::agents::AgentRegistry;
use self::demo::DemoLaunchConfig;
use self::remote::{RemoteEventsCache, RemoteSnapshotCache};
pub use self::commands::{
    focus_agent_session, get_active_agents, get_available_editors, get_carbon_diff,
    get_demo_launch, get_remote_events, get_remote_snapshot, get_repository_detail,
    get_repository_diff, get_settings, get_stash_diff, get_watcher_status, get_workspace,
    launch_agent_playbook, list_repository_directory, open_in_editor, open_in_finder,
    open_in_terminal, read_repository_file, refresh_workspace, report_demo_ready, scan_workspace,
    show_main, update_settings,
};

#[derive(Debug, Clone)]
pub struct RepoMetadata {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    pub is_worktree: bool,
}

impl RepoMetadata {
    pub(super) fn from_discovery(path: &Path, metadata: &GitMetadata) -> Self {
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
    changed_paths: HashMap<String, Vec<String>>,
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
            changed_paths: HashMap::new(),
            base_warnings: Vec::new(),
        }
    }

    fn clear_workspace(&mut self) {
        self.snapshot = None;
        self.repositories.clear();
        self.metadata.clear();
        self.non_git_folders.clear();
        self.fingerprints.clear();
        self.changed_paths.clear();
        self.base_warnings.clear();
    }
}

pub(super) const WINDOW_ACTIVE_EVENT: &str = "observatory:window-active";
const WATCHER_EVENT_EMIT_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Default)]
struct WatcherHealth {
    generation: u64,
    status: WatcherStatus,
    last_event_emitted_at: Option<Instant>,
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
    last_full_scan_at: StdMutex<Option<Instant>>,
    pending_rescan: AtomicBool,
    agents: StdMutex<AgentRegistry>,
    remote_snapshot: StdMutex<RemoteSnapshotCache>,
    remote_events: StdMutex<RemoteEventsCache>,
    settings_warnings: StdMutex<Vec<String>>,
    window_active: AtomicBool,
    demo_launch: Option<DemoLaunchConfig>,
    _demo_temp_dir: Option<tempfile::TempDir>,
}

impl<R: Runtime> AppState<R> {
    pub fn new(app: AppHandle<R>) -> Result<Arc<Self>, String> {
        let demo_launch = DemoLaunchConfig::from_env()?;
        let (data_dir, demo_temp_dir) = if let Some(demo) = &demo_launch {
            if let Some(custom_dir) = &demo.data_dir {
                create_private_dir(custom_dir)
                    .map_err(|_| "Could not create the demo data folder".to_string())?;
                (custom_dir.clone(), None)
            } else {
                let temp_dir = tempfile::Builder::new()
                    .prefix("repo-observatory-demo-")
                    .tempdir()
                    .map_err(|_| "Could not create an ephemeral demo folder".to_string())?;
                let path = temp_dir.path().to_path_buf();
                (path, Some(temp_dir))
            }
        } else {
            let data_dir = app
                .path()
                .app_data_dir()
                .map_err(|_| "Could not resolve the application data folder".to_string())?;
            create_private_dir(&data_dir)
                .map_err(|_| "Could not create the application data folder".to_string())?;
            (data_dir, None)
        };

        let settings_store = SettingsStore::new(data_dir.clone());
        let (mut settings, mut warnings) = if demo_launch.is_some() {
            (Settings::default(), Vec::new())
        } else {
            settings_store.load()
        };
        if let Some(demo) = &demo_launch {
            demo.apply_to_settings(&mut settings);
            warnings.clear();
        }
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
            last_full_scan_at: StdMutex::new(None),
            pending_rescan: AtomicBool::new(false),
            agents: StdMutex::new(AgentRegistry::default()),
            remote_snapshot: StdMutex::new(RemoteSnapshotCache::default()),
            remote_events: StdMutex::new(RemoteEventsCache::default()),
            settings_warnings: StdMutex::new(warnings),
            window_active: AtomicBool::new(true),
            demo_launch,
            _demo_temp_dir: demo_temp_dir,
        }))
    }

    pub fn demo_launch(&self) -> Option<&DemoLaunchConfig> {
        self.demo_launch.as_ref()
    }

    pub(super) fn set_window_active(&self, active: bool) {
        if self.window_active.swap(active, Ordering::AcqRel) != active {
            let _ = self.app.emit(WINDOW_ACTIVE_EVENT, active);
        }
    }

    pub(super) fn sync_window_active(&self) {
        let Some(window) = self.app.get_webview_window("main") else {
            return;
        };
        let visible = matches!(window.is_visible(), Ok(true));
        let minimized = matches!(window.is_minimized(), Ok(true));
        self.set_window_active(visible && !minimized);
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

    async fn cached_snapshot(&self) -> Option<(WorkspaceSnapshot, Vec<String>)> {
        let inner = self.inner.lock().await;
        inner
            .snapshot
            .as_ref()
            .map(|snapshot| (snapshot.clone(), inner.base_warnings.clone()))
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
        let watch_enabled = self.settings.read().await.watch_workspace;
        let root = if watch_enabled {
            self.current_root().await
        } else {
            None
        };
        let mut manager = self.watcher.lock().await;
        let generation = {
            let mut health = self
                .watcher_health
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            health.generation += 1;
            health.last_event_emitted_at = None;
            health.generation
        };
        self.pending_rescan.store(false, Ordering::Release);
        manager.restart(self.clone(), root, generation);
    }

    pub(super) fn record_full_scan_completed(&self) {
        let mut guard = self
            .last_full_scan_at
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(Instant::now());
        self.pending_rescan.store(false, Ordering::Release);
    }

    pub(super) fn remaining_full_rescan_cooldown(&self, cooldown: Duration) -> Option<Duration> {
        let guard = self
            .last_full_scan_at
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.and_then(|at| {
            let elapsed = at.elapsed();
            (elapsed < cooldown).then(|| cooldown.saturating_sub(elapsed))
        })
    }

    /// Arms at most one deferred full rescan after cooldown expires so overflow/need_rescan
    /// bursts are never silently dropped.
    pub(super) fn schedule_deferred_rescan(self: &Arc<Self>, generation: u64, delay: Duration) {
        if self.pending_rescan.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let Some(state) = weak.upgrade() else {
                return;
            };
            if state.watcher_generation() != generation {
                return;
            }
            if !state.pending_rescan.swap(false, Ordering::AcqRel) {
                return;
            }
            state.handle_watcher_batch(generation, Vec::new(), true).await;
        });
    }

    fn update_watcher_status(&self, generation: u64, update: impl FnOnce(&mut WatcherStatus)) {
        let mut health = self
            .watcher_health
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if health.generation == generation {
            update(&mut health.status);
            health.last_event_emitted_at = Some(Instant::now());
            let _ = self.app.emit("observatory:watcher-status", &health.status);
        }
    }

    pub(crate) fn set_watcher_status(&self, generation: u64, status: WatcherStatus) {
        self.update_watcher_status(generation, |current| *current = status);
    }

    /// Updates `last_event_at` for meaningful watcher activity and throttles redundant IPC
    /// emissions while healthy so rapid agent bursts do not trigger root React re-renders.
    fn note_watcher_event(&self, generation: u64) {
        let mut health = self
            .watcher_health
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if health.generation != generation {
            return;
        }
        let cleared_error = health.status.active && health.status.error.is_some();
        health.status.last_event_at = Some(now_iso());
        if health.status.active {
            health.status.error = None;
        }
        let should_emit = cleared_error
            || health
                .last_event_emitted_at
                .map_or(true, |last| last.elapsed() >= WATCHER_EVENT_EMIT_INTERVAL);
        if should_emit {
            health.last_event_emitted_at = Some(Instant::now());
            let _ = self.app.emit("observatory:watcher-status", &health.status);
        }
    }

    /// Clears a stale watcher error when a healthy no-op batch arrives without emitting status
    /// updates during normal idle/unchanged events.
    fn clear_watcher_error_if_needed(&self, generation: u64) {
        let mut health = self
            .watcher_health
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if health.generation == generation && health.status.active && health.status.error.is_some() {
            health.status.last_event_at = Some(now_iso());
            health.status.error = None;
            health.last_event_emitted_at = Some(Instant::now());
            let _ = self.app.emit("observatory:watcher-status", &health.status);
        }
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
        self.sync_remote_cache().await;
    }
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
            if let Some(demo) = state.demo_launch() {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.set_size(tauri::LogicalSize::new(
                        f64::from(demo.width),
                        f64::from(demo.height),
                    ));
                    if let Some(title) = &demo.window_title {
                        let _ = window.set_title(title);
                    }
                    let _ = window.center();
                }
            } else {
                if tray::init(app.handle(), &state).is_err() {
                    state.add_settings_warning("Menu bar icon is unavailable");
                }
                let telemetry_state = state.clone();
                tauri::async_runtime::spawn(async move {
                    telemetry_state.run_agent_telemetry().await;
                });
                let remote_state = state.clone();
                tauri::async_runtime::spawn(async move {
                    remote_state.run_remote_snapshot_watcher().await;
                });
            }
            tauri::async_runtime::spawn(async move {
                state.initialize().await;
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    let is_demo = window
                        .app_handle()
                        .try_state::<Arc<AppState>>()
                        .is_some_and(|state| state.demo_launch().is_some());
                    if is_demo {
                        return;
                    }
                    #[cfg(target_os = "macos")]
                    {
                        api.prevent_close();
                        let _ = window.hide();
                        if let Some(state) = window.app_handle().try_state::<Arc<AppState>>() {
                            state.set_window_active(false);
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        let state = window.app_handle().try_state::<Arc<AppState>>();
                        let keep_in_tray = state
                            .as_ref()
                            .and_then(|state| {
                                state
                                    .settings
                                    .try_read()
                                    .ok()
                                    .map(|settings| settings.show_tray_icon)
                            })
                            .unwrap_or(false);
                        if keep_in_tray {
                            api.prevent_close();
                            let _ = window.hide();
                            if let Some(state) = state {
                                state.set_window_active(false);
                            }
                        }
                    }
                }
                tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Focused(_) => {
                    if let Some(state) = window.app_handle().try_state::<Arc<AppState>>() {
                        state.sync_window_active();
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_workspace,
            commands::scan_workspace,
            commands::refresh_workspace,
            commands::get_repository_detail,
            commands::get_repository_diff,
            commands::get_carbon_diff,
            commands::get_commit_graph,
            commands::get_commit_detail,
            commands::get_commit_file_diff,
            commands::get_stash_diff,
            commands::list_repository_directory,
            commands::read_repository_file,
            commands::get_settings,
            commands::update_settings,
            commands::open_in_finder,
            commands::open_in_terminal,
            commands::open_in_editor,
            commands::get_available_editors,
            commands::get_watcher_status,
            commands::get_active_agents,
            commands::get_remote_snapshot,
            commands::get_remote_events,
            commands::focus_agent_session,
            commands::launch_agent_playbook,
            commands::get_demo_launch,
            commands::report_demo_ready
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
