use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::contracts::{ActivityThreshold, RadarSort, RepoGroup, Settings, Theme};

const MIN_WIDTH: u32 = 680;
const MAX_WIDTH: u32 = 2560;
const MIN_HEIGHT: u32 = 460;
const MAX_HEIGHT: u32 = 1600;
const DEFAULT_WIDTH: u32 = 980;
const DEFAULT_HEIGHT: u32 = 680;

const DEMO_ENV_KEYS: &[&str] = &[
    "REPO_OBSERVATORY_DEMO_PRESET",
    "REPO_OBSERVATORY_DEMO_DATA_DIR",
    "REPO_OBSERVATORY_DEMO_ROOT",
    "REPO_OBSERVATORY_DEMO_TITLE",
    "REPO_OBSERVATORY_DEMO_WIDTH",
    "REPO_OBSERVATORY_DEMO_HEIGHT",
    "REPO_OBSERVATORY_DEMO_THEME",
    "REPO_OBSERVATORY_DEMO_SORT",
    "REPO_OBSERVATORY_DEMO_THRESHOLD",
    "REPO_OBSERVATORY_DEMO_FILTER",
    "REPO_OBSERVATORY_DEMO_GROUP",
    "REPO_OBSERVATORY_DEMO_PIN",
    "REPO_OBSERVATORY_DEMO_REPO",
    "REPO_OBSERVATORY_DEMO_TAB",
    "REPO_OBSERVATORY_DEMO_DIFF_MODE",
    "REPO_OBSERVATORY_DEMO_FILE",
    "REPO_OBSERVATORY_DEMO_PALETTE",
    "REPO_OBSERVATORY_DEMO_SETTINGS",
    "REPO_OBSERVATORY_DEMO_REMOTE_CHANGES",
    "REPO_OBSERVATORY_DEMO_READY_FILE",
];

/// Opt-in isolated launch configuration for local demos and UI previews.
///
/// Inactive during normal launches (`from_env()` returns `Ok(None)` when no
/// `REPO_OBSERVATORY_DEMO_*` environment variable is set). When active, the
/// application uses an isolated temporary data directory and disables tray,
/// watcher, and live host agent polling so the user's real profile is never
/// touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoLaunchConfig {
    pub preset: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub root: Option<PathBuf>,
    pub window_title: Option<String>,
    pub width: u32,
    pub height: u32,
    pub theme: Option<Theme>,
    pub radar_sort: Option<RadarSort>,
    pub activity_threshold: Option<ActivityThreshold>,
    pub radar_filter: Option<String>,
    pub group: Option<String>,
    pub pin_repos: Vec<String>,
    pub repo: Option<String>,
    pub tab: Option<String>,
    pub diff_mode: Option<String>,
    pub file_path: Option<String>,
    pub open_palette: bool,
    pub open_settings: bool,
    pub open_remote_changes: bool,
    pub ready_file: Option<PathBuf>,
}

/// Sanitized demo launch DTO exposed to the frontend over IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoLaunchView {
    pub preset: Option<String>,
    pub window_title: Option<String>,
    pub radar_filter: Option<String>,
    pub group: Option<String>,
    pub pin_repos: Vec<String>,
    pub repo: Option<String>,
    pub tab: Option<String>,
    pub diff_mode: Option<String>,
    pub file_path: Option<String>,
    pub open_palette: bool,
    pub open_settings: bool,
    pub open_remote_changes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoReadyPayload {
    pub ready: bool,
    pub preset: Option<String>,
    pub window_title: Option<String>,
    pub repo_count: usize,
    pub selected_repo: Option<String>,
    pub active_tab: Option<String>,
    pub palette_open: bool,
    pub settings_open: bool,
    #[serde(default)]
    pub remote_changes_open: bool,
}

