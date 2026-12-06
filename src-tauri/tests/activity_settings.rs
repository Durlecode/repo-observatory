mod common;

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use repo_observatory::activity::ActivityStore;
use repo_observatory::contracts::{ActivityThreshold, Settings, SettingsPatch, Theme};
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
    let repo = "/tmp/repo-observatory-activity";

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
        repositories.insert(
            format!("/tmp/repo-observatory-prune-{index}"),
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
    store
        .observe("/tmp/repo-observatory-new", &fingerprint('b'))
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
    store
        .observe("/tmp/repo-observatory-corrupt", &fingerprint('a'))
        .unwrap();
    assert!(store
        .warnings()
        .iter()
        .any(|warning| warning.contains("unreadable")));

    common::write(&fixture.root.join("activity.json"), &" ".repeat(600_000));
    let oversized = ActivityStore::new(fixture.root.clone());
    oversized
        .observe("/tmp/repo-observatory-large", &fingerprint('b'))
        .unwrap();
    assert!(oversized
        .warnings()
        .iter()
        .any(|warning| warning.contains("new baseline")));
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
