mod common;

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use repo_observatory::activity::{
    load_readonly_records, ActivityStore, FINGERPRINT_VERSION,
};
use repo_observatory::contracts::{ActivityThreshold, RepoGroup, Settings, SettingsPatch, Theme};
use repo_observatory::{metadata, settings};
use repo_observatory::settings::SettingsStore;
use serde_json::{json, Value};

use common::Fixture;

fn pin(index: u32) -> String {
    format!("{index:020x}")
}

fn fingerprint(character: char) -> String {
    std::iter::repeat(character).take(64).collect()
}

fn clock() -> (
    Arc<Mutex<DateTime<Utc>>>,
    Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>,
) {
    let value = Arc::new(Mutex::new(
        DateTime::parse_from_rfc3339("2026-01-02T03:04:05.000Z")
            .unwrap()
            .with_timezone(&Utc),
    ));
    let reader = Arc::clone(&value);
    let now: Arc<dyn Fn() -> DateTime<Utc> + Send + Sync> =
        Arc::new(move || *reader.lock().unwrap());
    (value, now)
}

#[test]
fn activity_baseline_change_and_reload() {
    let fixture = Fixture::new();
    let (clock_value, now) = clock();
    let store = ActivityStore::with_clock(fixture.root.clone(), now);
    let repo_path = fixture.root.join("repo-observatory-activity");
    let repo = repo_path.to_str().unwrap();

    let baseline = store.observe(repo, &fingerprint('a')).unwrap();
    assert_eq!(baseline.last_changed_at, None);

    {
        let mut current = clock_value.lock().unwrap();
        *current += Duration::seconds(5);
    }
    let unchanged = store.observe(repo, &fingerprint('a')).unwrap();
    assert_eq!(unchanged.last_changed_at, None);
    assert_ne!(unchanged.last_observed_at, baseline.last_observed_at);

    let changed = store.observe(repo, &fingerprint('b')).unwrap();
    assert!(changed.last_changed_at.is_some());
    assert_eq!(changed.first_observed_at, baseline.first_observed_at);

    assert!(store.observe(repo, "not-a-fingerprint").is_none());
    assert!(store.observe("relative/path", &fingerprint('c')).is_none());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(fixture.root.join("activity.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    let reloaded = ActivityStore::new(fixture.root.clone());
    let activity = reloaded.observe(repo, &fingerprint('b')).unwrap();
    assert_eq!(activity.first_observed_at, baseline.first_observed_at);
    assert_eq!(activity.last_changed_at, changed.last_changed_at);
}

#[test]
fn activity_prunes_to_five_hundred_records() {
    let fixture = Fixture::new();
    let mut repositories = serde_json::Map::new();
    for index in 0..501 {
        let entry_path = fixture.root.join(format!("repo-observatory-prune-{index}"));
        repositories.insert(
            entry_path.to_string_lossy().into_owned(),
            json!({
                "firstObservedAt": "2026-01-01T00:00:00.000Z",
                "lastObservedAt": format!("2026-01-01T00:00:{:02}.000Z", index % 60),
                "lastChangedAt": null,
                "fingerprint": fingerprint('a')
            }),
        );
    }
    common::write(
        &fixture.root.join("activity.json"),
        &json!({"version": 1, "repositories": repositories}).to_string(),
    );

    let store = ActivityStore::new(fixture.root.clone());
    let new_repo = fixture.root.join("repo-observatory-new");
    store
        .observe(new_repo.to_str().unwrap(), &fingerprint('b'))
        .unwrap();
    assert!(store
        .warnings()
        .iter()
        .any(|warning| warning.contains("limited to 500")));

    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(fixture.root.join("activity.json")).unwrap())
            .unwrap();
    let count = saved
        .get("repositories")
        .and_then(Value::as_object)
        .map(|map| map.len())
        .unwrap_or(0);
    assert!(count <= 500, "activity store kept {count} records");
}

#[test]
fn activity_reports_unreadable_and_oversized_files() {
    let fixture = Fixture::new();
    common::write(&fixture.root.join("activity.json"), "not json");
    let store = ActivityStore::new(fixture.root.clone());
    let corrupt_repo = fixture.root.join("repo-observatory-corrupt");
    store
        .observe(corrupt_repo.to_str().unwrap(), &fingerprint('a'))
        .unwrap();
    assert!(store
        .warnings()
        .iter()
        .any(|warning| warning.contains("unreadable")));

    common::write(&fixture.root.join("activity.json"), &" ".repeat(600_000));
    let oversized = ActivityStore::new(fixture.root.clone());
    let large_repo = fixture.root.join("repo-observatory-large");
    oversized
        .observe(large_repo.to_str().unwrap(), &fingerprint('b'))
        .unwrap();
    assert!(oversized
        .warnings()
        .iter()
        .any(|warning| warning.contains("new baseline")));
}

#[test]
fn activity_reanchors_legacy_v1_fingerprints_per_record_across_multiple_roots() {
    let fixture = Fixture::new();
    let root_a_changed = fixture.root.join("root-a").join("alpha");
    let root_a_none = fixture.root.join("root-a").join("beta");
    let root_b_later = fixture.root.join("root-b").join("gamma");
    let invalid_version = fixture.root.join("root-b").join("corrupt");

    let repo_a_changed = root_a_changed.to_str().unwrap();
    let repo_a_none = root_a_none.to_str().unwrap();
    let repo_b_later = root_b_later.to_str().unwrap();
    let repo_invalid = invalid_version.to_str().unwrap();

    // Simulate a legacy v0.9.x activity.json (no `fingerprintVersion` field) spanning two roots,
    // plus one record with a malformed `fingerprintVersion: 0` that must be dropped safely.
    common::write(
        &fixture.root.join("activity.json"),
        &json!({
            "version": 1,
            "repositories": {
                repo_a_changed: {
                    "firstObservedAt": "2026-01-01T00:00:00.000Z",
                    "lastObservedAt": "2026-01-01T12:00:00.000Z",
                    "lastChangedAt": "2026-01-01T10:00:00.000Z",
                    "fingerprint": fingerprint('1')
                },
                repo_a_none: {
                    "firstObservedAt": "2026-01-01T00:00:00.000Z",
                    "lastObservedAt": "2026-01-01T12:00:00.000Z",
                    "lastChangedAt": null,
                    "fingerprint": fingerprint('2')
                },
                repo_b_later: {
                    "firstObservedAt": "2025-12-20T00:00:00.000Z",
                    "lastObservedAt": "2025-12-28T09:00:00.000Z",
                    "lastChangedAt": "2025-12-27T08:00:00.000Z",
                    "fingerprint": fingerprint('3')
                },
                repo_invalid: {
                    "firstObservedAt": "2025-12-20T00:00:00.000Z",
                    "lastObservedAt": "2025-12-28T09:00:00.000Z",
                    "lastChangedAt": null,
                    "fingerprint": fingerprint('4'),
                    "fingerprintVersion": 0
                }
            }
        })
        .to_string(),
    );

    let (clock_value, now) = clock();
    let store = ActivityStore::with_clock(fixture.root.clone(), now);

    // Scan Root A first with brand-new v2 fingerprints: neither repo must jump to Active (`now`).
    let a1 = store.observe_deferred(repo_a_changed, &fingerprint('a')).unwrap();
    let a2 = store.observe_deferred(repo_a_none, &fingerprint('b')).unwrap();
    store.flush();
    assert!(store.warnings().is_empty());

    assert_eq!(a1.first_observed_at, "2026-01-01T00:00:00.000Z");
    assert_eq!(a1.last_changed_at.as_deref(), Some("2026-01-01T10:00:00.000Z"));
    assert_eq!(a2.first_observed_at, "2026-01-01T00:00:00.000Z");
    assert_eq!(a2.last_changed_at, None);

    // Persisted JSON must stamp Root A with FINGERPRINT_VERSION while keeping Root B at v1, and
    // must have dropped the malformed `fingerprintVersion: 0` entry.
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(fixture.root.join("activity.json")).unwrap())
            .unwrap();
    let repos = saved["repositories"].as_object().unwrap();
    assert_eq!(
        repos[repo_a_changed]["fingerprintVersion"].as_u64(),
        Some(FINGERPRINT_VERSION as u64)
    );
    assert_eq!(
        repos[repo_a_none]["fingerprintVersion"].as_u64(),
        Some(FINGERPRINT_VERSION as u64)
    );
    assert_eq!(repos[repo_b_later]["fingerprintVersion"].as_u64(), Some(1));
    assert!(!repos.contains_key(repo_invalid));

    // Read-only loader (CLI/MCP) must accept mixed v1/v2 records cleanly with zero warnings.
    let (readonly, ro_warnings) = load_readonly_records(&fixture.root);
    assert!(ro_warnings.is_empty());
    assert_eq!(readonly.len(), 3);
    assert_eq!(
        readonly[repo_b_later].last_changed_at.as_deref(),
        Some("2025-12-27T08:00:00.000Z")
    );

    // A genuine subsequent change on Root A (now at current FINGERPRINT_VERSION) updates lastChangedAt.
    {
        let mut current = clock_value.lock().unwrap();
        *current += Duration::minutes(10);
    }
    let a1_changed = store.observe(repo_a_changed, &fingerprint('c')).unwrap();
    assert_eq!(
        a1_changed.last_changed_at.as_deref(),
        Some("2026-01-02T03:14:05.000Z")
    );

    // Reload and switch to Root B later: Root B still re-anchors from v1 without false Active.
    let (_, later_now) = clock();
    let reloaded = ActivityStore::with_clock(fixture.root.clone(), later_now);
    let b1 = reloaded.observe(repo_b_later, &fingerprint('d')).unwrap();
    assert!(reloaded.warnings().is_empty());
    assert_eq!(b1.first_observed_at, "2025-12-20T00:00:00.000Z");
    assert_eq!(b1.last_changed_at.as_deref(), Some("2025-12-27T08:00:00.000Z"));

    // A real change on Root B after re-anchoring now records lastChangedAt normally.
    let b1_changed = reloaded.observe(repo_b_later, &fingerprint('e')).unwrap();
    assert_eq!(
        b1_changed.last_changed_at.as_deref(),
        Some("2026-01-02T03:04:05.000Z")
    );
}