impl Default for DemoLaunchConfig {
    fn default() -> Self {
        Self {
            preset: None,
            data_dir: None,
            root: None,
            window_title: None,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            theme: None,
            radar_sort: None,
            activity_threshold: None,
            radar_filter: None,
            group: None,
            pin_repos: Vec::new(),
            repo: None,
            tab: None,
            diff_mode: None,
            file_path: None,
            open_palette: false,
            open_settings: false,
            open_remote_changes: false,
            ready_file: None,
        }
    }
}

impl DemoLaunchConfig {
    pub fn from_env() -> Result<Option<Self>, String> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub(crate) fn from_lookup<F>(lookup: F) -> Result<Option<Self>, String>
    where
        F: Fn(&str) -> Option<String>,
    {
        let get = |key: &str| -> Option<String> {
            lookup(key)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };

        let any_present = DEMO_ENV_KEYS.iter().any(|key| get(key).is_some());
        if !any_present {
            return Ok(None);
        }

        let mut config = Self::default();

        if let Some(preset) = get("REPO_OBSERVATORY_DEMO_PRESET") {
            let normalized = preset.to_ascii_lowercase();
            config.apply_preset(&normalized)?;
            config.preset = Some(normalized);
        }

        if let Some(raw_data_dir) = get("REPO_OBSERVATORY_DEMO_DATA_DIR") {
            config.data_dir = Some(validate_absolute_path(
                &raw_data_dir,
                "REPO_OBSERVATORY_DEMO_DATA_DIR",
            )?);
        }

        if let Some(raw_root) = get("REPO_OBSERVATORY_DEMO_ROOT") {
            let path = validate_absolute_path(&raw_root, "REPO_OBSERVATORY_DEMO_ROOT")?;
            if !path.is_dir() {
                return Err("Demo workspace root does not exist or is not a directory".into());
            }
            let canonical = fs::canonicalize(&path)
                .map_err(|_| "Could not resolve demo workspace root".to_string())?;
            config.root = Some(canonical);
        }

        if let Some(title) = get("REPO_OBSERVATORY_DEMO_TITLE") {
            if title.chars().any(|ch| ch.is_control()) {
                return Err("Demo window title must not contain control characters".into());
            }
            config.window_title = Some(title);
        }

        if let Some(raw_width) = get("REPO_OBSERVATORY_DEMO_WIDTH") {
            let parsed: u32 = raw_width
                .parse()
                .map_err(|_| "REPO_OBSERVATORY_DEMO_WIDTH must be an integer".to_string())?;
            config.width = parsed.clamp(MIN_WIDTH, MAX_WIDTH);
        }

        if let Some(raw_height) = get("REPO_OBSERVATORY_DEMO_HEIGHT") {
            let parsed: u32 = raw_height
                .parse()
                .map_err(|_| "REPO_OBSERVATORY_DEMO_HEIGHT must be an integer".to_string())?;
            config.height = parsed.clamp(MIN_HEIGHT, MAX_HEIGHT);
        }

        if let Some(raw_theme) = get("REPO_OBSERVATORY_DEMO_THEME") {
            config.theme = Some(parse_theme(&raw_theme)?);
        }

        if let Some(raw_sort) = get("REPO_OBSERVATORY_DEMO_SORT") {
            config.radar_sort = Some(parse_sort(&raw_sort)?);
        }

        if let Some(raw_threshold) = get("REPO_OBSERVATORY_DEMO_THRESHOLD") {
            config.activity_threshold = Some(parse_threshold(&raw_threshold)?);
        }

        if let Some(raw_filter) = get("REPO_OBSERVATORY_DEMO_FILTER") {
            config.radar_filter = Some(parse_filter(&raw_filter)?);
        }

        if let Some(group) = get("REPO_OBSERVATORY_DEMO_GROUP") {
            config.group = Some(group.to_ascii_lowercase());
        }

        if let Some(raw_pin) = get("REPO_OBSERVATORY_DEMO_PIN") {
            config.pin_repos = raw_pin
                .split(',')
                .map(|part| part.trim().to_string())
                .filter(|part| !part.is_empty())
                .collect();
        }

        if let Some(repo) = get("REPO_OBSERVATORY_DEMO_REPO") {
            config.repo = Some(repo);
        }

        if let Some(raw_tab) = get("REPO_OBSERVATORY_DEMO_TAB") {
            config.tab = Some(parse_tab(&raw_tab)?);
        }

        if let Some(raw_diff_mode) = get("REPO_OBSERVATORY_DEMO_DIFF_MODE") {
            config.diff_mode = Some(parse_diff_mode(&raw_diff_mode)?);
        }

        if let Some(file_path) = get("REPO_OBSERVATORY_DEMO_FILE") {
            config.file_path = Some(file_path);
        }

        if let Some(raw_palette) = get("REPO_OBSERVATORY_DEMO_PALETTE") {
            config.open_palette = parse_bool(&raw_palette, "REPO_OBSERVATORY_DEMO_PALETTE")?;
        }

        if let Some(raw_settings) = get("REPO_OBSERVATORY_DEMO_SETTINGS") {
            config.open_settings = parse_bool(&raw_settings, "REPO_OBSERVATORY_DEMO_SETTINGS")?;
        }

        if let Some(raw_remote_changes) = get("REPO_OBSERVATORY_DEMO_REMOTE_CHANGES") {
            config.open_remote_changes =
                parse_bool(&raw_remote_changes, "REPO_OBSERVATORY_DEMO_REMOTE_CHANGES")?;
        }

        if let Some(raw_ready) = get("REPO_OBSERVATORY_DEMO_READY_FILE") {
            config.ready_file = Some(validate_ready_file_path(&raw_ready)?);
        }

        Ok(Some(config))
    }

