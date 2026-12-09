use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::contracts::RepositoryActivity;
use crate::fs_util::{read_bounded_utf8, write_atomic, BoundedRead};
use crate::time_util::normalize_iso;

const STORE_VERSION: u32 = 1;
/// Version of the `activity_fingerprint` composition computed by `git::observe_status`.
/// Increment whenever the inputs to `activity_fingerprint` change so existing records silently
/// re-anchor per repository (including across multiple roots) without rewriting `lastChangedAt`.
pub const FINGERPRINT_VERSION: u32 = 2;
const LEGACY_FINGERPRINT_VERSION: u32 = 1;
const STORE_FILE: &str = "activity.json";
const MAX_RECORDS: usize = 500;
const MAX_FILE_BYTES: usize = 512 * 1024;
const MAX_PATH_LENGTH: usize = 4_096;
const MAX_TIMESTAMP_LENGTH: usize = 40;

const LIMIT_WARNING: &str = "Repository activity history is limited to 500 repositories; the least recently observed entries were dropped";
const SIZE_WARNING: &str =
    "Repository activity history exceeded the local size limit; the oldest entries were dropped";
const LOAD_SIZE_WARNING: &str =
    "Repository activity history exceeded the local size limit; a new baseline was started";
const PERSIST_WARNING: &str = "Could not persist repository activity locally";
const UNREADABLE_WARNING: &str =
    "Repository activity history is unreadable; a new baseline was started";
const READONLY_SIZE_WARNING: &str =
    "Repository activity history exceeded the local size limit; the snapshot was ignored";
const READONLY_UNREADABLE_WARNING: &str =
    "Repository activity history is unreadable; the snapshot was ignored";
const READONLY_LIMIT_WARNING: &str =
    "Repository activity history is limited to 500 repositories; the least recently observed entries were ignored";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRecord {
    first_observed_at: String,
    last_observed_at: String,
    last_changed_at: Option<String>,
    fingerprint: String,
    fingerprint_version: u32,
}

#[derive(Debug, Serialize)]
struct StoreFile<'a> {
    version: u32,
    repositories: &'a BTreeMap<String, StoredRecord>,
}

struct Inner {
    loaded: bool,
    records: BTreeMap<String, StoredRecord>,
    dirty: bool,
    persist_failed: bool,
    limit_warning: Option<String>,
    unreadable: bool,
}

impl Inner {
    fn new() -> Self {
        Self {
            loaded: false,
            records: BTreeMap::new(),
            dirty: false,
            persist_failed: false,
            limit_warning: None,
            unreadable: false,
        }
    }
}

/// Bounded local observation journal. Only a canonical path, three timestamps and an opaque
/// fingerprint are stored; no content, diff, remote or credential ever reaches this file.
pub struct ActivityStore {
    directory: PathBuf,
    file: PathBuf,
    now: Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>,
    inner: Mutex<Inner>,
    load_lock: Mutex<()>,
    persist_lock: Mutex<()>,
}