#[test]
fn settings_round_trip_defaults_and_explicit_null_root() {
    let fixture = Fixture::new();
    let store = SettingsStore::new(fixture.root.clone());
    let (defaults, warnings) = store.load();
    assert!(warnings.is_empty());
    assert!(defaults.show_tray_icon);
    assert_eq!(defaults.activity_threshold, ActivityThreshold::OneDay);
    assert_eq!(defaults.theme, Theme::System);
    assert!(defaults.excluded_folders.is_empty());
    assert!(defaults.pinned_repos.is_empty());

    let settings = Settings {
        root: None,
        show_tray_icon: false,
        activity_threshold: ActivityThreshold::SevenDays,
        theme: Theme::Dark,
        excluded_folders: vec!["node_modules".to_string(), "vendor/cache".to_string()],
        pinned_repos: vec![pin(1)],
        ..Settings::default()
    };
    store.save(&settings).unwrap();
    let (loaded, warnings) = store.load();
    assert!(warnings.is_empty());
    assert_eq!(loaded, settings);
    assert_eq!(loaded.root, None);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(fixture.root.join("settings.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn settings_reject_invalid_content_and_relative_root() {
    let fixture = Fixture::new();
    common::write(&fixture.root.join("settings.json"), "{oops");
    let store = SettingsStore::new(fixture.root.clone());
    let (settings, warnings) = store.load();
    assert!(settings.root.is_none());
    assert!(warnings
        .iter()
        .any(|warning| warning.contains("unreadable")));

    common::write(
        &fixture.root.join("settings.json"),
        r#"{"root":"relative/path","showTrayIcon":true,"activityThreshold":"1h","theme":"dark"}"#,
    );
    let (settings, warnings) = store.load();
    assert!(settings.root.is_none());
    assert_eq!(settings.activity_threshold, ActivityThreshold::OneHour);
    assert_eq!(settings.theme, Theme::Dark);
    assert!(warnings.iter().any(|warning| warning.contains("invalid")));
}

#[test]
fn settings_patch_distinguishes_missing_and_null_root() {
    let missing: SettingsPatch = serde_json::from_str("{}").unwrap();
    assert_eq!(missing.root, None);

    let cleared: SettingsPatch = serde_json::from_str(r#"{"root":null}"#).unwrap();
    assert_eq!(cleared.root, Some(None));

    let selected: SettingsPatch =
        serde_json::from_str(r#"{"root":"/Users/example","showTrayIcon":false}"#).unwrap();
    assert_eq!(selected.root, Some(Some("/Users/example".to_string())));
    assert_eq!(selected.show_tray_icon, Some(false));
    assert!(selected.excluded_folders.is_none());
    assert!(selected.pinned_repos.is_none());

    let lists: SettingsPatch = serde_json::from_str(&format!(
        r#"{{"excludedFolders":["node_modules"],"pinnedRepos":["{}"]}}"#,
        pin(1)
    ))
    .unwrap();
    assert_eq!(
        lists.excluded_folders,
        Some(vec!["node_modules".to_string()])
    );
    assert_eq!(lists.pinned_repos, Some(vec![pin(1)]));

    assert!(serde_json::from_str::<SettingsPatch>(r#"{"unknown":true}"#).is_err());
}

#[test]
fn settings_sanitize_stored_exclusions_and_pins() {
    let fixture = Fixture::new();
    common::write(
        &fixture.root.join("settings.json"),
        &json!({
            "excludedFolders": [
                "../escape",
                "a//b",
                "/absolute",
                "node_modules",
                "vendor/cache",
                "node_modules",
                "ok/path",
                ""
            ],
            "pinnedRepos": [pin(0xabcdef).to_uppercase(), pin(2), pin(2)]
        })
        .to_string(),
    );
    let store = SettingsStore::new(fixture.root.clone());
    let (settings, warnings) = store.load();
    assert_eq!(
        settings.excluded_folders,
        vec!["node_modules", "vendor/cache", "ok/path"]
    );
    assert_eq!(settings.pinned_repos, vec![pin(2)]);
    assert!(warnings
        .iter()
        .any(|warning| warning.contains("excluded folders")));
    assert!(warnings
        .iter()
        .any(|warning| warning.contains("pinned repositories")));
}

#[test]
fn settings_validate_exclusions_and_pins() {
    let valid = vec![
        "node_modules".to_string(),
        "vendor/cache".to_string(),
        "node_modules".to_string(),
    ];
    assert_eq!(
        metadata::validate_excluded_folders(&valid).unwrap(),
        vec!["node_modules", "vendor/cache"]
    );
    for invalid in [
        "",
        " ",
        "/absolute",
        "a//b",
        "a/./b",
        "a/../b",
        "a/",
        "a\\b",
        "a\nb",
        "..",
    ] {
        assert!(
            metadata::validate_excluded_folders(&[invalid.to_string()]).is_err(),
            "exclusion {invalid:?} should be rejected"
        );
    }
    let too_many: Vec<String> = (0..51).map(|index| format!("dir-{index}")).collect();
    assert!(metadata::validate_excluded_folders(&too_many).is_err());
    let deduplicated = vec!["same".to_string(); 51];
    assert_eq!(
        metadata::validate_excluded_folders(&deduplicated).unwrap(),
        vec!["same"]
    );

    let pins = vec![pin(1), pin(1), pin(2)];
    assert_eq!(
        settings::validate_pinned_repos(&pins).unwrap(),
        vec![pin(1), pin(2)]
    );
    for invalid in [
        String::new(),
        pin(0xabcdef).to_uppercase(),
        "short".to_string(),
        "a".repeat(64),
    ] {
        assert!(
            settings::validate_pinned_repos(&[invalid.clone()]).is_err(),
            "pin {invalid:?} should be rejected"
        );
    }
    let too_many_pins: Vec<String> = (0..101).map(pin).collect();
    assert!(settings::validate_pinned_repos(&too_many_pins).is_err());
    let deduplicated_pins = vec![pin(1); 101];
    assert_eq!(
        settings::validate_pinned_repos(&deduplicated_pins).unwrap(),
        vec![pin(1)]
    );
}

#[test]
fn settings_sanitize_and_cap_recent_roots_and_parse_v02_patch_fields() {
    use repo_observatory::contracts::{EditorPreference, RadarSort};

    let fixture = Fixture::new();
    let mut dirs = Vec::new();
    for index in 0..7 {
        let dir = fixture.dir(&format!("ws-{index}"));
        dirs.push(dir.to_string_lossy().into_owned());
    }

    // Legacy settings without recentRoots silently include the active root without warning.
    common::write(
        &fixture.root.join("settings.json"),
        &json!({
            "root": dirs[0],
            "showTrayIcon": true,
            "activityThreshold": "24h",
            "theme": "system"
        })
        .to_string(),
    );
    let store = SettingsStore::new(fixture.root.clone());
    let (loaded, warnings) = store.load();
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert_eq!(loaded.recent_roots, vec![dirs[0].clone()]);
    assert_eq!(loaded.radar_sort, RadarSort::Priority);
    assert_eq!(loaded.preferred_editor, EditorPreference::Auto);

    // Invalid, duplicate, and excess recent roots are sanitized and capped at 5.
    common::write(
        &fixture.root.join("settings.json"),
        &json!({
            "root": dirs[1],
            "recentRoots": [
                "relative/path",
                dirs[2],
                dirs[2],
                "/path/that/does/not/exist/anywhere",
                dirs[3],
                dirs[4],
                dirs[5],
                dirs[6],
                dirs[0]
            ]
        })
        .to_string(),
    );
    let (loaded, warnings) = store.load();
    assert!(warnings.iter().any(|warning| warning.contains("recent workspace roots")));
    assert_eq!(loaded.recent_roots.len(), 5);
    assert_eq!(loaded.recent_roots[0], dirs[1]);
    assert_eq!(loaded.recent_roots[1], dirs[2]);

    // MRU recording promotes an existing root and keeps at most 5 entries.
    let mut mru = loaded.recent_roots.clone();
    settings::record_recent_root(&mut mru, &dirs[4]);
    assert_eq!(mru[0], dirs[4]);
    assert_eq!(mru.len(), 5);

    // SettingsPatch parses radarSort, preferredEditor, and playbookTarget and rejects invalid enums.
    use repo_observatory::contracts::PlaybookTarget;
    #[cfg(target_os = "macos")]
    assert_eq!(loaded.playbook_target, PlaybookTarget::Tern);
    #[cfg(not(target_os = "macos"))]
    assert_eq!(loaded.playbook_target, PlaybookTarget::Clipboard);
    assert_eq!(loaded.playbook_target, PlaybookTarget::default());
    let patch: SettingsPatch = serde_json::from_str(
        r#"{"radarSort":"recent","preferredEditor":"zed","playbookTarget":"clipboard"}"#,
    )
    .unwrap();
    assert_eq!(patch.radar_sort, Some(RadarSort::Recent));
    assert_eq!(patch.preferred_editor, Some(EditorPreference::Zed));
    assert_eq!(patch.playbook_target, Some(PlaybookTarget::Clipboard));
    let terminal_patch: SettingsPatch =
        serde_json::from_str(r#"{"playbookTarget":"terminal"}"#).unwrap();
    assert_eq!(terminal_patch.playbook_target, Some(PlaybookTarget::Terminal));
    assert!(serde_json::from_str::<SettingsPatch>(r#"{"radarSort":"invalid"}"#).is_err());
    assert!(serde_json::from_str::<SettingsPatch>(r#"{"preferredEditor":"vim"}"#).is_err());
    assert!(serde_json::from_str::<SettingsPatch>(r#"{"playbookTarget":"ssh"}"#).is_err());
}

#[test]
fn settings_load_keeps_unavailable_group_roots_and_repairs_malformed_entries() {
    let fixture = Fixture::new();
    let unavailable = fixture.root.join("unavailable-group");
    let unavailable =
        repo_observatory::groups::normalize_group_root(&unavailable.to_string_lossy());
    common::write(
        &fixture.root.join("settings.json"),
        &json!({
            "theme": "dark",
            "excludedFolders": ["node_modules"],
            "repoGroups": [
                {
                    "id": "core",
                    "name": "  Core  ",
                    "root": unavailable.clone(),
                    "repos": ["repo\\one"],
                    "note": "  release\n train  "
                },
                {"id": "relative", "name": "Relative", "root": "relative/path", "repos": []},
                {"id": "broken", "name": "Broken"},
                "not-an-object"
            ]
        })
        .to_string(),
    );
    let store = SettingsStore::new(fixture.root.clone());
    let (settings, warnings) = store.load();

    assert_eq!(settings.theme, Theme::Dark);
    assert_eq!(settings.excluded_folders, vec!["node_modules"]);
    assert_eq!(settings.repo_groups.len(), 1);
    assert_eq!(settings.repo_groups[0].name, "Core");
    assert_eq!(settings.repo_groups[0].root, unavailable);
    assert_eq!(settings.repo_groups[0].repos, vec!["repo/one"]);
    assert_eq!(
        settings.repo_groups[0].note.as_deref(),
        Some("release train")
    );
    assert_eq!(
        warnings
            .iter()
            .filter(|warning| warning.contains("repository groups"))
            .count(),
        1,
        "unexpected warnings: {warnings:?}"
    );
}

#[cfg(unix)]
#[test]
fn settings_load_canonicalizes_symlink_group_roots_and_drops_file_roots() {
    let fixture = Fixture::new();
    let real = fixture.root.join("real-group");
    std::fs::create_dir_all(&real).unwrap();
    let alias = fixture.root.join("alias-group");
    std::os::unix::fs::symlink(&real, &alias).unwrap();
    let file = fixture.root.join("group-file");
    common::write(&file, "not a directory\n");
    let unavailable = fixture
        .root
        .join("unavailable-group")
        .to_string_lossy()
        .into_owned();
    let canonical = repo_observatory::platform::canonicalize_path(&real).unwrap();
    let canonical = canonical.to_string_lossy().into_owned();
    common::write(
        &fixture.root.join("settings.json"),
        &json!({
            "repoGroups": [
                {"id": "alias", "name": "Alias", "root": alias.to_string_lossy(), "repos": []},
                {"id": "file", "name": "File", "root": file.to_string_lossy(), "repos": []},
                {"id": "missing", "name": "Missing", "root": unavailable, "repos": []}
            ]
        })
        .to_string(),
    );
    let store = SettingsStore::new(fixture.root.clone());
    let (settings, warnings) = store.load();

    assert_eq!(settings.repo_groups.len(), 2);
    assert_eq!(settings.repo_groups[0].id, "alias");
    assert_eq!(settings.repo_groups[0].root, canonical);
    assert_eq!(settings.repo_groups[1].id, "missing");
    assert_eq!(settings.repo_groups[1].root, unavailable);
    assert_eq!(
        warnings
            .iter()
            .filter(|warning| warning.contains("repository groups"))
            .count(),
        1,
        "unexpected warnings: {warnings:?}"
    );
}

#[test]
fn settings_save_rejects_payloads_above_the_stored_ceiling_without_writing() {
    let fixture = Fixture::new();
    let store = SettingsStore::new(fixture.root.clone());
    let settings = Settings {
        repo_groups: vec![RepoGroup {
            id: "core".to_string(),
            name: "Core".to_string(),
            root: "/definitely/missing/repo-observatory".to_string(),
            repos: vec!["x".repeat(4_096); 100],
            note: None,
        }],
        ..Settings::default()
    };
    assert!(store.save(&settings).is_err());
    assert!(!fixture.root.join("settings.json").exists());
}

#[test]
fn settings_patch_parses_groups_and_still_rejects_unknown_fields() {
    let patch: SettingsPatch = serde_json::from_str(
        r#"{"repoGroups":[{"id":"core","name":"Core","root":"/tmp/core","repos":["repo\\one"],"note":" hi "}]}"#,
    )
    .unwrap();
    let groups = patch.repo_groups.unwrap();
    assert_eq!(groups[0].id, "core");
    assert_eq!(groups[0].repos, vec!["repo\\one"]);
    assert_eq!(groups[0].note.as_deref(), Some(" hi "));
    assert!(serde_json::from_str::<SettingsPatch>(r#"{"repoGroups":[],"unknown":true}"#).is_err());
}

#[test]
fn activity_deferred_observations_batch_into_a_single_flush() {
    let fixture = Fixture::new();
    let (_clock_value, now) = clock();
    let store = ActivityStore::with_clock(fixture.root.clone(), now);
    let alpha = fixture.root.join("alpha");
    let beta = fixture.root.join("beta");

    let first = store
        .observe_deferred(alpha.to_str().unwrap(), &fingerprint('a'))
        .unwrap();
    let second = store
        .observe_deferred(beta.to_str().unwrap(), &fingerprint('b'))
        .unwrap();
    assert_eq!(first.last_changed_at, None);
    assert_eq!(second.last_changed_at, None);
    // Nothing written to disk until the batch flushes once.
    assert!(!fixture.root.join("activity.json").exists());

    store.flush();
    assert!(fixture.root.join("activity.json").exists());

    let (records, warnings) = repo_observatory::activity::load_readonly_records(&fixture.root);
    assert!(warnings.is_empty());
    assert_eq!(records.len(), 2);
    assert!(records.contains_key(alpha.to_str().unwrap()));
    assert!(records.contains_key(beta.to_str().unwrap()));
}

#[test]
fn settings_defaults_monitoring_flags_when_absent_from_legacy_file() {
    let fixture = Fixture::new();
    let workspace = fixture.root.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let canonical = repo_observatory::platform::canonicalize_path(&workspace)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    common::write(
        &fixture.root.join("settings.json"),
        &json!({
            "root": canonical,
            "showTrayIcon": true,
            "activityThreshold": "24h",
            "theme": "dark",
            "repoGroups": [
                {"id": "core", "name": "Core", "root": canonical, "repos": ["alpha"]}
            ]
        })
        .to_string(),
    );

    let store = SettingsStore::new(fixture.root.clone());
    let (loaded, warnings) = store.load();
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert!(loaded.watch_workspace);
    assert!(loaded.detect_local_agents);
    assert_eq!(loaded.repo_groups.len(), 1);
    assert_eq!(loaded.repo_groups[0].id, "core");
}