    fn apply_preset(&mut self, preset: &str) -> Result<(), String> {
        match preset {
            "hero-radar-dark" => {
                self.theme = Some(Theme::Dark);
                self.radar_sort = Some(RadarSort::Recent);
                self.activity_threshold = Some(ActivityThreshold::OneHour);
                self.radar_filter = Some("all".into());
                self.pin_repos = vec!["aurora-api".into()];
            }
            "radar-group-dark" => {
                self.theme = Some(Theme::Dark);
                self.radar_sort = Some(RadarSort::Recent);
                self.activity_threshold = Some(ActivityThreshold::OneHour);
                self.radar_filter = Some("all".into());
                self.group = Some("core".into());
                self.pin_repos = vec!["aurora-api".into()];
            }
            "command-palette-dark" => {
                self.theme = Some(Theme::Dark);
                self.radar_sort = Some(RadarSort::Recent);
                self.activity_threshold = Some(ActivityThreshold::OneHour);
                self.pin_repos = vec!["aurora-api".into()];
                self.repo = Some("aurora-api".into());
                self.tab = Some("commits".into());
                self.open_palette = true;
            }
            "inspector-diff-light" => {
                self.theme = Some(Theme::Light);
                self.repo = Some("conflict-sandbox".into());
                self.tab = Some("files".into());
                self.diff_mode = Some("unstaged".into());
                self.file_path = Some("src/config.ts".into());
            }
            "inspector-submodules-branches-light" => {
                self.theme = Some(Theme::Light);
                self.pin_repos = vec!["aurora-api".into()];
                self.repo = Some("aurora-api".into());
                self.tab = Some("branches".into());
            }
            "inspector-tree-dark" => {
                self.theme = Some(Theme::Dark);
                self.pin_repos = vec!["aurora-api".into()];
                self.repo = Some("aurora-api".into());
                self.tab = Some("tree".into());
                self.file_path = Some("health.ts".into());
            }
            "inspector-commits-dark" => {
                self.theme = Some(Theme::Dark);
                self.pin_repos = vec!["aurora-api".into()];
                self.repo = Some("aurora-api".into());
                self.tab = Some("commits".into());
            }
            "inspector-remote-dark" => {
                self.theme = Some(Theme::Dark);
                self.pin_repos = vec!["aurora-api".into()];
                self.repo = Some("aurora-api".into());
                self.tab = Some("remote".into());
            }
            "remote-changes-dark" => {
                self.theme = Some(Theme::Dark);
                self.radar_sort = Some(RadarSort::Recent);
                self.activity_threshold = Some(ActivityThreshold::OneDay);
                self.pin_repos = vec!["aurora-api".into()];
                self.open_remote_changes = true;
            }
            _ => {
                return Err(format!(
                    "Unknown demo preset '{preset}'. Expected one of: hero-radar-dark, radar-group-dark, command-palette-dark, inspector-diff-light, inspector-submodules-branches-light, inspector-tree-dark, inspector-commits-dark, inspector-remote-dark, remote-changes-dark"
                ));
            }
        }
        Ok(())
    }