impl ActivityStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self::with_clock(directory, Arc::new(Utc::now))
    }

    pub fn with_clock(
        directory: impl Into<PathBuf>,
        now: Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>,
    ) -> Self {
        let directory = directory.into();
        let file = directory.join(STORE_FILE);
        Self {
            directory,
            file,
            now,
            inner: Mutex::new(Inner::new()),
            load_lock: Mutex::new(()),
            persist_lock: Mutex::new(()),
        }
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn load(&self) {
        // Cold loading and its merge must be one synchronized operation: otherwise a slower
        // loader could merge the old file over a record another caller already persisted.
        let _load_guard = self
            .load_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        {
            let inner = self.inner();
            if inner.loaded {
                return;
            }
        }

        let parsed_store = read_store_file(&self.file, MAX_FILE_BYTES as u64);

        let mut inner = self.inner();
        match parsed_store {
            StoreRead::Absent => {}
            StoreRead::TooLarge => inner.limit_warning = Some(LOAD_SIZE_WARNING.to_string()),
            StoreRead::Unreadable => inner.unreadable = true,
            StoreRead::Value(value) => {
                if !apply_store_value(&value, &mut inner.records) {
                    inner.unreadable = true;
                }
            }
        }
        inner.loaded = true;
        prune(&mut inner);
    }

    pub fn observe(&self, repo_path: &str, fingerprint: &str) -> Option<RepositoryActivity> {
        let activity = self.observe_deferred(repo_path, fingerprint)?;
        self.flush();
        Some(activity)
    }

    /// Records one observation in memory without writing to disk yet. Batch callers (full scans
    /// and watcher refreshes) should call [`Self::flush`] once after inspecting the batch so the
    /// activity store is rewritten at most once instead of once per repository.
    pub fn observe_deferred(
        &self,
        repo_path: &str,
        fingerprint: &str,
    ) -> Option<RepositoryActivity> {
        if !is_stored_path(repo_path) || !is_fingerprint(fingerprint) {
            return None;
        }
        self.load();

        let now = (self.now)().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let activity;
        {
            let mut inner = self.inner();
            let existing = inner.records.get(repo_path).cloned();
            let record = match existing {
                Some(existing) => StoredRecord {
                    first_observed_at: existing.first_observed_at,
                    last_observed_at: now.clone(),
                    last_changed_at: if existing.fingerprint_version != FINGERPRINT_VERSION
                        || existing.fingerprint == fingerprint
                    {
                        existing.last_changed_at
                    } else {
                        Some(now)
                    },
                    fingerprint: fingerprint.to_string(),
                    fingerprint_version: FINGERPRINT_VERSION,
                },
                None => StoredRecord {
                    first_observed_at: now.clone(),
                    last_observed_at: now,
                    last_changed_at: None,
                    fingerprint: fingerprint.to_string(),
                    fingerprint_version: FINGERPRINT_VERSION,
                },
            };
            activity = RepositoryActivity {
                first_observed_at: record.first_observed_at.clone(),
                last_observed_at: record.last_observed_at.clone(),
                last_changed_at: record.last_changed_at.clone(),
            };
            inner.records.insert(repo_path.to_string(), record);
            prune(&mut inner);
            inner.dirty = true;
        }
        Some(activity)
    }

    /// Persists any pending in-memory observations with a single atomic write.
    pub fn flush(&self) {
        self.persist();
    }

    pub fn warnings(&self) -> Vec<String> {
        let inner = self.inner();
        let mut warnings = Vec::new();
        if inner.persist_failed {
            warnings.push(PERSIST_WARNING.to_string());
        }
        if inner.unreadable {
            warnings.push(UNREADABLE_WARNING.to_string());
        }
        if let Some(warning) = &inner.limit_warning {
            warnings.push(warning.clone());
        }
        warnings
    }

    /// Writes coalesce: concurrent observations update the in-memory map, and the writer always
    /// serializes the latest snapshot. A failed write keeps the history dirty for a later retry.
    fn persist(&self) {
        let _guard = self
            .persist_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            let payload = {
                let mut inner = self.inner();
                if !inner.dirty {
                    return;
                }
                inner.dirty = false;
                serialize_bounded(&mut inner)
            };
            match payload {
                Some(payload) => {
                    match write_atomic(&self.directory, &self.file, payload.as_bytes()) {
                        Ok(()) => {
                            self.inner().persist_failed = false;
                        }
                        Err(_) => {
                            let mut inner = self.inner();
                            inner.persist_failed = true;
                            inner.dirty = true;
                            return;
                        }
                    }
                }
                None => return,
            }
        }
    }
}

/// Pure read-only snapshot of the observation journal. It never creates, truncates or rewrites
/// `activity.json`, including for an unreadable, oversized or obsolete file. Validation and
/// bounds are the same as the writable store: only canonical absolute paths, bounded timestamps
/// and opaque fingerprints survive, and the record limit is enforced without persisting the
/// pruned snapshot.
pub fn load_readonly_records(
    directory: impl AsRef<Path>,
) -> (BTreeMap<String, RepositoryActivity>, Vec<String>) {
    let file = directory.as_ref().join(STORE_FILE);
    let mut warnings = Vec::new();
    let mut stored = BTreeMap::new();

    match read_store_file(&file, MAX_FILE_BYTES as u64) {
        StoreRead::Absent => return (BTreeMap::new(), warnings),
        StoreRead::TooLarge => {
            warnings.push(READONLY_SIZE_WARNING.to_string());
            return (BTreeMap::new(), warnings);
        }
        StoreRead::Unreadable => {
            warnings.push(READONLY_UNREADABLE_WARNING.to_string());
            return (BTreeMap::new(), warnings);
        }
        StoreRead::Value(value) => {
            if !apply_store_value(&value, &mut stored) {
                warnings.push(READONLY_UNREADABLE_WARNING.to_string());
                return (BTreeMap::new(), warnings);
            }
        }
    }
    if prune_records(&mut stored) {
        warnings.push(READONLY_LIMIT_WARNING.to_string());
    }
    let records = stored
        .into_iter()
        .map(|(path, record)| {
            (
                path,
                RepositoryActivity {
                    first_observed_at: record.first_observed_at,
                    last_observed_at: record.last_observed_at,
                    last_changed_at: record.last_changed_at,
                },
            )
        })
        .collect();
    (records, warnings)
}

