use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tauri::{Emitter, Runtime};
use tokio::sync::mpsc;

use crate::remote_events::{self, RemoteEventsLog, REMOTE_EVENTS_FILE};
use crate::remote_snapshot::{self, RemoteSnapshot, REMOTE_SNAPSHOT_FILE};

use super::AppState;

pub const REMOTE_SNAPSHOT_UPDATED_EVENT: &str = "observatory:remote-snapshot-updated";
pub const REMOTE_EVENTS_UPDATED_EVENT: &str = "observatory:remote-events-updated";

const REMOTE_WATCH_DEBOUNCE: Duration = Duration::from_millis(250);
const REMOTE_WATCH_CHANNEL_CAPACITY: usize = 16;

#[derive(Default)]
pub(super) struct RemoteSnapshotCache {
    root: Option<PathBuf>,
    snapshot: Option<RemoteSnapshot>,
}

#[derive(Default)]
pub(super) struct RemoteEventsCache {
    root: Option<PathBuf>,
    log: Option<RemoteEventsLog>,
}

fn is_remote_cache_event(event: &notify::Event) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    if event.need_rescan() {
        return true;
    }
    event.paths.iter().any(|path| {
        matches!(
            path.file_name(),
            Some(name)
                if name == OsStr::new(REMOTE_SNAPSHOT_FILE)
                    || name == OsStr::new(REMOTE_EVENTS_FILE)
        )
    })
}

impl<R: Runtime> AppState<R> {
    /// Synchronously clears cached remote snapshot and transition events when the workspace root is cleared.
    pub(super) fn clear_remote_cache(&self) {
        self.clear_remote_snapshot_cache();
        self.clear_remote_events_cache();
    }

    /// Synchronously clears any cached remote snapshot when the workspace root is cleared.
    pub(super) fn clear_remote_snapshot_cache(&self) {
        let had_snapshot = {
            let mut cache = self
                .remote_snapshot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let had = cache.snapshot.is_some();
            cache.root = None;
            cache.snapshot = None;
            had
        };
        if had_snapshot {
            let _ = self
                .app
                .emit(REMOTE_SNAPSHOT_UPDATED_EVENT, &None::<RemoteSnapshot>);
        }
    }

    /// Synchronously clears any cached remote events log when the workspace root is cleared.
    pub(super) fn clear_remote_events_cache(&self) {
        let had_log = {
            let mut cache = self
                .remote_events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let had = cache.log.is_some();
            cache.root = None;
            cache.log = None;
            had
        };
        if had_log {
            let _ = self
                .app
                .emit(REMOTE_EVENTS_UPDATED_EVENT, &None::<RemoteEventsLog>);
        }
    }

    /// Syncs both `remote-snapshot.json` and `remote-events.json` offline for the active root.
    pub async fn sync_remote_cache(&self) {
        let _ = self.sync_remote_snapshot().await;
        let _ = self.sync_remote_events().await;
    }

    /// Reads `remote-snapshot.json` strictly offline for the active workspace root, updates the
    /// cache, and emits `observatory:remote-snapshot-updated` whenever the effective payload
    /// changes (including transitions to or from `None`).
    pub async fn sync_remote_snapshot(&self) -> Option<RemoteSnapshot> {
        let root = self.current_root().await;
        let Some(active_root) = root else {
            self.clear_remote_snapshot_cache();
            return None;
        };

        let data_dir = self.data_dir.clone();
        let root_for_read = active_root.clone();
        let loaded = tokio::task::spawn_blocking(move || {
            remote_snapshot::load_remote_snapshot(&data_dir, Some(root_for_read.as_path()))
        })
        .await
        .unwrap_or(None);

        // Discard stale reads if the active workspace root changed while disk I/O was in flight.
        if self.current_root().await.as_deref() != Some(active_root.as_path()) {
            let cache = self
                .remote_snapshot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            return cache.snapshot.clone();
        }

        let changed = {
            let mut cache = self
                .remote_snapshot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let changed = cache.snapshot != loaded;
            cache.root = Some(active_root);
            cache.snapshot = loaded.clone();
            changed
        };
        if changed {
            let _ = self.app.emit(REMOTE_SNAPSHOT_UPDATED_EVENT, &loaded);
        }
        loaded
    }

    /// Reads `remote-events.json` strictly offline for the active workspace root, updates the
    /// cache, and emits `observatory:remote-events-updated` whenever the effective payload
    /// changes (including transitions to or from `None`).
    pub async fn sync_remote_events(&self) -> Option<RemoteEventsLog> {
        let root = self.current_root().await;
        let Some(active_root) = root else {
            self.clear_remote_events_cache();
            return None;
        };

        let data_dir = self.data_dir.clone();
        let root_for_read = active_root.clone();
        let loaded = tokio::task::spawn_blocking(move || {
            remote_events::load_remote_events(&data_dir, Some(root_for_read.as_path()))
        })
        .await
        .unwrap_or(None);

        // Discard stale reads if the active workspace root changed while disk I/O was in flight.
        if self.current_root().await.as_deref() != Some(active_root.as_path()) {
            let cache = self
                .remote_events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            return cache.log.clone();
        }

        let changed = {
            let mut cache = self
                .remote_events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let changed = cache.log != loaded;
            cache.root = Some(active_root);
            cache.log = loaded.clone();
            changed
        };
        if changed {
            let _ = self.app.emit(REMOTE_EVENTS_UPDATED_EVENT, &loaded);
        }
        loaded
    }

    /// Watches the application data directory non-recursively for local atomic writes to
    /// `remote-snapshot.json` and `remote-events.json`. Ignores all other files (such as
    /// `settings.json`, `activity.json`, and temporary files) and performs zero polling when idle.
    pub async fn run_remote_snapshot_watcher(self: Arc<Self>) {
        let (tx, mut rx) = mpsc::channel::<()>(REMOTE_WATCH_CHANNEL_CAPACITY);
        let Ok(mut watcher) = RecommendedWatcher::new(
            move |result: notify::Result<notify::Event>| {
                if let Ok(event) = result {
                    if is_remote_cache_event(&event) {
                        let _ = tx.try_send(());
                    }
                }
            },
            notify::Config::default(),
        ) else {
            return;
        };

        if watcher
            .watch(&self.data_dir, RecursiveMode::NonRecursive)
            .is_err()
        {
            return;
        }

        let _keep_alive = watcher;
        while rx.recv().await.is_some() {
            tokio::time::sleep(REMOTE_WATCH_DEBOUNCE).await;
            while rx.try_recv().is_ok() {}
            self.sync_remote_cache().await;
        }
    }
}