    /// Applies isolated demo defaults onto an ephemeral `Settings` value.
    pub fn apply_to_settings(&self, settings: &mut Settings) {
        let root_str = self
            .root
            .as_ref()
            .and_then(|path| path.to_str().map(str::to_string));
        let repo_groups = match (&root_str, &self.group) {
            (Some(root), Some(_)) => vec![
                RepoGroup {
                    id: "core".into(),
                    name: "Core Platform".into(),
                    root: root.clone(),
                    repos: vec![
                        "shared-core".into(),
                        "aurora-api".into(),
                        "ledger-core".into(),
                        "atlas-cli".into(),
                    ],
                    note: Some(
                        "Release order: shared-core -> aurora-api -> ledger-core -> atlas-cli"
                            .into(),
                    ),
                },
                RepoGroup {
                    id: "web".into(),
                    name: "Web & Docs".into(),
                    root: root.clone(),
                    repos: vec!["prism-design".into(), "pulse-web".into(), "forge-docs".into()],
                    note: Some("Frontend design system and product web apps".into()),
                },
            ],
            _ => Vec::new(),
        };

        *settings = Settings {
            root: root_str,
            show_tray_icon: false,
            activity_threshold: self.activity_threshold.unwrap_or(ActivityThreshold::OneDay),
            theme: self.theme.unwrap_or(Theme::Dark),
            radar_sort: self.radar_sort.unwrap_or(RadarSort::Priority),
            repo_groups,
            watch_workspace: false,
            detect_local_agents: false,
            ..Settings::default()
        };
    }

    pub fn to_view(&self) -> DemoLaunchView {
        DemoLaunchView {
            preset: self.preset.clone(),
            window_title: self.window_title.clone(),
            radar_filter: self.radar_filter.clone(),
            group: self.group.clone(),
            pin_repos: self.pin_repos.clone(),
            repo: self.repo.clone(),
            tab: self.tab.clone(),
            diff_mode: self.diff_mode.clone(),
            file_path: self.file_path.clone(),
            open_palette: self.open_palette,
            open_settings: self.open_settings,
            open_remote_changes: self.open_remote_changes,
        }
    }

    /// Atomically writes the readiness JSON signal to the startup-validated temp file.
    pub fn write_ready_signal(&self, payload: &DemoReadyPayload) -> Result<(), String> {
        let Some(target) = &self.ready_file else {
            return Ok(());
        };
        let parent = target
            .parent()
            .ok_or_else(|| "Demo ready file has no parent directory".to_string())?;
        let file_name = target
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "Demo ready file name is invalid".to_string())?;
        let encoded = serde_json::to_vec(payload)
            .map_err(|_| "Could not encode demo ready payload".to_string())?;

        let temp_name = format!(".{file_name}.{}.tmp", std::process::id());
        let temp_path = parent.join(temp_name);

        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        let mut file = options
            .open(&temp_path)
            .map_err(|_| "Could not create demo ready file".to_string())?;
        if file.write_all(&encoded).is_err() || file.write_all(b"\n").is_err() {
            let _ = fs::remove_file(&temp_path);
            return Err("Could not write demo ready file".into());
        }
        drop(file);

