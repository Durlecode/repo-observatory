use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

#[cfg(windows)]
use notify::event::ModifyKind;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tauri::Runtime;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::app::AppState;
use crate::contracts::WatcherStatus;
use crate::metadata::ExcludedFolders;

#[cfg(windows)]
const DEBOUNCE: Duration = Duration::from_millis(750);
#[cfg(not(windows))]
const DEBOUNCE: Duration = Duration::from_millis(350);
const EVENT_CHANNEL_CAPACITY: usize = 4_096;
const MAX_PENDING_PATHS: usize = 512;

const NOISY_NAMES: &[&str] = &[
    "node_modules",
    "target",
    ".next",
    ".turbo",
    ".cache",
    "dist",
    "build",
    "out",
    "vendor",
    "coverage",
    ".venv",
    "venv",
    "__pycache__",
    ".pnpm-store",
    ".local",
    ".repo-observatory",
    ".DS_Store",
];

pub fn is_noise_path(root: &Path, path: &Path) -> bool {
    // Only names below the configured root count: a root folder itself named `build` or `target`
    // must not suppress every event.
    let relative = path.strip_prefix(root).unwrap_or(path);
    let mut names: Vec<&OsStr> = Vec::new();
    for component in relative.components() {
        if let Component::Normal(name) = component {
            if NOISY_NAMES.iter().any(|noisy| name == OsStr::new(noisy)) {
                return true;
            }
            names.push(name);
        }
    }
    names.windows(3).any(|window| {
        window[0] == OsStr::new(".git")
            && window[1] == OsStr::new("objects")
            && window[2] == OsStr::new("pack")
    })
}

fn is_contained(root: &Path, target: &Path) -> bool {
    crate::platform::path_is_within(root, target)
}

