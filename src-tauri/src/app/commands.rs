use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use tauri::{AppHandle, Manager, Runtime, State};

use crate::commit_graph::{CommitDetail, CommitGraphPage};
use crate::contracts::{
    CarbonDiffResult, DiffResult, InstalledEditor, RepositoryDetail, Settings, SettingsPatch,
    WatcherStatus, WorkspaceSnapshot,
};
use crate::editor;
use crate::error::AppError;
use crate::groups;
use crate::harness::{ActiveAgents, HarnessKind, PlaybookId};
use crate::metadata;
use crate::remote_events::RemoteEventsLog;
use crate::remote_snapshot::RemoteSnapshot;
use crate::settings;
use crate::tree::{self, DirectoryListing, FilePreview};

use super::demo::{DemoLaunchView, DemoReadyPayload};
use super::scan::resolve_root;
use super::AppState;

impl<R: Runtime> AppState<R> {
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
            repo_groups: repo_groups_patch,
            watch_workspace,
            detect_local_agents,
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
        let existing_groups = if repo_groups_patch.is_some() {
            Some(self.settings.read().await.repo_groups.clone())
        } else {
            None
        };
        let repo_groups = match repo_groups_patch {
            Some(values) => Some(
                groups::validate_repo_groups_preserving_roots(
                    &values,
                    existing_groups.as_deref().unwrap_or(&[]),
                )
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

        let (candidate, previous_pinned, exclusions_changed, watcher_toggled, agents_disabled) = {
            let settings_guard = self.settings.read().await;
            let mut candidate = settings_guard.clone();
            let previous_excluded = candidate.excluded_folders.clone();
            let previous_watch = candidate.watch_workspace;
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
            if let Some(repo_groups) = &repo_groups {
                candidate.repo_groups = repo_groups.clone();
            }
            if let Some(watch_workspace) = watch_workspace {
                candidate.watch_workspace = watch_workspace;
            }
            if let Some(detect_local_agents) = detect_local_agents {
                candidate.detect_local_agents = detect_local_agents;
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
            let watcher_toggled = candidate.watch_workspace != previous_watch;
            let agents_disabled = !candidate.detect_local_agents;
            (
                candidate,
                settings_guard.pinned_repos.clone(),
                exclusions_changed,
                watcher_toggled,
                agents_disabled,
            )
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

        if agents_disabled {
            self.clear_agents();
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
                self.sync_remote_cache().await;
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
                    if watcher_toggled {
                        self.restart_watcher_locked().await;
                    }
                    self.refresh_tray().await;
                }
            }
        }
        Ok(candidate)
    }

    async fn validate_confined_path(&self, input: &str) -> Result<PathBuf, AppError> {
        let root = self
            .current_root()
            .await
            .ok_or_else(|| AppError::new("No workspace folder is selected"))?;
        if input.is_empty() || input.len() > 4_096 || input.contains('\0') {
            return Err(AppError::new("Path is invalid"));
        }
        let path = crate::platform::canonicalize_path(input)
            .map_err(|_| AppError::new("Path does not exist"))?;
        if !crate::platform::path_is_within(&root, &path) {
            return Err(AppError::new(
                "Path is outside the selected workspace folder",
            ));
        }
        Ok(path)
    }

    pub async fn open_path(&self, input: &str, terminal: bool) -> Result<(), AppError> {
        let path = self.validate_confined_path(input).await?;
        open_confined_path(&path, terminal)
    }

    pub async fn open_in_editor(&self, input: &str) -> Result<(), AppError> {
        let path = self.validate_confined_path(input).await?;
        let preference = self.settings.read().await.preferred_editor;
        tokio::task::spawn_blocking(move || editor::open_path_in_editor(&path, preference))
            .await
            .map_err(|_| AppError::new("Could not open the path in the editor"))?
    }

    pub async fn list_repository_directory(
        &self,
        id: &str,
        dir_path: Option<String>,
    ) -> Result<DirectoryListing, AppError> {
        let repo_path = self.lookup_repository_path(id).await?;
        tokio::task::spawn_blocking(move || tree::list_directory(&repo_path, dir_path.as_deref()))
            .await
            .map_err(|_| AppError::new("Could not list directory contents"))?
    }

    pub async fn read_repository_file(
        &self,
        id: &str,
        file_path: String,
    ) -> Result<FilePreview, AppError> {
        let repo_path = self.lookup_repository_path(id).await?;
        tokio::task::spawn_blocking(move || tree::read_file_preview(&repo_path, &file_path))
            .await
            .map_err(|_| AppError::new("Could not read file contents"))?
    }
}

fn open_confined_path(path: &Path, terminal: bool) -> Result<(), AppError> {
    #[cfg(target_os = "macos")]
    {
        if !Path::new("/usr/bin/open").is_file() {
            return Err(AppError::new("Finder integration is unavailable"));
        }
        let mut command = Command::new("/usr/bin/open");
        if terminal {
            command.arg("-a").arg("Terminal").arg(path);
        } else {
            command.arg("-R").arg(path);
        }
        let status = command
            .status()
            .map_err(|_| AppError::new("Could not open the path"))?;
        if !status.success() {
            return Err(AppError::new("Could not open the path"));
        }
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        if terminal {
            let wt = resolve_windows_terminal();
            if let Some(wt_path) = wt {
                let mut command = Command::new(wt_path);
                command.arg("-d").arg(path);
                command
                    .spawn()
                    .map_err(|_| AppError::new("Could not open Windows Terminal"))?;
                return Ok(());
            }
            let powershell_path = crate::platform::windows_system_binary(&[
                "System32",
                "WindowsPowerShell",
                "v1.0",
                "powershell.exe",
            ]);
            let mut fallback = if powershell_path.is_file() {
                Command::new(powershell_path)
            } else {
                Command::new("powershell.exe")
            };
            fallback.current_dir(path).arg("-NoExit");
            fallback
                .spawn()
                .map_err(|_| AppError::new("Could not open Terminal"))?;
            return Ok(());
        }
        // explorer.exe often exits with code 1 even on success when delegating to an existing
        // Explorer process, so spawning without asserting exit status is the standard behavior.
        use std::os::windows::process::CommandExt;
        let explorer_path = crate::platform::windows_system_binary(&["explorer.exe"]);
        let select_arg = crate::platform::windows_explorer_select_raw_arg(path)?;
        let mut command = if explorer_path.is_file() {
            Command::new(explorer_path)
        } else {
            Command::new("explorer.exe")
        };
        command.raw_arg(select_arg);
        command
            .spawn()
            .map_err(|_| AppError::new("Could not open the path in Explorer"))?;
        Ok(())
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = (path, terminal);
        Err(AppError::new("OS file manager integration is unavailable"))
    }
}

#[cfg(target_os = "windows")]
fn resolve_windows_terminal() -> Option<PathBuf> {
    if let Some(path_env) = std::env::var_os("PATH") {
        for entry in std::env::split_paths(&path_env) {
            if !entry.is_absolute() {
                continue;
            }
            let candidate = entry.join("wt.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        let candidate = PathBuf::from(local)
            .join("Microsoft")
            .join("WindowsApps")
            .join("wt.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        if let Some(state) = app.try_state::<Arc<AppState<R>>>() {
            state.set_window_active(true);
        }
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
) -> Result<DiffResult, AppError> {
    let state = Arc::clone(state.inner());
    state
        .repository_diff(&id, mode, file_path, compare_ref)
        .await
}

#[tauri::command]
pub async fn get_carbon_diff(
    state: State<'_, Arc<AppState>>,
    id: String,
    file_path: String,
) -> Result<CarbonDiffResult, AppError> {
    let state = Arc::clone(state.inner());
    state.repository_carbon_diff(&id, file_path).await
}

#[tauri::command]
pub async fn get_commit_graph(
    state: State<'_, Arc<AppState>>,
    id: String,
    scope: Option<String>,
    limit: Option<usize>,
) -> Result<CommitGraphPage, AppError> {
    let state = Arc::clone(state.inner());
    state.repository_commit_graph(&id, scope, limit).await
}

#[tauri::command]
pub async fn get_commit_detail(
    state: State<'_, Arc<AppState>>,
    id: String,
    hash: String,
) -> Result<CommitDetail, AppError> {
    let state = Arc::clone(state.inner());
    state.repository_commit_detail(&id, hash).await
}

#[tauri::command]
pub async fn get_commit_file_diff(
    state: State<'_, Arc<AppState>>,
    id: String,
    hash: String,
    file_path: String,
    previous_path: Option<String>,
) -> Result<DiffResult, AppError> {
    let state = Arc::clone(state.inner());
    state
        .repository_commit_file_diff(&id, hash, file_path, previous_path)
        .await
}

#[tauri::command]
pub async fn get_stash_diff(
    state: State<'_, Arc<AppState>>,
    id: String,
    index: usize,
) -> Result<DiffResult, AppError> {
    let state = Arc::clone(state.inner());
    state.repository_stash_diff(&id, index).await
}

#[tauri::command]
pub async fn list_repository_directory(
    state: State<'_, Arc<AppState>>,
    id: String,
    dir_path: Option<String>,
) -> Result<DirectoryListing, AppError> {
    let state = Arc::clone(state.inner());
    state.list_repository_directory(&id, dir_path).await
}

#[tauri::command]
pub async fn read_repository_file(
    state: State<'_, Arc<AppState>>,
    id: String,
    file_path: String,
) -> Result<FilePreview, AppError> {
    let state = Arc::clone(state.inner());
    state.read_repository_file(&id, file_path).await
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
pub async fn get_remote_snapshot(
    state: State<'_, Arc<AppState>>,
) -> Result<Option<RemoteSnapshot>, AppError> {
    let state = Arc::clone(state.inner());
    Ok(state.sync_remote_snapshot().await)
}

#[tauri::command]
pub async fn get_remote_events(
    state: State<'_, Arc<AppState>>,
) -> Result<Option<RemoteEventsLog>, AppError> {
    let state = Arc::clone(state.inner());
    Ok(state.sync_remote_events().await)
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

#[tauri::command]
pub async fn get_demo_launch(
    state: State<'_, Arc<AppState>>,
) -> Result<Option<DemoLaunchView>, AppError> {
    Ok(state.demo_launch().map(|demo| demo.to_view()))
}

#[tauri::command]
pub async fn report_demo_ready(
    state: State<'_, Arc<AppState>>,
    payload: DemoReadyPayload,
) -> Result<(), AppError> {
    let Some(demo) = state.demo_launch() else {
        return Ok(());
    };
    demo.write_ready_signal(&payload).map_err(AppError::new)
}