        if let Ok(meta) = fs::symlink_metadata(target) {
            if meta.file_type().is_symlink() {
                let _ = fs::remove_file(&temp_path);
                return Err("Refusing to write demo ready signal through a symlink".into());
            }
        }

        fs::rename(&temp_path, target).map_err(|_| {
            let _ = fs::remove_file(&temp_path);
            "Could not finalize demo ready file".to_string()
        })
    }
}

fn validate_absolute_path(raw: &str, label: &str) -> Result<PathBuf, String> {
    if raw.contains('\0') {
        return Err(format!("{label} must not contain NUL bytes"));
    }
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(format!("{label} must be an absolute path"));
    }
    for component in path.components() {
        if matches!(component, Component::ParentDir) {
            return Err(format!("{label} must not contain '..' components"));
        }
    }
    Ok(path)
}

fn validate_ready_file_path(raw: &str) -> Result<PathBuf, String> {
    let path = validate_absolute_path(raw, "REPO_OBSERVATORY_DEMO_READY_FILE")?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "REPO_OBSERVATORY_DEMO_READY_FILE must name a file".to_string())?;
    if !file_name.to_ascii_lowercase().ends_with(".json") {
        return Err("REPO_OBSERVATORY_DEMO_READY_FILE must end with .json".into());
    }
    let parent = path
        .parent()
        .ok_or_else(|| "REPO_OBSERVATORY_DEMO_READY_FILE must have a parent directory".to_string())?;
    let canonical_parent = fs::canonicalize(parent)
        .map_err(|_| "Demo ready file parent directory does not exist".to_string())?;

    let mut allowed_roots = Vec::new();
    if let Ok(temp_root) = fs::canonicalize(std::env::temp_dir()) {
        allowed_roots.push(temp_root);
    }
    if let Ok(tmp_root) = fs::canonicalize(Path::new("/tmp")) {
        if !allowed_roots.contains(&tmp_root) {
            allowed_roots.push(tmp_root);
        }
    }
    if !allowed_roots
        .iter()
        .any(|root| crate::platform::path_is_within(root, &canonical_parent))
    {
        return Err("REPO_OBSERVATORY_DEMO_READY_FILE must live under a temporary directory".into());
    }
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if meta.file_type().is_symlink() {
            return Err("REPO_OBSERVATORY_DEMO_READY_FILE must not be a symlink".into());
        }
    }
    Ok(canonical_parent.join(file_name))
}

fn parse_theme(raw: &str) -> Result<Theme, String> {
    match raw.to_ascii_lowercase().as_str() {
        "dark" => Ok(Theme::Dark),
        "light" => Ok(Theme::Light),
        "system" => Ok(Theme::System),
        _ => Err("REPO_OBSERVATORY_DEMO_THEME must be 'dark', 'light', or 'system'".into()),
    }
}

fn parse_sort(raw: &str) -> Result<RadarSort, String> {
    match raw.to_ascii_lowercase().as_str() {
        "priority" => Ok(RadarSort::Priority),
        "recent" => Ok(RadarSort::Recent),
        "name" => Ok(RadarSort::Name),
        _ => Err("REPO_OBSERVATORY_DEMO_SORT must be 'priority', 'recent', or 'name'".into()),
    }
}

fn parse_threshold(raw: &str) -> Result<ActivityThreshold, String> {
    match raw.to_ascii_lowercase().as_str() {
        "1h" => Ok(ActivityThreshold::OneHour),
        "24h" => Ok(ActivityThreshold::OneDay),
        "7d" => Ok(ActivityThreshold::SevenDays),
        _ => Err("REPO_OBSERVATORY_DEMO_THRESHOLD must be '1h', '24h', or '7d'".into()),
    }
}