/// Decides whether a raw event path reaches routing. Exclusion is checked against the current
/// repository map: metadata of a visible linked worktree stays routable even when its common
/// directory belongs to an excluded repository. A same-named file (or a deleted entry of unknown
/// type) is not treated as an excluded folder.
pub fn keep_event_path(
    root: &Path,
    path: &Path,
    excluded: &ExcludedFolders,
    repos: &[RouteRepo],
) -> bool {
    if is_noise_path(root, path) {
        return false;
    }
    let scoped = repos.iter().any(|repo| {
        is_contained(&repo.path, path)
            || is_contained(&repo.git_dir, path)
            || is_contained(&repo.common_dir, path)
    });
    scoped || !excluded.matches_event_path(root, path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteRepo {
    pub id: String,
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RouteResult {
    pub ids: HashSet<String>,
    pub rescan: bool,
}

/// Pure path-to-repository routing. Working-tree changes map to their repository; a specific
/// linked-worktree gitdir maps to that worktree; shared common metadata (refs, FETCH_HEAD,
/// worktrees/) maps to every repository sharing it. Creating or removing a `.git` marker asks for a
/// full discovery rescan because the repository set itself may have changed.
pub fn route_paths(repos: &[RouteRepo], paths: &[PathBuf]) -> RouteResult {
    let mut result = RouteResult::default();
    for path in paths {
        if path.file_name() == Some(OsStr::new(".git")) {
            let known_marker = repos.iter().any(|repo| {
                repo.git_dir == *path || repo.common_dir == *path || repo.path.join(".git") == *path
            });
            if !known_marker {
                result.rescan = true;
            }
        }

        let mut matched = false;
        let mut best_private: Option<&RouteRepo> = None;
        let mut best_depth = 0_usize;
        for repo in repos {
            if repo.git_dir != repo.common_dir && is_contained(&repo.git_dir, path) {
                let depth = repo.git_dir.components().count();
                if best_private.is_none() || depth > best_depth {
                    best_private = Some(repo);
                    best_depth = depth;
                }
            }
        }
        if let Some(repo) = best_private {
            result.ids.insert(repo.id.clone());
            // A linked worktree's HEAD changes that worktree's entry in the shared worktree list,
            // so refresh only repositories in the same common directory.
            if path == &repo.git_dir.join("HEAD") {
                for other in repos {
                    if other.common_dir == repo.common_dir {
                        result.ids.insert(other.id.clone());
                    }
                }
            }
            matched = true;
        }

        if !matched {
            // Each main worktree's index is private even though its gitdir is the common dir.
            if let Some(repo) = repos.iter().find(|repo| {
                repo.git_dir == repo.common_dir && path == &repo.common_dir.join("index")
            }) {
                result.ids.insert(repo.id.clone());
                matched = true;
            }
        }

        if !matched {
            // Shared metadata maps only to repositories sharing the deepest matching common dir.
            let mut best_common: Option<&Path> = None;
            let mut best_common_depth = 0_usize;
            for repo in repos {
                if is_contained(&repo.common_dir, path) {
                    let depth = repo.common_dir.components().count();
                    if best_common.is_none() || depth > best_common_depth {
                        best_common = Some(repo.common_dir.as_path());
                        best_common_depth = depth;
                    }
                }
            }
            if let Some(common_dir) = best_common {
                for repo in repos {
                    if repo.common_dir == common_dir {
                        result.ids.insert(repo.id.clone());
                    }
                }
                matched = true;
            }
        }

        if !matched {
            // Nested repositories: route only to the deepest enclosing working tree.
            let mut best_working: Option<&RouteRepo> = None;
            let mut best_working_depth = 0_usize;
            for repo in repos {
                if is_contained(&repo.path, path) {
                    let depth = repo.path.components().count();
                    if best_working.is_none() || depth > best_working_depth {
                        best_working = Some(repo);
                        best_working_depth = depth;
                    }
                }
            }
            if let Some(repo) = best_working {
                result.ids.insert(repo.id.clone());
            }
        }
    }
    result
}

pub struct WatcherManager {
    watcher: Option<RecommendedWatcher>,
    task: Option<JoinHandle<()>>,
}

impl WatcherManager {
    pub fn new() -> Self {
        Self {
            watcher: None,
            task: None,
        }
    }

    /// Stops the previous watcher before starting a new generation, so an old root's events can
    /// never be applied to the new workspace.
    pub fn restart<R: Runtime>(
        &mut self,
        state: Arc<AppState<R>>,
        root: Option<PathBuf>,
        generation: u64,
    ) {
        self.stop();
        let Some(root) = root else {
            state.set_watcher_status(generation, WatcherStatus::default());
            return;
        };

        let (sender, receiver) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let overflow = Arc::new(AtomicBool::new(false));
        let callback_overflow = Arc::clone(&overflow);
        let callback_sender = sender;

        let watch_root = root.clone();
        let mut watcher =
            match notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
                match result {
                    Ok(event) => {
                        if matches!(&event.kind, EventKind::Access(_)) {
                            return;
                        }
                        #[cfg(windows)]
                        if matches!(&event.kind, EventKind::Modify(ModifyKind::Metadata(_))) {
                            return;
                        }
                        let flags_rescan = event.need_rescan();
                        let pathless_rescan = event.paths.is_empty()
                            && matches!(&event.kind, EventKind::Any | EventKind::Other);
                        let rescan = flags_rescan || pathless_rescan;
                        let paths: Vec<PathBuf> = event
                            .paths
                            .into_iter()
                            .filter(|path| !is_noise_path(&watch_root, path))
                            .collect();
                        if paths.is_empty() && !rescan {
                            return;
                        }
                        if callback_sender
                            .try_send(WatcherEvent {
                                paths,
                                rescan,
                                error: None,
                            })
                            .is_err()
                        {
                            callback_overflow.store(true, Ordering::SeqCst);
                        }
                    }
                    Err(_) => {
                        if callback_sender
                            .try_send(WatcherEvent {
                                paths: Vec::new(),
                                rescan: false,
                                error: Some("File watcher reported an error".to_string()),
                            })
                            .is_err()
                        {
                            callback_overflow.store(true, Ordering::SeqCst);
                        }
                    }
                }
            }) {
                Ok(watcher) => watcher,
                Err(_) => {
                    state.set_watcher_status(
                        generation,
                        WatcherStatus {
                            active: false,
                            watching_root: None,
                            last_event_at: None,
                            error: Some("Could not start the file watcher".to_string()),
                        },
                    );
                    return;
                }
            };

        if watcher.watch(&root, RecursiveMode::Recursive).is_err() {
            state.set_watcher_status(
                generation,
                WatcherStatus {
                    active: false,
                    watching_root: None,
                    last_event_at: None,
                    error: Some("Could not watch the selected folder".to_string()),
                },
            );
            return;
        }

        let weak = Arc::downgrade(&state);
        let task = tokio::spawn(run_debounce(weak, receiver, overflow, generation));
        self.watcher = Some(watcher);
        self.task = Some(task);
        state.set_watcher_status(
            generation,
            WatcherStatus {
                active: true,
                watching_root: Some(root.to_string_lossy().into_owned()),
                last_event_at: None,
                error: None,
            },
        );
    }

    fn stop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.watcher = None;
    }
}

