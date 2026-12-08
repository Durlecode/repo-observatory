use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tauri::{Emitter, Manager, Runtime};

use crate::contracts::NonGitFolder;
use crate::error::AppError;
use crate::git;
use crate::harness::{
    self, ActiveAgents, AgentSource, HarnessKind, PlaybookId, AGENTS_UPDATED_EVENT,
};
use crate::metadata;

use super::{AppState, Inner};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AgentScope {
    pub(super) root: PathBuf,
    pub(super) repositories: Vec<(String, PathBuf)>,
    pub(super) non_git_folders: Vec<NonGitFolder>,
}

#[derive(Default)]
pub(super) struct AgentRegistry {
    scope: Option<AgentScope>,
    payload: ActiveAgents,
}

pub(super) fn agent_scope_from_inner(inner: &Inner) -> Option<AgentScope> {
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

impl<R: Runtime> AppState<R> {
    pub(super) async fn agents_scope(&self) -> Option<AgentScope> {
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

    pub(super) fn commit_agents(&self, scope: Option<AgentScope>, payload: ActiveAgents) {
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
    pub(super) fn reconcile_agents(&self, scope: Option<AgentScope>) {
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

    pub(super) fn clear_agents(&self) {
        let cleared = {
            let mut registry = self
                .agents
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let had_payload = !registry.payload.sessions.is_empty()
                || !registry.payload.unversioned_sessions.is_empty()
                || registry.payload.tern_available;
            registry.payload = ActiveAgents::default();
            had_payload
        };
        if cleared {
            let _ = self.app.emit(AGENTS_UPDATED_EVENT, &ActiveAgents::default());
        }
    }

    fn main_window_is_inactive(&self) -> bool {
        let Some(window) = self.app.get_webview_window("main") else {
            return false;
        };
        let hidden = matches!(window.is_visible(), Ok(false));
        let minimized = matches!(window.is_minimized(), Ok(true));
        hidden || minimized
    }

    async fn telemetry_tick(self: &Arc<Self>) {
        if !self.settings.read().await.detect_local_agents {
            self.clear_agents();
            return;
        }
        if self.main_window_is_inactive() {
            return;
        }
        // Never compete with an active workspace scan or probe processes before the first
        // workspace snapshot has been committed.
        if self.scan_lock.try_lock().is_err() || self.cached_snapshot().await.is_none() {
            return;
        }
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
        if !self.settings.read().await.detect_local_agents {
            self.clear_agents();
            return;
        }
        // A scan may have changed the root or its repositories while Tern was inspected. The
        // comparison and the commit share the scan lock, so no rescan can interleave.
        let _guard = self.scan_lock.lock().await;
        if self.agents_scope().await.as_ref() != Some(&scope) {
            return;
        }
        self.commit_agents(Some(scope), payload);
    }

    pub async fn run_agent_telemetry(self: Arc<Self>) {
        #[cfg(windows)]
        let poll_interval = Duration::from_secs(30);
        #[cfg(not(windows))]
        let poll_interval = Duration::from_secs(4);

        let mut ticker = tokio::time::interval(poll_interval);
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
            let canonical = crate::platform::canonicalize_path(&root)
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
        let canonical = crate::platform::canonicalize_path(&path)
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
}