fn parse_filter(raw: &str) -> Result<String, String> {
    let value = raw.to_ascii_lowercase();
    match value.as_str() {
        "all" | "active" | "modified" | "agents" | "conflicts" => Ok(value),
        "align" | "needsalignment" | "needs-alignment" => Ok("needsAlignment".into()),
        _ => Err(
            "REPO_OBSERVATORY_DEMO_FILTER must be one of: all, active, modified, agents, align, needsAlignment, conflicts"
                .into(),
        ),
    }
}

fn parse_tab(raw: &str) -> Result<String, String> {
    let value = raw.to_ascii_lowercase();
    match value.as_str() {
        "files" | "tree" | "commits" | "branches" | "remote" => Ok(value),
        _ => Err(
            "REPO_OBSERVATORY_DEMO_TAB must be one of: files, tree, commits, branches, remote"
                .into(),
        ),
    }
}

fn parse_diff_mode(raw: &str) -> Result<String, String> {
    let value = raw.to_ascii_lowercase();
    match value.as_str() {
        "unstaged" | "staged" | "untracked" | "compare" => Ok(value),
        _ => Err(
            "REPO_OBSERVATORY_DEMO_DIFF_MODE must be one of: unstaged, staged, untracked, compare"
                .into(),
        ),
    }
}