enum StoreRead {
    Absent,
    TooLarge,
    Unreadable,
    Value(Value),
}

/// One bounded read-only open shared by the writable store's cold load and the pure snapshot
/// loader. The file is never written here; absent and non-regular entries are simply absent.
fn read_store_file(file: &Path, max_bytes: u64) -> StoreRead {
    match read_bounded_utf8(file, max_bytes) {
        BoundedRead::Missing | BoundedRead::NotRegular => StoreRead::Absent,
        BoundedRead::TooLarge => StoreRead::TooLarge,
        BoundedRead::Unreadable => StoreRead::Unreadable,
        BoundedRead::Text(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) => StoreRead::Value(value),
            Err(_) => StoreRead::Unreadable,
        },
    }
}

fn apply_store_value(value: &Value, records: &mut BTreeMap<String, StoredRecord>) -> bool {
    let Some(store) = value.as_object() else {
        return false;
    };
    if store.get("version").and_then(Value::as_u64) != Some(STORE_VERSION as u64) {
        return false;
    }
    let Some(repositories) = store.get("repositories").and_then(Value::as_object) else {
        return false;
    };
    for (path, record) in repositories {
        if !is_stored_path(path) {
            continue;
        }
        if let Some(record) = read_record(record) {
            records.insert(path.clone(), record);
        }
    }
    true
}

fn is_stored_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_PATH_LENGTH
        && Path::new(value).is_absolute()
        && !value.bytes().any(|byte| byte < 0x20)
}

fn is_fingerprint(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn read_timestamp(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    if text.is_empty() || text.len() > MAX_TIMESTAMP_LENGTH {
        return None;
    }
    normalize_iso(text)
}

fn read_record(value: &Value) -> Option<StoredRecord> {
    let object = value.as_object()?;
    let first_observed_at = read_timestamp(object.get("firstObservedAt")?)?;
    let last_observed_at = read_timestamp(object.get("lastObservedAt")?)?;
    let last_changed_value = object.get("lastChangedAt")?;
    let last_changed_at = if last_changed_value.is_null() {
        None
    } else {
        Some(read_timestamp(last_changed_value)?)
    };
    let fingerprint = object.get("fingerprint")?.as_str()?;
    if !is_fingerprint(fingerprint) {
        return None;
    }
    let fingerprint_version = match object.get("fingerprintVersion") {
        None => LEGACY_FINGERPRINT_VERSION,
        Some(raw) => {
            let parsed = raw.as_u64()?;
            u32::try_from(parsed).ok().filter(|&version| version >= 1)?
        }
    };
    Some(StoredRecord {
        first_observed_at,
        last_observed_at,
        last_changed_at,
        fingerprint: fingerprint.to_string(),
        fingerprint_version,
    })
}

fn prune(inner: &mut Inner) {
    if prune_records(&mut inner.records) {
        inner.limit_warning = Some(LIMIT_WARNING.to_string());
    }
}

fn prune_records(records: &mut BTreeMap<String, StoredRecord>) -> bool {
    if records.len() <= MAX_RECORDS {
        return false;
    }
    let mut ordered: Vec<(String, String)> = records
        .iter()
        .map(|(path, record)| (path.clone(), record.last_observed_at.clone()))
        .collect();
    ordered.sort_by(|left, right| left.1.cmp(&right.1));
    let excess = records.len() - MAX_RECORDS;
    for (path, _) in ordered.into_iter().take(excess) {
        records.remove(&path);
    }
    true
}

fn serialize(records: &BTreeMap<String, StoredRecord>) -> String {
    let file = StoreFile {
        version: STORE_VERSION,
        repositories: records,
    };
    let mut payload = serde_json::to_string(&file).unwrap_or_else(|_| "{}".to_string());
    payload.push('\n');
    payload
}

fn serialize_bounded(inner: &mut Inner) -> Option<String> {
    let mut payload = serialize(&inner.records);
    if payload.len() <= MAX_FILE_BYTES {
        return Some(payload);
    }

    inner.limit_warning = Some(SIZE_WARNING.to_string());
    let mut ordered: Vec<(String, String)> = inner
        .records
        .iter()
        .map(|(path, record)| (path.clone(), record.last_observed_at.clone()))
        .collect();
    ordered.sort_by(|left, right| left.1.cmp(&right.1));
    for (path, _) in ordered {
        if inner.records.len() <= 1 {
            break;
        }
        inner.records.remove(&path);
        payload = serialize(&inner.records);
        if payload.len() <= MAX_FILE_BYTES {
            return Some(payload);
        }
    }
    if payload.len() <= MAX_FILE_BYTES {
        Some(payload)
    } else {
        None
    }
}