impl Drop for WatcherManager {
    fn drop(&mut self) {
        self.stop();
    }
}

struct WatcherEvent {
    paths: Vec<PathBuf>,
    rescan: bool,
    error: Option<String>,
}

struct AbortOnDrop(Option<JoinHandle<bool>>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

fn drain_batch(
    pending: &mut HashSet<PathBuf>,
    rescan: &mut bool,
    overflow: &AtomicBool,
) -> (Vec<PathBuf>, bool) {
    let mut paths: Vec<PathBuf> = pending.drain().collect();
    if paths.len() > MAX_PENDING_PATHS {
        paths.truncate(MAX_PENDING_PATHS);
        *rescan = true;
    }
    let do_rescan = *rescan || overflow.swap(false, Ordering::SeqCst);
    *rescan = false;
    (paths, do_rescan)
}

async fn run_debounce<R: Runtime>(
    state: Weak<AppState<R>>,
    mut receiver: mpsc::Receiver<WatcherEvent>,
    overflow: Arc<AtomicBool>,
    generation: u64,
) {
    let mut pending: HashSet<PathBuf> = HashSet::new();
    let mut rescan = false;
    let mut deadline: Option<Instant> = None;
    let mut in_flight = AbortOnDrop(None);

    loop {
        if let Some(handle) = in_flight.0.as_mut() {
            // Keep draining OS watcher events while a batch is inspecting or waiting on scan_lock
            // so the bounded mpsc channel does not overflow during heavy agent bursts or scans.
            tokio::select! {
                event = receiver.recv() => {
                    match event {
                        Some(event) => ingest_event(
                            &state,
                            generation,
                            event,
                            &mut pending,
                            &mut rescan,
                            &overflow,
                        ),
                        None => break,
                    }
                }
                result = handle => {
                    in_flight.0 = None;
                    if !matches!(result, Ok(true)) {
                        break;
                    }
                    if !pending.is_empty() || rescan || overflow.load(Ordering::SeqCst) {
                        deadline = Some(Instant::now() + DEBOUNCE);
                    }
                }
            }
            continue;
        }

        if deadline.is_none() {
            match receiver.recv().await {
                Some(event) => {
                    ingest_event(
                        &state,
                        generation,
                        event,
                        &mut pending,
                        &mut rescan,
                        &overflow,
                    );
                    deadline = Some(Instant::now() + DEBOUNCE);
                }
                None => break,
            }
            continue;
        }

        let Some(limit) = deadline else {
            continue;
        };
        match tokio::time::timeout_at(limit, receiver.recv()).await {
            Ok(Some(event)) => {
                ingest_event(
                    &state,
                    generation,
                    event,
                    &mut pending,
                    &mut rescan,
                    &overflow,
                );
                if Instant::now() >= limit {
                    let (paths, do_rescan) = drain_batch(&mut pending, &mut rescan, &overflow);
                    deadline = None;
                    in_flight.0 = Some(tokio::spawn(flush_batch(
                        state.clone(),
                        generation,
                        paths,
                        do_rescan,
                    )));
                }
            }
            Ok(None) => break,
            Err(_) => {
                let (paths, do_rescan) = drain_batch(&mut pending, &mut rescan, &overflow);
                deadline = None;
                in_flight.0 = Some(tokio::spawn(flush_batch(
                    state.clone(),
                    generation,
                    paths,
                    do_rescan,
                )));
            }
        }
    }
}

async fn flush_batch<R: Runtime>(
    state: Weak<AppState<R>>,
    generation: u64,
    paths: Vec<PathBuf>,
    do_rescan: bool,
) -> bool {
    let Some(current) = state.upgrade() else {
        return false;
    };
    if current.watcher_generation() != generation {
        return false;
    }
    current
        .handle_watcher_batch(generation, paths, do_rescan)
        .await;
    current.watcher_generation() == generation
}

fn ingest_event<R: Runtime>(
    state: &Weak<AppState<R>>,
    generation: u64,
    event: WatcherEvent,
    pending: &mut HashSet<PathBuf>,
    rescan: &mut bool,
    overflow: &AtomicBool,
) {
    if let Some(error) = event.error {
        if let Some(current) = state.upgrade() {
            current.note_watcher_error(generation, error);
        }
        *rescan = true;
        return;
    }
    if event.rescan {
        *rescan = true;
    }
    for path in event.paths {
        if pending.len() >= MAX_PENDING_PATHS {
            *rescan = true;
        } else {
            pending.insert(path);
        }
    }
    if overflow.swap(false, Ordering::SeqCst) {
        *rescan = true;
    }
}