fn parse_bool(raw: &str, label: &str) -> Result<bool, String> {
    match raw.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" => Ok(true),
        "0" | "false" | "no" => Ok(false),
        _ => Err(format!("{label} must be true/false or 1/0")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tempfile::TempDir;

    fn lookup_from(entries: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = entries
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn returns_none_when_no_demo_env_is_set() {
        let config = DemoLaunchConfig::from_lookup(lookup_from(&[])).expect("parse empty");
        assert!(config.is_none());
    }

    #[test]
    fn loads_named_preset_and_allows_explicit_overrides() {
        let config = DemoLaunchConfig::from_lookup(lookup_from(&[
            ("REPO_OBSERVATORY_DEMO_PRESET", "command-palette-dark"),
            ("REPO_OBSERVATORY_DEMO_THEME", "light"),
            ("REPO_OBSERVATORY_DEMO_WIDTH", "1240"),
            ("REPO_OBSERVATORY_DEMO_HEIGHT", "820"),
            ("REPO_OBSERVATORY_DEMO_PALETTE", "false"),
            ("REPO_OBSERVATORY_DEMO_FILTER", "align"),
        ]))
        .expect("parse preset")
        .expect("demo config present");

        assert_eq!(config.preset.as_deref(), Some("command-palette-dark"));
        assert_eq!(config.theme, Some(Theme::Light));
        assert_eq!(config.width, 1240);
        assert_eq!(config.height, 820);
        assert_eq!(config.repo.as_deref(), Some("aurora-api"));
        assert_eq!(config.tab.as_deref(), Some("commits"));
        assert_eq!(config.radar_filter.as_deref(), Some("needsAlignment"));
        assert!(!config.open_palette);
    }

    #[test]
    fn clamps_dimensions_and_rejects_unknown_preset() {
        let clamped = DemoLaunchConfig::from_lookup(lookup_from(&[
            ("REPO_OBSERVATORY_DEMO_WIDTH", "100"),
            ("REPO_OBSERVATORY_DEMO_HEIGHT", "9999"),
        ]))
        .expect("parse bounds")
        .expect("demo config present");
        assert_eq!(clamped.width, MIN_WIDTH);
        assert_eq!(clamped.height, MAX_HEIGHT);

        let err = DemoLaunchConfig::from_lookup(lookup_from(&[(
            "REPO_OBSERVATORY_DEMO_PRESET",
            "does-not-exist",
        )]))
        .expect_err("unknown preset must fail");
        assert!(err.contains("Unknown demo preset"));
    }

    #[test]
    fn apply_to_settings_enforces_ephemeral_isolation() {
        let dir = TempDir::new().expect("temp workspace");
        let root_str = dir.path().to_str().expect("utf8 path");
        let config = DemoLaunchConfig::from_lookup(lookup_from(&[
            ("REPO_OBSERVATORY_DEMO_PRESET", "hero-radar-dark"),
            ("REPO_OBSERVATORY_DEMO_ROOT", root_str),
        ]))
        .expect("parse demo config")
        .expect("demo config present");

        let mut settings = Settings {
            show_tray_icon: true,
            watch_workspace: true,
            detect_local_agents: true,
            recent_roots: vec!["/private/personal".into()],
            pinned_repos: vec!["personal-id".into()],
            ..Settings::default()
        };
        config.apply_to_settings(&mut settings);

        assert!(!settings.show_tray_icon);
        assert!(!settings.watch_workspace);
        assert!(!settings.detect_local_agents);
        assert_eq!(settings.theme, Theme::Dark);
        assert_eq!(settings.radar_sort, RadarSort::Recent);
        assert_eq!(settings.activity_threshold, ActivityThreshold::OneHour);
        assert!(settings.recent_roots.is_empty());
        assert!(settings.pinned_repos.is_empty());
        assert_eq!(
            settings.root.as_deref(),
            fs::canonicalize(dir.path()).unwrap().to_str()
        );
    }

    #[test]
    fn ready_file_is_confined_to_temp_and_writes_json_atomically() {
        let non_temp = std::env::current_dir()
            .expect("current dir")
            .join("ready.json");
        let err = DemoLaunchConfig::from_lookup(lookup_from(&[(
            "REPO_OBSERVATORY_DEMO_READY_FILE",
            non_temp.to_str().expect("utf8"),
        )]))
        .expect_err("non-temp ready file must be refused");
        assert!(err.contains("temporary directory"), "unexpected error: {err}");

        let dir = TempDir::new().expect("temp dir");
        let target = dir.path().join("ready.json");
        let config = DemoLaunchConfig::from_lookup(lookup_from(&[(
            "REPO_OBSERVATORY_DEMO_READY_FILE",
            target.to_str().expect("utf8"),
        )]))
        .expect("parse valid ready file")
        .expect("demo config present");

        let payload = DemoReadyPayload {
            ready: true,
            preset: Some("hero-radar-dark".into()),
            window_title: Some("Repo Observatory [demo]".into()),
            repo_count: 11,
            selected_repo: None,
            active_tab: None,
            palette_open: false,
            settings_open: false,
            remote_changes_open: false,
        };
        config
            .write_ready_signal(&payload)
            .expect("write ready signal");

        let raw = fs::read_to_string(&target).expect("read ready signal");
        let decoded: DemoReadyPayload = serde_json::from_str(&raw).expect("decode json");
        assert_eq!(decoded, payload);
    }

    #[test]
    fn loads_remote_demo_presets() {
        let inspector = DemoLaunchConfig::from_lookup(lookup_from(&[(
            "REPO_OBSERVATORY_DEMO_PRESET",
            "inspector-remote-dark",
        )]))
        .expect("parse inspector-remote-dark")
        .expect("demo config present");
        assert_eq!(inspector.repo.as_deref(), Some("aurora-api"));
        assert_eq!(inspector.tab.as_deref(), Some("remote"));
        assert!(!inspector.open_remote_changes);

        let changes = DemoLaunchConfig::from_lookup(lookup_from(&[(
            "REPO_OBSERVATORY_DEMO_PRESET",
            "remote-changes-dark",
        )]))
        .expect("parse remote-changes-dark")
        .expect("demo config present");
        assert!(changes.open_remote_changes);
        assert_eq!(changes.repo, None);

        let commits = DemoLaunchConfig::from_lookup(lookup_from(&[(
            "REPO_OBSERVATORY_DEMO_PRESET",
            "inspector-commits-dark",
        )]))
        .expect("parse inspector-commits-dark")
        .expect("demo config present");
        assert_eq!(commits.repo.as_deref(), Some("aurora-api"));
        assert_eq!(commits.tab.as_deref(), Some("commits"));
    }
}
