use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::OnceCell;

use crate::branches::{self, BranchInspection};
use crate::contracts::{
    BranchHygieneSummary, CommitInfo, DiffMode, DiffResult, FileChange, RepositoryCommits,
    RepositoryDetail, RepositoryHygiene, RepositorySummary, WorktreeInfo,
};
use crate::error::AppError;
use crate::local_modification::{estimate_local_modification, is_safe_relative_path};
use crate::metadata::{self, GitMetadata};
use crate::process::{run_command, CommandOutput, CommandSpec};
use crate::time_util::{iso_from_system_time, system_time_millis};

#[cfg(windows)]
pub(crate) const GIT_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(not(windows))]
pub(crate) const GIT_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const DIFF_TIMEOUT: Duration = Duration::from_secs(8);
const STATUS_MAX_BYTES: usize = 2 * 1024 * 1024;
const NUMSTAT_MAX_BYTES: usize = 1024 * 1024;
pub(crate) const DIFF_MAX_BYTES: usize = 512 * 1024;
const CONFIG_MAX_BYTES: usize = 256 * 1024;
const MAX_CONFIG_FILE_BYTES: u64 = 256 * 1024;
const STDERR_MAX_BYTES: usize = 32 * 1024;
const UNTRACKED_READ_BYTES: usize = 256 * 1024;
const MAX_UNTRACKED_READS: usize = 200;
const MAX_UNTRACKED_BYTES: u64 = 8 * 1024 * 1024;
const MAX_REFS: usize = 200;
const COMMIT_LOG_MAX_BYTES: usize = 128 * 1024;
const MAX_PREVIEW_COMMITS: usize = 15;
const MAX_COMMIT_SUBJECT_CHARS: usize = 240;
const MAX_COMMIT_AUTHOR_CHARS: usize = 120;

#[cfg(windows)]
const DISABLED_COMMAND: &str = "false";
#[cfg(not(windows))]
const DISABLED_COMMAND: &str = "/usr/bin/false";

/// Fixed defensive configuration. Local repository configuration must never be able to spawn an
/// implicit subprocess (hook, fsmonitor, external diff, textconv, shell filter) or reach a network
/// transport. Every diff invocation additionally passes `--no-ext-diff --no-textconv`, and the
/// repository configuration is rejected when it defines an executable filter.
const BASE_ARGS: &[&str] = &[
    "--no-pager",
    "--no-optional-locks",
    "--literal-pathspecs",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.pager=cat",
    "-c",
    "core.quotePath=false",
    "-c",
    "core.excludesFile=/dev/null",
    "-c",
    "core.attributesFile=/dev/null",
    "-c",
    "core.untrackedCache=false",
    "-c",
    "core.logAllRefUpdates=false",
    "-c",
    #[cfg(windows)]
    "core.sshCommand=false",
    #[cfg(not(windows))]
    "core.sshCommand=/usr/bin/false",
    "-c",
    "color.ui=false",
    "-c",
    "advice.detachedHead=false",
    "-c",
    "submodule.recurse=false",
    "-c",
    "fetch.recurseSubmodules=false",
    "-c",
    "protocol.allow=never",
    "-c",
    "protocol.file.allow=never",
    "-c",
    "protocol.git.allow=never",
    "-c",
    "protocol.ssh.allow=never",
    "-c",
    "protocol.https.allow=never",
    "-c",
    "protocol.http.allow=never",
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "protocol.fd.allow=never",
    "-c",
    "protocol.ftp.allow=never",
    "-c",
    "protocol.ftps.allow=never",
    "-c",
    "protocol.rsync.allow=never",
    "-c",
    "credential.helper=",
    "-c",
    #[cfg(windows)]
    "diff.external=false",
    #[cfg(not(windows))]
    "diff.external=/usr/bin/false",
    "-c",
    "diff.trustExitCode=false",
    "-c",
    "diff.noprefix=false",
    "-c",
    "diff.mnemonicPrefix=false",
    "-c",
    "diff.orderFile=/dev/null",
    "-c",
    "gc.auto=0",
    "-c",
    "maintenance.auto=false",
];

static GIT_BINARY: LazyLock<String> = LazyLock::new(crate::platform::resolve_git_binary);
static HOST_WORKING_TREE_DEFAULTS: OnceCell<WorkingTreeConfigDefaults> = OnceCell::const_new();

/// Safe scalar working-tree settings read once from the host's system/global Git config
/// (`--no-includes`, strictly allowlisted values) so isolated read-only Git commands still match
/// the host's line-ending and long-path behavior (notably Git for Windows' `core.autocrlf=true`)
/// without loading hooks, filters, includes, or external diff tools.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct WorkingTreeConfigDefaults {
    autocrlf: Option<&'static str>,
    eol: Option<&'static str>,
    longpaths: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LocalCoreOverrides {
    autocrlf: bool,
    eol: bool,
    longpaths: bool,
}

impl LocalCoreOverrides {
    fn all() -> Self {
        Self {
            autocrlf: true,
            eol: true,
            longpaths: true,
        }
    }

    fn merge(&mut self, other: Self) {
        self.autocrlf |= other.autocrlf;
        self.eol |= other.eol;
        self.longpaths |= other.longpaths;
    }
}

impl WorkingTreeConfigDefaults {
    fn is_empty(self) -> bool {
        self.autocrlf.is_none() && self.eol.is_none() && self.longpaths.is_none()
    }

    fn fallback_args(self, local: LocalCoreOverrides) -> Vec<String> {
        let mut args = Vec::new();
        if !local.autocrlf {
            if let Some(value) = self.autocrlf {
                args.push("-c".to_string());
                args.push(format!("core.autocrlf={value}"));
            }
        }
        if !local.eol {
            if let Some(value) = self.eol {
                args.push("-c".to_string());
                args.push(format!("core.eol={value}"));
            }
        }
        if !local.longpaths {
            if let Some(value) = self.longpaths {
                args.push("-c".to_string());
                args.push(format!("core.longpaths={value}"));
            }
        }
        args
    }
}

fn normalize_git_bool(raw: Option<&str>) -> Option<&'static str> {
    match raw {
        // A bare key with no `=` in `git config --null --list` means implicit boolean `true`.
        None => Some("true"),
        Some(value) => match value.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some("true"),
            "" | "false" | "no" | "off" | "0" => Some("false"),
            _ => None,
        },
    }
}

fn normalize_autocrlf(raw: Option<&str>) -> Option<&'static str> {
    if let Some(value) = raw {
        if value.trim().eq_ignore_ascii_case("input") {
            return Some("input");
        }
    }
    normalize_git_bool(raw)
}

fn normalize_eol(raw: Option<&str>) -> Option<&'static str> {
    match raw?.trim().to_ascii_lowercase().as_str() {
        "lf" => Some("lf"),
        "crlf" => Some("crlf"),
        "native" => Some("native"),
        _ => None,
    }
}

fn parse_working_tree_defaults(output: &str, defaults: &mut WorkingTreeConfigDefaults) {
    for record in output.split('\0') {
        if record.is_empty() {
            continue;
        }
        let (key, value) = match record.split_once('\n') {
            Some((key, value)) => (key, Some(value)),
            None => (record, None),
        };
        if key.eq_ignore_ascii_case("core.autocrlf") {
            if let Some(normalized) = normalize_autocrlf(value) {
                defaults.autocrlf = Some(normalized);
            }
        } else if key.eq_ignore_ascii_case("core.eol") {
            if let Some(normalized) = normalize_eol(value) {
                defaults.eol = Some(normalized);
            }
        } else if key.eq_ignore_ascii_case("core.longpaths") {
            if let Some(normalized) = normalize_git_bool(value) {
                defaults.longpaths = Some(normalized);
            }
        }
    }
}

fn neutral_cwd() -> PathBuf {
    let temp = std::env::temp_dir();
    if temp.is_dir() {
        temp
    } else {
        PathBuf::from("/")
    }
}

fn set_env_var(environment: &mut Vec<(String, String)>, key: &str, value: String) {
    #[cfg(windows)]
    let matches_key = |existing: &str| existing.eq_ignore_ascii_case(key);
    #[cfg(not(windows))]
    let matches_key = |existing: &str| existing == key;

    environment.retain(|(existing, _)| !matches_key(existing));
    environment.push((key.to_string(), value));
}

fn host_config_environment(extra_env: &[(String, String)]) -> Vec<(String, String)> {
    let mut environment = Vec::new();
    push_os_git_base_env(&mut environment);
    environment.extend([
        ("LC_ALL".to_string(), "C".to_string()),
        ("LANG".to_string(), "C".to_string()),
        ("GIT_OPTIONAL_LOCKS".to_string(), "0".to_string()),
        ("GIT_TERMINAL_PROMPT".to_string(), "0".to_string()),
        ("GIT_PAGER".to_string(), "cat".to_string()),
        ("PAGER".to_string(), "cat".to_string()),
        ("GIT_NO_LAZY_FETCH".to_string(), "1".to_string()),
    ]);
    for key in [
        "XDG_CONFIG_HOME",
        "GIT_CONFIG_SYSTEM",
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_NOSYSTEM",
    ] {
        if let Ok(value) = std::env::var(key) {
            if !value.is_empty() {
                set_env_var(&mut environment, key, value);
            }
        }
    }
    #[cfg(windows)]
    if let Ok(program_data) = std::env::var("PROGRAMDATA") {
        if !program_data.is_empty() {
            set_env_var(&mut environment, "PROGRAMDATA", program_data);
        }
    }
    for (key, value) in extra_env {
        set_env_var(&mut environment, key, value.clone());
    }
    environment
}

async fn run_host_config_scope(
    scope_flag: &str,
    environment: &[(String, String)],
) -> Option<String> {
    let mut spec = CommandSpec::new(git_binary(), neutral_cwd());
    spec.args = vec![
        "config".to_string(),
        scope_flag.to_string(),
        "--no-includes".to_string(),
        "--null".to_string(),
        "--list".to_string(),
    ];
    spec.env = environment.to_vec();
    spec.timeout = GIT_TIMEOUT;
    spec.max_stdout = CONFIG_MAX_BYTES;
    spec.max_stderr = STDERR_MAX_BYTES;
    let output = run_command(spec).await.ok()?;
    if output.code == Some(0) && !output.timed_out && !output.overflow {
        Some(output.stdout)
    } else {
        None
    }
}

async fn read_host_working_tree_defaults(
    extra_env: &[(String, String)],
) -> WorkingTreeConfigDefaults {
    let environment = host_config_environment(extra_env);
    let mut defaults = WorkingTreeConfigDefaults::default();

    #[cfg(windows)]
    {
        let nosystem = environment
            .iter()
            .any(|(key, value)| key.eq_ignore_ascii_case("GIT_CONFIG_NOSYSTEM") && value == "1");
        let explicit_system = environment
            .iter()
            .any(|(key, value)| key.eq_ignore_ascii_case("GIT_CONFIG_SYSTEM") && !value.is_empty());
        if !nosystem && !explicit_system {
            if let Some((_, program_data)) = environment
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("PROGRAMDATA"))
            {
                let program_data_config = PathBuf::from(program_data).join("Git").join("config");
                if let Ok(metadata) = fs::metadata(&program_data_config) {
                    if metadata.is_file() && metadata.len() <= MAX_CONFIG_FILE_BYTES {
                        if let Ok(output) = run_config_file(&program_data_config).await {
                            if output.code == Some(0) && !output.timed_out && !output.overflow {
                                parse_working_tree_defaults(&output.stdout, &mut defaults);
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(system_stdout) = run_host_config_scope("--system", &environment).await {
        parse_working_tree_defaults(&system_stdout, &mut defaults);
    }
    if let Some(global_stdout) = run_host_config_scope("--global", &environment).await {
        parse_working_tree_defaults(&global_stdout, &mut defaults);
    }
    defaults
}

async fn host_working_tree_defaults() -> WorkingTreeConfigDefaults {
    *HOST_WORKING_TREE_DEFAULTS
        .get_or_init(|| async { read_host_working_tree_defaults(&[]).await })
        .await
}

fn parse_plain_config_core_keys(bytes: &[u8]) -> Option<LocalCoreOverrides> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) || bytes.contains(&0) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut in_core_section = false;
    let mut overrides = LocalCoreOverrides::default();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim_end().ends_with('\\') {
            return None;
        }
        let trimmed = line.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('[') {
            let (header, after) = rest.split_once(']')?;
            if header.contains('[') {
                return None;
            }
            let trailing = after.trim_start_matches([' ', '\t']);
            if !trailing.is_empty() && !trailing.starts_with('#') && !trailing.starts_with(';') {
                return None;
            }
            in_core_section = header.trim().eq_ignore_ascii_case("core");
            continue;
        }
        if !in_core_section {
            continue;
        }
        let key = trimmed
            .split_once('=')
            .map_or(trimmed, |(left, _)| left)
            .split(['#', ';'])
            .next()
            .unwrap_or("")
            .trim_end_matches([' ', '\t']);
        if key.eq_ignore_ascii_case("autocrlf") {
            overrides.autocrlf = true;
        } else if key.eq_ignore_ascii_case("eol") {
            overrides.eol = true;
        } else if key.eq_ignore_ascii_case("longpaths") {
            overrides.longpaths = true;
        }
    }
    Some(overrides)
}

fn parse_null_config_core_overrides(output: &str) -> LocalCoreOverrides {
    let mut overrides = LocalCoreOverrides::default();
    for record in output.split('\0') {
        if record.is_empty() {
            continue;
        }
        let key = match record.split_once('\n') {
            Some((key, _)) => key,
            None => record,
        };
        if key.eq_ignore_ascii_case("core.autocrlf") {
            overrides.autocrlf = true;
        } else if key.eq_ignore_ascii_case("core.eol") {
            overrides.eol = true;
        } else if key.eq_ignore_ascii_case("core.longpaths") {
            overrides.longpaths = true;
        }
    }
    overrides
}

async fn config_file_core_overrides(path: &Path, boundary: &Path) -> LocalCoreOverrides {
    use std::io::Read;

    let validated = match validate_config_file(path, boundary) {
        Ok(Some(file)) => file,
        Ok(None) => return LocalCoreOverrides::default(),
        Err(_) => return LocalCoreOverrides::all(),
    };
    if let Ok(handle) = fs::File::open(&validated) {
        let mut bytes = Vec::new();
        if handle
            .take(MAX_CONFIG_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_ok()
            && bytes.len() as u64 <= MAX_CONFIG_FILE_BYTES
        {
            if let Some(parsed) = parse_plain_config_core_keys(&bytes) {
                return parsed;
            }
        }
    }
    match run_config_file(&validated).await {
        Ok(output) if output.code == Some(0) && !output.timed_out && !output.overflow => {
            parse_null_config_core_overrides(&output.stdout)
        }
        _ => LocalCoreOverrides::all(),
    }
}

async fn local_working_tree_overrides(metadata: &GitMetadata) -> LocalCoreOverrides {
    let mut overrides =
        config_file_core_overrides(&metadata.common_dir.join("config"), &metadata.common_dir)
            .await;
    let worktree_overrides =
        config_file_core_overrides(&metadata.git_dir.join("config.worktree"), &metadata.git_dir)
            .await;
    overrides.merge(worktree_overrides);
    overrides
}

pub fn git_binary() -> &'static str {
    GIT_BINARY.as_str()
}

fn push_os_git_base_env(environment: &mut Vec<(String, String)>) {
    #[cfg(windows)]
    {
        environment.push(("PATH".to_string(), crate::platform::default_system_path()));
        if let Some(home) = crate::platform::home_dir() {
            let home_string = home.to_string_lossy().into_owned();
            environment.push(("USERPROFILE".to_string(), home_string.clone()));
            environment.push(("HOME".to_string(), home_string));
        }
        let system_root = std::env::var("SystemRoot")
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| r"C:\Windows".to_string());
        environment.push(("SystemRoot".to_string(), system_root));
        if let Ok(comspec) = std::env::var("ComSpec") {
            if !comspec.is_empty() {
                environment.push(("ComSpec".to_string(), comspec));
            }
        }
        let temp = std::env::var("TEMP")
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| std::env::temp_dir().to_string_lossy().into_owned());
        environment.push(("TEMP".to_string(), temp.clone()));
        let tmp = std::env::var("TMP")
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or(temp);
        environment.push(("TMP".to_string(), tmp));
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
        environment.push((
            "PATH".to_string(),
            crate::platform::default_system_path(),
        ));
        environment.push(("HOME".to_string(), home));
        if let Ok(tmpdir) = std::env::var("TMPDIR") {
            environment.push(("TMPDIR".to_string(), tmpdir));
        }
    }
}

fn git_environment(repo: &Path, metadata: Option<&GitMetadata>) -> Vec<(String, String)> {
    let mut environment = Vec::new();
    push_os_git_base_env(&mut environment);
    environment.extend([
        ("LC_ALL".to_string(), "C".to_string()),
        ("LANG".to_string(), "C".to_string()),
        ("GIT_OPTIONAL_LOCKS".to_string(), "0".to_string()),
        ("GIT_TERMINAL_PROMPT".to_string(), "0".to_string()),
        ("GIT_PAGER".to_string(), "cat".to_string()),
        ("PAGER".to_string(), "cat".to_string()),
        ("GIT_CONFIG_GLOBAL".to_string(), "/dev/null".to_string()),
        ("GIT_CONFIG_SYSTEM".to_string(), "/dev/null".to_string()),
        ("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string()),
        ("GIT_ATTR_NOSYSTEM".to_string(), "1".to_string()),
        ("GIT_ALLOW_PROTOCOL".to_string(), String::new()),
        ("GIT_PROTOCOL_FROM_USER".to_string(), "0".to_string()),
        ("GIT_NO_LAZY_FETCH".to_string(), "1".to_string()),
        (
            "GIT_SSH_COMMAND".to_string(),
            DISABLED_COMMAND.to_string(),
        ),
        ("GIT_SSH".to_string(), DISABLED_COMMAND.to_string()),
        ("GIT_ASKPASS".to_string(), DISABLED_COMMAND.to_string()),
        ("SSH_ASKPASS".to_string(), DISABLED_COMMAND.to_string()),
        ("GIT_EDITOR".to_string(), DISABLED_COMMAND.to_string()),
        (
            "GIT_SEQUENCE_EDITOR".to_string(),
            DISABLED_COMMAND.to_string(),
        ),
        ("GIT_MERGE_AUTOEDIT".to_string(), "no".to_string()),
        (
            "GIT_WORK_TREE".to_string(),
            repo.to_string_lossy().into_owned(),
        ),
        (
            "GIT_DISCOVERY_ACROSS_FILESYSTEM".to_string(),
            "0".to_string(),
        ),
    ]);
    if let Some(parent) = repo.parent() {
        environment.push((
            "GIT_CEILING_DIRECTORIES".to_string(),
            parent.to_string_lossy().into_owned(),
        ));
    }
    if let Some(metadata) = metadata {
        // Bind every command to the gitdir validated by the containment checks instead of
        // rediscovering `.git`, which could have been swapped after validation.
        environment.push((
            "GIT_DIR".to_string(),
            metadata.git_dir.to_string_lossy().into_owned(),
        ));
        environment.push((
            "GIT_COMMON_DIR".to_string(),
            metadata.common_dir.to_string_lossy().into_owned(),
        ));
    }
    environment
}

fn config_environment() -> Vec<(String, String)> {
    let mut environment = Vec::new();
    push_os_git_base_env(&mut environment);
    environment.extend([
        ("LC_ALL".to_string(), "C".to_string()),
        ("LANG".to_string(), "C".to_string()),
        ("GIT_OPTIONAL_LOCKS".to_string(), "0".to_string()),
        ("GIT_TERMINAL_PROMPT".to_string(), "0".to_string()),
        ("GIT_PAGER".to_string(), "cat".to_string()),
        ("PAGER".to_string(), "cat".to_string()),
        ("GIT_CONFIG_GLOBAL".to_string(), "/dev/null".to_string()),
        ("GIT_CONFIG_SYSTEM".to_string(), "/dev/null".to_string()),
        ("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string()),
        ("GIT_ATTR_NOSYSTEM".to_string(), "1".to_string()),
        ("GIT_NO_LAZY_FETCH".to_string(), "1".to_string()),
    ]);
    #[cfg(not(windows))]
    environment.push(("GIT_CEILING_DIRECTORIES".to_string(), "/".to_string()));
    environment
}

pub(crate) async fn run_git(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    args: &[&str],
    timeout: Duration,
    max_stdout: usize,
) -> std::io::Result<CommandOutput> {
    let host_defaults = host_working_tree_defaults().await;
    run_git_with_defaults(repo, metadata, args, timeout, max_stdout, host_defaults).await
}

async fn run_git_with_defaults(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    args: &[&str],
    timeout: Duration,
    max_stdout: usize,
    host_defaults: WorkingTreeConfigDefaults,
) -> std::io::Result<CommandOutput> {
    let fallback_args = if host_defaults.is_empty() {
        Vec::new()
    } else {
        let local_overrides = match metadata {
            Some(meta) => local_working_tree_overrides(meta).await,
            None => LocalCoreOverrides::default(),
        };
        host_defaults.fallback_args(local_overrides)
    };
    let mut spec = CommandSpec::new(git_binary(), repo.to_path_buf());
    spec.args = BASE_ARGS
        .iter()
        .map(|value| (*value).to_string())
        .chain(fallback_args)
        .chain(args.iter().map(|value| (*value).to_string()))
        .collect();
    spec.env = git_environment(repo, metadata);
    spec.timeout = timeout;
    spec.max_stdout = max_stdout;
    spec.max_stderr = STDERR_MAX_BYTES;
    run_command(spec).await
}

/// Reads one explicitly validated config file from a neutral non-repository cwd. Git parses the
/// keys without following includes; the returned keys are then screened before repository use.
async fn run_config_file(file: &Path) -> std::io::Result<CommandOutput> {
    let mut spec = CommandSpec::new(git_binary(), neutral_cwd());
    spec.args = vec![
        "config".to_string(),
        "--file".to_string(),
        file.to_string_lossy().into_owned(),
        "--no-includes".to_string(),
        "--null".to_string(),
        "--list".to_string(),
    ];
    spec.env = config_environment();
    spec.timeout = GIT_TIMEOUT;
    spec.max_stdout = CONFIG_MAX_BYTES;
    spec.max_stderr = STDERR_MAX_BYTES;
    run_command(spec).await
}

/// Public failure summary. Raw Git stderr can echo repository paths or remote URLs, so only the
/// timeout and size-cap nature is preserved alongside a fixed reason.
pub(crate) fn git_failure(output: &CommandOutput) -> &'static str {
    if output.timed_out {
        "Git command timed out"
    } else if output.overflow {
        "Git output exceeded the size limit"
    } else {
        "Git command failed"
    }
}

async fn git_or_throw(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    args: &[&str],
    timeout: Duration,
    max_stdout: usize,
) -> Result<String, AppError> {
    let output = run_git(repo, metadata, args, timeout, max_stdout)
        .await
        .map_err(|_| AppError::new("Git command could not be started"))?;
    if output.code != Some(0) {
        return Err(AppError::new(git_failure(&output)));
    }
    Ok(output.stdout)
}

fn hex(bytes: &[u8]) -> String {
    let mut value = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut value, "{byte:02x}");
    }
    value
}

pub fn repository_id(canonical_path: &Path) -> String {
    let digest = Sha256::digest(canonical_path.to_string_lossy().as_bytes());
    hex(&digest)[..20].to_string()
}

/// Stable repository ids are the first 20 hex characters of the SHA-256 of the canonical path.
pub(crate) fn is_repository_id(value: &str) -> bool {
    value.len() == 20
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Tracked,
    Untracked,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    pub path: String,
    pub previous_path: Option<String>,
    pub x: char,
    pub y: char,
    pub kind: StatusKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawStatus {
    pub entries: Vec<StatusEntry>,
    pub branch: String,
    pub head_oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: i64,
    pub behind: i64,
}

fn split_fields(line: &str, count: usize) -> Option<(Vec<&str>, &str)> {
    let mut fields = Vec::with_capacity(count);
    let mut index = 0_usize;
    for _ in 0..count {
        let space = line.get(index..)?.find(' ')? + index;
        fields.push(line.get(index..space)?);
        index = space + 1;
    }
    Some((fields, line.get(index..)?))
}

fn valid_xy(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(x) = chars.next() else {
        return false;
    };
    let Some(y) = chars.next() else {
        return false;
    };
    if chars.next().is_some() {
        return false;
    }
    const ALLOWED: &str = ".MTADRCU";
    ALLOWED.contains(x) && ALLOWED.contains(y)
}

pub fn parse_status(output: &str) -> RawStatus {
    let tokens: Vec<&str> = output.split('\0').collect();
    let mut entries = Vec::new();
    let mut branch = "HEAD".to_string();
    let mut head_oid = None;
    let mut upstream = None;
    let mut ahead = 0_i64;
    let mut behind = 0_i64;

    let mut index = 0_usize;
    while index < tokens.len() {
        let raw_token = tokens[index];
        if raw_token.is_empty() {
            index += 1;
            continue;
        }
        let line = raw_token;

        if let Some(value) = line.strip_prefix("# branch.head ") {
            let value = value.trim();
            if !value.is_empty() && value != "(detached)" {
                branch = value.to_string();
            }
            index += 1;
            continue;
        }
        if let Some(value) = line.strip_prefix("# branch.oid ") {
            let value = value.trim();
            if !value.is_empty() && value != "(initial)" && is_oid(value) {
                head_oid = Some(value.to_string());
            }
            index += 1;
            continue;
        }
        if let Some(value) = line.strip_prefix("# branch.upstream ") {
            let value = value.trim();
            upstream = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            };
            index += 1;
            continue;
        }
        if let Some(value) = line.strip_prefix("# branch.ab ") {
            if let Some((left, right)) = value.trim().split_once(" -") {
                if let Some(left) = left.strip_prefix('+') {
                    if let (Ok(left), Ok(right)) = (left.parse::<i64>(), right.parse::<i64>()) {
                        ahead = left;
                        behind = right;
                    }
                }
            }
            index += 1;
            continue;
        }
        if line.starts_with("# ") {
            index += 1;
            continue;
        }

        let Some(kind) = line.chars().next() else {
            index += 1;
            continue;
        };
        if kind == '?' {
            let path = line.get(2..).unwrap_or("");
            if !path.is_empty() {
                entries.push(StatusEntry {
                    path: path.to_string(),
                    previous_path: None,
                    x: '?',
                    y: '?',
                    kind: StatusKind::Untracked,
                });
            }
            index += 1;
            continue;
        }
        if kind == '!' {
            index += 1;
            continue;
        }
        if kind == '1' {
            if let Some((fields, rest)) = split_fields(line, 8) {
                if let Some(xy) = fields.get(1).copied() {
                    if valid_xy(xy) && !rest.is_empty() {
                        let mut chars = xy.chars();
                        entries.push(StatusEntry {
                            path: rest.to_string(),
                            previous_path: None,
                            x: chars.next().unwrap_or('.'),
                            y: chars.next().unwrap_or('.'),
                            kind: StatusKind::Tracked,
                        });
                    }
                }
            }
            index += 1;
            continue;
        }
        if kind == '2' {
            if let Some((fields, rest)) = split_fields(line, 9) {
                if let Some(xy) = fields.get(1).copied() {
                    if valid_xy(xy) && !rest.is_empty() {
                        let previous = tokens.get(index + 1).copied().unwrap_or("");
                        if !previous.is_empty() {
                            index += 1;
                        }
                        let mut chars = xy.chars();
                        entries.push(StatusEntry {
                            path: rest.to_string(),
                            previous_path: if previous.is_empty() {
                                None
                            } else {
                                Some(previous.to_string())
                            },
                            x: chars.next().unwrap_or('.'),
                            y: chars.next().unwrap_or('.'),
                            kind: StatusKind::Tracked,
                        });
                    }
                }
            }
            index += 1;
            continue;
        }
        if kind == 'u' {
            if let Some((fields, rest)) = split_fields(line, 10) {
                if let Some(xy) = fields.get(1).copied() {
                    if valid_xy(xy) && !rest.is_empty() {
                        let mut chars = xy.chars();
                        entries.push(StatusEntry {
                            path: rest.to_string(),
                            previous_path: None,
                            x: chars.next().unwrap_or('U'),
                            y: chars.next().unwrap_or('U'),
                            kind: StatusKind::Conflict,
                        });
                    }
                }
            }
            index += 1;
            continue;
        }
        index += 1;
    }

    RawStatus {
        entries,
        branch,
        head_oid,
        upstream,
        ahead,
        behind,
    }
}

async fn status_output(repo: &Path, metadata: Option<&GitMetadata>) -> Result<String, AppError> {
    let path = repo.to_path_buf();
    let root = metadata.map(|metadata| metadata.workspace_root.clone());
    tokio::task::spawn_blocking(move || {
        let fallback;
        let root = match root.as_deref() {
            Some(root) => root,
            None => {
                fallback = crate::platform::canonicalize_path(&path)
                    .map_err(|_| AppError::new("Could not resolve repository working tree"))?;
                &fallback
            }
        };
        metadata::validate_status_tree(&path, root).map_err(AppError::new)
    })
    .await
    .map_err(|_| AppError::new("Could not validate repository working tree"))??;

    let output = run_git(
        repo,
        metadata,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ],
        GIT_TIMEOUT,
        STATUS_MAX_BYTES,
    )
    .await
    .map_err(|_| AppError::new("Git command could not be started"))?;
    if output.timed_out {
        return Err(AppError::new("Git status timed out"));
    }
    if output.overflow {
        return Err(AppError::new(
            "Git status output exceeds the inspection limit",
        ));
    }
    if output.code != Some(0) {
        return Err(AppError::new("Could not read Git status"));
    }
    Ok(output.stdout)
}

async fn read_status(repo: &Path, metadata: Option<&GitMetadata>) -> Result<RawStatus, AppError> {
    Ok(parse_status(&status_output(repo, metadata).await?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineStat {
    pub additions: u64,
    pub deletions: u64,
}

pub fn parse_numstat(output: &str) -> HashMap<String, LineStat> {
    let tokens: Vec<&str> = output.split('\0').collect();
    let mut stats = HashMap::new();
    let mut index = 0_usize;
    while index < tokens.len() {
        let token = tokens[index];
        if token.is_empty() {
            index += 1;
            continue;
        }
        let Some(first_tab) = token.find('\t') else {
            index += 1;
            continue;
        };
        let Some(second_offset) = token.get(first_tab + 1..).and_then(|rest| rest.find('\t'))
        else {
            index += 1;
            continue;
        };
        let second_tab = first_tab + 1 + second_offset;
        let add_raw = &token[..first_tab];
        let delete_raw = &token[first_tab + 1..second_tab];
        let mut file_path = token.get(second_tab + 1..).unwrap_or("");

        if file_path.is_empty() {
            let Some(next) = tokens.get(index + 2).copied() else {
                index += 1;
                continue;
            };
            index += 2;
            file_path = next;
        }
        if file_path.is_empty() {
            index += 1;
            continue;
        }
        let additions = if add_raw == "-" {
            0
        } else {
            add_raw.parse::<u64>().unwrap_or(0)
        };
        let deletions = if delete_raw == "-" {
            0
        } else {
            delete_raw.parse::<u64>().unwrap_or(0)
        };
        stats.insert(
            file_path.to_string(),
            LineStat {
                additions,
                deletions,
            },
        );
        index += 1;
    }
    stats
}

async fn read_numstat(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    cached: bool,
) -> Result<HashMap<String, LineStat>, AppError> {
    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--numstat",
        "-z",
        "--ignore-submodules=all",
    ];
    if cached {
        args.push("--cached");
    }
    let output = run_git(repo, metadata, &args, GIT_TIMEOUT, NUMSTAT_MAX_BYTES)
        .await
        .map_err(|_| AppError::new("Git command could not be started"))?;
    if output.timed_out {
        return Err(AppError::new("Git diff stats timed out"));
    }
    if output.overflow {
        return Err(AppError::new("Git diff stats exceed the inspection limit"));
    }
    if output.code != Some(0) {
        return Err(AppError::new("Could not read Git diff stats"));
    }
    Ok(parse_numstat(&output.stdout))
}

struct UntrackedCount {
    lines: u64,
    bytes_read: u64,
    truncated: bool,
}

fn count_untracked_lines(repo: &Path, relative: &str, max_bytes: u64) -> UntrackedCount {
    if !is_safe_relative_path(relative) {
        return UntrackedCount {
            lines: 0,
            bytes_read: 0,
            truncated: false,
        };
    }
    let absolute = repo.join(relative);
    let info = match fs::symlink_metadata(&absolute) {
        Ok(info) => info,
        Err(_) => {
            return UntrackedCount {
                lines: 0,
                bytes_read: 0,
                truncated: false,
            };
        }
    };
    if !info.is_file() || info.len() == 0 || max_bytes == 0 {
        return UntrackedCount {
            lines: 0,
            bytes_read: 0,
            truncated: false,
        };
    }

    use std::io::Read;
    let mut handle = match fs::File::open(&absolute) {
        Ok(handle) => handle,
        Err(_) => {
            return UntrackedCount {
                lines: 0,
                bytes_read: 0,
                truncated: true,
            };
        }
    };
    let size = usize::try_from(info.len()).unwrap_or(UNTRACKED_READ_BYTES);
    let budget = usize::try_from(max_bytes).unwrap_or(UNTRACKED_READ_BYTES);
    let length = UNTRACKED_READ_BYTES.min(size).min(budget);
    let mut buffer = vec![0_u8; length];
    let bytes_read = match handle.read(&mut buffer) {
        Ok(bytes_read) => bytes_read,
        Err(_) => {
            return UntrackedCount {
                lines: 0,
                bytes_read: 0,
                truncated: true,
            };
        }
    };
    if bytes_read == 0 {
        return UntrackedCount {
            lines: 0,
            bytes_read: 0,
            truncated: info.len() > 0,
        };
    }
    let chunk = &buffer[..bytes_read];
    if chunk.contains(&0) {
        return UntrackedCount {
            lines: 0,
            bytes_read: bytes_read as u64,
            truncated: false,
        };
    }
    let newlines = chunk.iter().filter(|byte| **byte == b'\n').count() as u64;
    let lines = if chunk.last() == Some(&b'\n') {
        newlines
    } else {
        newlines + 1
    };
    UntrackedCount {
        lines,
        bytes_read: bytes_read as u64,
        truncated: info.len() > bytes_read as u64,
    }
}

async fn read_last_fetch(repo: &Path, metadata: Option<&GitMetadata>) -> Option<String> {
    let common_dir = if let Some(metadata) = metadata {
        metadata.common_dir.clone()
    } else {
        let common = git_or_throw(
            repo,
            metadata,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            GIT_TIMEOUT,
            CONFIG_MAX_BYTES,
        )
        .await
        .ok()?;
        let common = common.trim();
        if common.is_empty() {
            return None;
        }
        PathBuf::from(common)
    };
    let metadata = fs::metadata(common_dir.join("FETCH_HEAD")).ok()?;
    metadata.modified().ok().and_then(iso_from_system_time)
}

pub async fn worktree_list(
    repo: &Path,
    metadata: Option<&GitMetadata>,
) -> Result<Vec<WorktreeInfo>, AppError> {
    let output = git_or_throw(
        repo,
        metadata,
        &["worktree", "list", "--porcelain", "-z"],
        GIT_TIMEOUT,
        1024 * 1024,
    )
    .await?;
    let mut worktrees = parse_worktrees(&output);
    for wt in &mut worktrees {
        if let Ok(canonical) = crate::platform::canonicalize_path(Path::new(&wt.path)) {
            if let Some(canonical_str) = canonical.to_str() {
                wt.path = canonical_str.to_string();
            }
            if let Some(workspace_root) = metadata.map(|meta| meta.workspace_root.as_path()) {
                wt.outside_root = !crate::platform::path_is_within(workspace_root, &canonical);
            }
        } else if let Some(workspace_root) = metadata.map(|meta| meta.workspace_root.as_path()) {
            wt.outside_root = !worktree_is_within_root(workspace_root, Path::new(&wt.path));
        }
    }
    Ok(worktrees)
}

/// Checks whether a worktree path stays inside `workspace_root`. When a prunable worktree directory
/// has already been deleted from disk, canonicalizes its longest existing ancestor and rejoins the
/// remaining components so macOS `/var` -> `/private/var` and Windows `\\?\` prefixes match.
fn worktree_is_within_root(workspace_root: &Path, candidate: &Path) -> bool {
    if let Ok(canonical) = crate::platform::canonicalize_path(candidate) {
        return crate::platform::path_is_within(workspace_root, &canonical);
    }
    let mut current = candidate;
    let mut suffix = Vec::new();
    while let Some(parent) = current.parent() {
        if let Some(name) = current.file_name() {
            suffix.push(name.to_os_string());
        }
        if let Ok(mut base) = crate::platform::canonicalize_path(parent) {
            for part in suffix.into_iter().rev() {
                base.push(part);
            }
            return crate::platform::path_is_within(workspace_root, &base);
        }
        current = parent;
    }
    crate::platform::path_is_within(workspace_root, candidate)
}

pub fn parse_worktrees(output: &str) -> Vec<WorktreeInfo> {
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    let mut current = Vec::new();
    let tokens: Vec<&str> = if output.contains('\0') {
        output.split('\0').collect()
    } else {
        output.lines().collect()
    };
    for line in tokens {
        if line.is_empty() {
            if !current.is_empty() {
                blocks.push(std::mem::take(&mut current));
            }
            continue;
        }
        current.push(line);
    }
    if !current.is_empty() {
        blocks.push(current);
    }

    let mut worktrees = Vec::with_capacity(blocks.len());
    for (index, block) in blocks.iter().enumerate() {
        let mut path = None;
        let mut head = String::new();
        let mut branch: Option<String> = None;
        let mut is_bare = false;
        let mut detached = false;
        let mut prunable = false;
        for line in block {
            if let Some(value) = line.strip_prefix("worktree ") {
                path = Some(value.to_string());
            } else if let Some(value) = line.strip_prefix("HEAD ") {
                head = value.to_string();
            } else if let Some(value) = line.strip_prefix("branch ") {
                branch = Some(
                    value
                        .strip_prefix("refs/heads/")
                        .unwrap_or(value)
                        .to_string(),
                );
            } else if *line == "bare" {
                is_bare = true;
            } else if *line == "detached" {
                detached = true;
            } else if *line == "prunable" || line.starts_with("prunable ") {
                prunable = true;
            }
        }
        let Some(path) = path else {
            continue;
        };
        let is_detached = detached || (branch.is_none() && !is_bare);
        worktrees.push(WorktreeInfo {
            path,
            branch: if is_detached { None } else { branch },
            head,
            is_main: index == 0,
            is_bare,
            is_detached,
            prunable,
            outside_root: false,
        });
    }
    worktrees
}

#[derive(Debug, Default, Clone, Copy)]
struct BranchRefs {
    master: bool,
    main: bool,
}

/// Reads the two local branch refs through `for-each-ref`, so packed refs count without any
/// network access. A failure degrades the hygiene flag instead of failing the inspection.
async fn read_branch_refs(repo: &Path, metadata: Option<&GitMetadata>) -> BranchRefs {
    let output = match run_git(
        repo,
        metadata,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads/master",
            "refs/heads/main",
        ],
        GIT_TIMEOUT,
        64 * 1024,
    )
    .await
    {
        Ok(output) => output,
        Err(_) => return BranchRefs::default(),
    };
    if output.code != Some(0) || output.overflow || output.timed_out {
        return BranchRefs::default();
    }
    let mut refs = BranchRefs::default();
    for line in output.stdout.lines() {
        match line.trim() {
            "refs/heads/master" => refs.master = true,
            "refs/heads/main" => refs.main = true,
            _ => {}
        }
    }
    refs
}

fn has_agents_doc(repo: &Path) -> bool {
    ["AGENTS.md", "CLAUDE.md"].iter().any(|name| {
        fs::symlink_metadata(repo.join(name))
            .map(|metadata| metadata.is_file())
            .unwrap_or(false)
    })
}

#[derive(Debug)]
pub struct Inspection {
    pub summary: RepositorySummary,
    pub files: Vec<FileChange>,
    pub branches: BranchInspection,
    /// Full same-pass submodule inspection, including workspace-group correlations.
    pub submodules: crate::submodules::SubmoduleInspection,
}

struct FileComputation {
    files: Vec<FileChange>,
    staged: u64,
    unstaged: u64,
    untracked: u64,
    conflicts: u64,
    additions: u64,
    deletions: u64,
    local_modification_estimate: Option<crate::contracts::LocalModificationEstimate>,
    warnings: Vec<String>,
}

fn compute_files(
    repo: PathBuf,
    entries: Vec<StatusEntry>,
    staged_stats: HashMap<String, LineStat>,
    unstaged_stats: HashMap<String, LineStat>,
) -> FileComputation {
    let mut warnings = Vec::new();
    let mut estimate = None;
    if !entries.is_empty() {
        let paths: Vec<String> = entries.iter().map(|entry| entry.path.clone()).collect();
        let estimated = estimate_local_modification(&repo, &paths);
        estimate = estimated.estimate;
        warnings.extend(estimated.warnings);
    }

    let mut files = Vec::with_capacity(entries.len());
    let mut staged = 0_u64;
    let mut unstaged = 0_u64;
    let mut untracked = 0_u64;
    let mut conflicts = 0_u64;
    let mut additions = 0_u64;
    let mut deletions = 0_u64;
    let mut untracked_reads = 0_usize;
    let mut untracked_budget = MAX_UNTRACKED_BYTES;
    let mut untracked_approximate = false;
    let mut untracked_skipped = 0_u64;

    for entry in entries {
        let staged_stat = staged_stats.get(&entry.path);
        let unstaged_stat = unstaged_stats.get(&entry.path);
        let mut file_additions = staged_stat.map_or(0, |stat| stat.additions)
            + unstaged_stat.map_or(0, |stat| stat.additions);
        let file_deletions = staged_stat.map_or(0, |stat| stat.deletions)
            + unstaged_stat.map_or(0, |stat| stat.deletions);

        match entry.kind {
            StatusKind::Untracked => {
                untracked += 1;
                if !is_safe_relative_path(&entry.path) {
                    untracked_skipped += 1;
                } else if untracked_reads < MAX_UNTRACKED_READS && untracked_budget > 0 {
                    let counted = count_untracked_lines(&repo, &entry.path, untracked_budget);
                    file_additions = counted.lines;
                    untracked_budget = untracked_budget.saturating_sub(counted.bytes_read);
                    untracked_reads += 1;
                    if counted.truncated {
                        untracked_approximate = true;
                    }
                } else {
                    untracked_skipped += 1;
                }
            }
            StatusKind::Conflict => {
                conflicts += 1;
                unstaged += 1;
            }
            StatusKind::Tracked => {
                if entry.x != '.' {
                    staged += 1;
                }
                if entry.y != '.' {
                    unstaged += 1;
                }
            }
        }

        additions += file_additions;
        deletions += file_deletions;

        let status = match entry.kind {
            StatusKind::Untracked => "??".to_string(),
            StatusKind::Conflict => "U".to_string(),
            StatusKind::Tracked => {
                if entry.x != '.' {
                    entry.x.to_string()
                } else {
                    entry.y.to_string()
                }
            }
        };

        files.push(FileChange {
            path: entry.path,
            previous_path: entry.previous_path,
            status,
            staged: entry.kind == StatusKind::Tracked && entry.x != '.',
            unstaged: entry.kind == StatusKind::Conflict
                || (entry.kind == StatusKind::Tracked && entry.y != '.'),
            untracked: entry.kind == StatusKind::Untracked,
            conflicted: entry.kind == StatusKind::Conflict,
            additions: file_additions,
            deletions: file_deletions,
        });
    }

    files.sort_by(|left, right| left.path.cmp(&right.path));
    if untracked_approximate {
        warnings
            .push("Untracked additions are approximate (per-file read cap reached)".to_string());
    }
    if untracked_skipped > 0 {
        warnings.push(format!(
            "{untracked_skipped} untracked file(s) were not counted (inspection budget)"
        ));
    }

    FileComputation {
        files,
        staged,
        unstaged,
        untracked,
        conflicts,
        additions,
        deletions,
        local_modification_estimate: estimate,
        warnings,
    }
}

pub async fn inspect_repository(
    repo: &Path,
    metadata: Option<&GitMetadata>,
) -> Result<Inspection, AppError> {
    let status = read_status(repo, metadata).await?;
    inspect_observed_repository(repo, metadata, status).await
}

/// Group-scoped inspection: submodule correlation uses the catalog shared by every member, so
/// origins are indexed once and each linked HEAD is resolved at most once.
pub async fn inspect_repository_with_catalog(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    catalog: Option<Arc<crate::submodules::WorkspaceSubmoduleCatalog>>,
) -> Result<Inspection, AppError> {
    let status = read_status(repo, metadata).await?;
    inspect_observed_repository_with_catalog(repo, metadata, status, catalog.as_deref()).await
}

pub(crate) async fn inspect_observed_repository(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    status: RawStatus,
) -> Result<Inspection, AppError> {
    inspect_observed_repository_inner(repo, metadata, status, None, true).await
}

/// Variant used before `assemble_repository_detail`, which runs submodule inspection once with the
/// workspace correlation catalog in parallel with refs and commits.
pub(crate) async fn inspect_observed_repository_without_submodules(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    status: RawStatus,
) -> Result<Inspection, AppError> {
    inspect_observed_repository_inner(repo, metadata, status, None, false).await
}

/// Returns true when `<common_dir>/worktrees` exists and contains at least one entry (or cannot
/// be read safely, failing over to `git worktree list`). When false for a non-worktree repository,
/// the main working tree is the sole worktree and `git worktree list` can be skipped.
fn has_linked_worktrees_dir(common_dir: &Path) -> bool {
    let dir = common_dir.join("worktrees");
    match fs::read_dir(&dir) {
        Ok(mut entries) => entries.next().is_some(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

fn single_main_worktree(repo: &Path, branch: &str, head_oid: String) -> Vec<WorktreeInfo> {
    let path = crate::platform::canonicalize_path(repo)
        .ok()
        .and_then(|canonical| canonical.to_str().map(ToString::to_string))
        .unwrap_or_else(|| repo.to_string_lossy().into_owned());
    let is_detached = branch == "HEAD";
    vec![WorktreeInfo {
        path,
        branch: if is_detached {
            None
        } else {
            Some(branch.to_string())
        },
        head: head_oid,
        is_main: true,
        is_bare: false,
        is_detached,
        prunable: false,
        outside_root: false,
    }]
}

async fn inspect_observed_repository_with_catalog(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    status: RawStatus,
    catalog: Option<&crate::submodules::WorkspaceSubmoduleCatalog>,
) -> Result<Inspection, AppError> {
    inspect_observed_repository_inner(repo, metadata, status, catalog, true).await
}

async fn inspect_observed_repository_inner(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    status: RawStatus,
    catalog: Option<&crate::submodules::WorkspaceSubmoduleCatalog>,
    include_submodules: bool,
) -> Result<Inspection, AppError> {
    let has_staged = status
        .entries
        .iter()
        .any(|entry| entry.kind == StatusKind::Tracked && entry.x != '.');
    let has_unstaged = status.entries.iter().any(|entry| {
        entry.kind == StatusKind::Conflict
            || (entry.kind == StatusKind::Tracked && entry.y != '.')
    });
    let skip_worktree_list = metadata
        .filter(|meta| !meta.is_worktree)
        .is_some_and(|meta| {
            status.head_oid.is_some() && !has_linked_worktrees_dir(&meta.common_dir)
        });

    let (staged_stats, unstaged_stats, last_fetch, worktrees, mut branch_inspection) = tokio::join!(
        async {
            if has_staged {
                read_numstat(repo, metadata, true).await
            } else {
                Ok(HashMap::new())
            }
        },
        async {
            if has_unstaged {
                read_numstat(repo, metadata, false).await
            } else {
                Ok(HashMap::new())
            }
        },
        read_last_fetch(repo, metadata),
        async {
            if skip_worktree_list {
                Ok(single_main_worktree(
                    repo,
                    &status.branch,
                    status.head_oid.clone().unwrap_or_default(),
                ))
            } else {
                worktree_list(repo, metadata).await
            }
        },
        branches::inspect_local_branches(repo, metadata, false, false),
    );
    let staged_stats = staged_stats?;
    let unstaged_stats = unstaged_stats?;

    let mut branch_refs = BranchRefs {
        main: branch_inspection
            .branches
            .iter()
            .any(|branch| branch.name == "main"),
        master: branch_inspection
            .branches
            .iter()
            .any(|branch| branch.name == "master"),
    };
    if branch_inspection.truncated && (!branch_refs.main || !branch_refs.master) {
        let extra = read_branch_refs(repo, metadata).await;
        branch_refs.main |= extra.main;
        branch_refs.master |= extra.master;
    }

    let mut warnings = Vec::new();
    let worktrees = match worktrees {
        Ok(worktrees) => worktrees,
        Err(_) => {
            warnings.push("Worktree list is unavailable".to_string());
            Vec::new()
        }
    };

    let repo_owned = repo.to_path_buf();
    let entries = status.entries;
    let computation = tokio::task::spawn_blocking(move || {
        compute_files(repo_owned, entries, staged_stats, unstaged_stats)
    })
    .await
    .map_err(|_| AppError::new("Could not inspect repository"))?;
    branches::attach_worktree_paths(&mut branch_inspection, &worktrees);

    warnings.extend(computation.warnings);
    let name = repo
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| repo.to_string_lossy().into_owned());
    let path_string = repo.to_string_lossy().into_owned();
    let is_agent_branch = status.branch.starts_with("agent/");
    let is_worktree = metadata.map_or(false, |metadata| metadata.is_worktree);
    let hygiene = RepositoryHygiene {
        uses_legacy_master: status.branch == "master"
            || (branch_refs.master && !branch_refs.main),
        behind_upstream: status.behind > 0,
        has_detached_head: status.branch == "HEAD",
        can_fast_forward: status.upstream.is_some()
            && status.behind > 0
            && status.ahead == 0
            && computation.staged == 0
            && computation.unstaged == 0
            && computation.untracked == 0
            && computation.conflicts == 0,
        has_agents_doc: has_agents_doc(repo),
    };

    let submodule_inspection = if include_submodules {
        crate::submodules::inspect_submodules(repo, metadata, catalog).await
    } else {
        crate::submodules::SubmoduleInspection::default()
    };
    let submodule_summary =
        crate::submodules::summarize_submodules(&submodule_inspection.submodules);
    let stash_count = metadata
        .map(|meta| crate::stash::count_stashes(&meta.common_dir))
        .unwrap_or(0);

    let summary = RepositorySummary {
        id: repository_id(repo),
        name,
        path: path_string,
        branch: status.branch,
        upstream: status.upstream,
        ahead: status.ahead,
        behind: status.behind,
        staged: computation.staged,
        unstaged: computation.unstaged,
        untracked: computation.untracked,
        conflicts: computation.conflicts,
        additions: computation.additions,
        deletions: computation.deletions,
        last_fetch,
        error: None,
        activity: None,
        local_modification_estimate: computation.local_modification_estimate,
        warnings,
        is_agent_branch,
        is_worktree,
        worktrees,
        hygiene,
        branches: branch_inspection.summary,
        submodule_count: submodule_summary.total,
        submodules: submodule_summary,
        stash_count,
        worktree_overlaps: Vec::new(),
    };
    Ok(Inspection {
        summary,
        files: computation.files,
        branches: branch_inspection,
        submodules: submodule_inspection,
    })
}

pub fn failed_summary(
    repo: &Path,
    message: impl Into<String>,
    is_worktree: bool,
) -> RepositorySummary {
    RepositorySummary {
        id: repository_id(repo),
        name: repo
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| repo.to_string_lossy().into_owned()),
        path: repo.to_string_lossy().into_owned(),
        branch: "unknown".to_string(),
        upstream: None,
        ahead: 0,
        behind: 0,
        staged: 0,
        unstaged: 0,
        untracked: 0,
        conflicts: 0,
        additions: 0,
        deletions: 0,
        last_fetch: None,
        error: Some(message.into()),
        activity: None,
        local_modification_estimate: None,
        warnings: Vec::new(),
        is_agent_branch: false,
        is_worktree,
        worktrees: Vec::new(),
        hygiene: RepositoryHygiene::default(),
        branches: BranchHygieneSummary::default(),
        submodule_count: 0,
        submodules: crate::contracts::SubmoduleHygieneSummary::default(),
        stash_count: 0,
        worktree_overlaps: Vec::new(),
    }
}

pub async fn repository_fingerprint(repo: &Path, metadata: Option<&GitMetadata>) -> String {
    match observe_status(repo, metadata).await {
        Ok(observation) => observation.fingerprint,
        Err(error) => format!("unavailable:{}", error.message()),
    }
}

#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub(crate) struct StatusObservation {
    pub status: RawStatus,
    /// Freshness fingerprint: local worktree state plus branch refs and agent docs.
    pub fingerprint: String,
    /// Activity fingerprint: local worktree state only, so metadata changes never rewrite
    /// real local activity timestamps.
    pub activity_fingerprint: String,
}

fn push_fingerprint_stat(parts: &mut Vec<String>, label: &str, path: &Path) {
    match fs::symlink_metadata(path) {
        Ok(info) => {
            let mtime = info
                .modified()
                .ok()
                .and_then(system_time_millis)
                .unwrap_or(0);
            parts.push(format!(
                "{label}:{}:{mtime}:{}",
                info.file_type().is_file(),
                info.len()
            ));
        }
        Err(_) => parts.push(format!("{label}:missing")),
    }
}

/// One preflight and one Git status read serve the activity fingerprint, the freshness
/// fingerprint and the inspection.
pub(crate) async fn observe_status(
    repo: &Path,
    metadata: Option<&GitMetadata>,
) -> Result<StatusObservation, AppError> {
    let output = status_output(repo, metadata).await?;
    let status = parse_status(&output);
    let mut parts = vec![output];
    for entry in &status.entries {
        if !is_safe_relative_path(&entry.path) {
            parts.push(format!("{}:missing", entry.path));
            continue;
        }
        match fs::symlink_metadata(repo.join(&entry.path)) {
            Ok(metadata) => {
                let mtime = metadata
                    .modified()
                    .ok()
                    .and_then(system_time_millis)
                    .unwrap_or(0);
                parts.push(format!("{}:{}:{}", entry.path, mtime, metadata.len()));
            }
            Err(_) => parts.push(format!("{}:missing", entry.path)),
        }
    }

    let discovered_common;
    let common_dir = if let Some(metadata) = metadata {
        Some(metadata.common_dir.as_path())
    } else {
        discovered_common = git_or_throw(
            repo,
            metadata,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            GIT_TIMEOUT,
            CONFIG_MAX_BYTES,
        )
        .await
        .ok();
        discovered_common
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(Path::new)
    };
    if let Some(common_dir) = common_dir {
        match fs::metadata(common_dir.join("FETCH_HEAD")) {
            Ok(metadata) => {
                let mtime = metadata
                    .modified()
                    .ok()
                    .and_then(system_time_millis)
                    .unwrap_or(0);
                parts.push(format!("FETCH_HEAD:{mtime}:{}", metadata.len()));
            }
            Err(_) => parts.push("FETCH_HEAD:missing".to_string()),
        }
    }

    // Exclude `.git/index` mtime/size from `activity_fingerprint`: `status --porcelain=v2` already
    // records every staged/unstaged entry and index blob OID, whereas an external `git status`
    // refreshing `.git/index` stat-cache on a clean repository must not register as new activity.
    // Any change to the inputs hashed here MUST increment `crate::activity::FINGERPRINT_VERSION`.
    let activity_fingerprint = hex(&Sha256::digest(parts.join("\n").as_bytes()));
    if let Some(common_dir) = common_dir {
        for relative in [
            "index",
            "refs/heads",
            "refs/heads/main",
            "refs/heads/master",
            "refs/stash",
            "logs/refs/stash",
            "packed-refs",
        ] {
            push_fingerprint_stat(&mut parts, relative, &common_dir.join(relative));
        }
    }
    for name in ["AGENTS.md", "CLAUDE.md"] {
        push_fingerprint_stat(&mut parts, name, &repo.join(name));
    }
    let fingerprint = hex(&Sha256::digest(parts.join("\n").as_bytes()));
    Ok(StatusObservation {
        status,
        fingerprint,
        activity_fingerprint,
    })
}

pub async fn resolve_repository_path(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    relative_path: &str,
) -> Result<String, AppError> {
    if relative_path.is_empty() || relative_path.len() > 4_096 {
        return Err(AppError::new("Diff path is invalid"));
    }
    if relative_path
        .chars()
        .any(|value| value == '\0' || value == '\r' || value == '\n')
    {
        return Err(AppError::new("Diff path contains forbidden characters"));
    }
    if relative_path.starts_with(':') {
        return Err(AppError::new(
            "Paths containing pathspec magic are not allowed",
        ));
    }
    let bytes = relative_path.as_bytes();
    if Path::new(relative_path).is_absolute()
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    {
        return Err(AppError::new(
            "Diff path must be relative to the repository",
        ));
    }

    let mut segments = Vec::new();
    for segment in relative_path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(AppError::new("Diff path escapes the repository"));
        }
        if segment.eq_ignore_ascii_case(".git") {
            return Err(AppError::new("Diff path may not reference Git metadata"));
        }
        if segment.chars().any(char::is_control) {
            return Err(AppError::new("Diff path contains control characters"));
        }
        segments.push(segment);
    }
    let normalized = segments.join("/");

    let mut current = repo.to_path_buf();
    for segment in &segments {
        current.push(segment);
        let info = match fs::symlink_metadata(&current) {
            Ok(info) => info,
            Err(_) => return Ok(normalized),
        };
        if !info.file_type().is_symlink() {
            continue;
        }
        let target = match crate::platform::canonicalize_path(&current) {
            Ok(target) => target,
            Err(_) => return Ok(normalized),
        };
        if target != repo && !crate::metadata::is_contained(repo, &target) {
            return Err(AppError::new("Diff path resolves outside the repository"));
        }
        if metadata.is_some_and(|metadata| {
            [&metadata.git_dir, &metadata.common_dir]
                .into_iter()
                .any(|directory| crate::platform::path_is_within(directory.as_path(), &target))
        }) {
            return Err(AppError::new("Diff path resolves into Git metadata"));
        }
        current = target;
    }
    Ok(normalized)
}

fn valid_ref_char(value: char) -> bool {
    !value.is_whitespace()
        && !value.is_control()
        && !matches!(value, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
}

pub fn validate_ref_syntax(reference: &str) -> Result<(), AppError> {
    if reference.is_empty() || reference.len() > 255 {
        return Err(AppError::new("Git ref is invalid"));
    }
    if reference != reference.trim()
        || reference.starts_with('-')
        || reference == "@"
        || reference.contains("..")
        || reference.contains("@{")
        || reference.contains("//")
        || reference.starts_with('/')
        || reference.ends_with('/')
        || reference.ends_with('.')
        || reference.ends_with(".lock")
        || !reference.chars().all(valid_ref_char)
    {
        return Err(AppError::new("Git ref is invalid"));
    }
    if reference.split('/').any(|segment| {
        segment.is_empty()
            || segment.starts_with('.')
            || segment.ends_with('.')
            || segment.ends_with(".lock")
            || segment == "@"
    }) {
        return Err(AppError::new("Git ref is invalid"));
    }
    Ok(())
}

pub(crate) fn is_oid(value: &str) -> bool {
    (40..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

pub async fn resolve_commit_ref(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    reference: &str,
) -> Result<String, AppError> {
    validate_ref_syntax(reference)?;
    let resolved = run_git(
        repo,
        metadata,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            reference,
        ],
        GIT_TIMEOUT,
        64 * 1024,
    )
    .await
    .map_err(|_| AppError::new("Git command could not be started"))?;
    let oid = resolved.stdout.trim();
    if resolved.code != Some(0) || !is_oid(oid) {
        return Err(AppError::new("Unknown Git ref"));
    }

    let commit_ref = format!("{oid}^{{commit}}");
    let commit = run_git(
        repo,
        metadata,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &commit_ref,
        ],
        GIT_TIMEOUT,
        64 * 1024,
    )
    .await
    .map_err(|_| AppError::new("Git command could not be started"))?;
    let commit_oid = commit.stdout.trim();
    if commit.code != Some(0) || !is_oid(commit_oid) {
        return Err(AppError::new("Git ref does not point to a commit"));
    }
    Ok(commit_oid.to_string())
}

pub(crate) async fn ensure_head_commit(
    repo: &Path,
    metadata: Option<&GitMetadata>,
) -> Result<String, AppError> {
    let result = run_git(
        repo,
        metadata,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            "HEAD^{commit}",
        ],
        GIT_TIMEOUT,
        64 * 1024,
    )
    .await
    .map_err(|_| AppError::new("Git command could not be started"))?;
    let oid = result.stdout.trim();
    if result.code != Some(0) || !is_oid(oid) {
        return Err(AppError::new("Repository has no commits yet"));
    }
    Ok(oid.to_string())
}

pub async fn repository_refs(
    repo: &Path,
    metadata: Option<&GitMetadata>,
) -> Result<(Vec<String>, bool), AppError> {
    let output = git_or_throw(
        repo,
        metadata,
        &[
            "for-each-ref",
            "--count=201",
            "--format=%(refname:short)",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
        GIT_TIMEOUT,
        CONFIG_MAX_BYTES,
    )
    .await?;
    let mut refs: Vec<String> = output
        .lines()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
        .collect();
    refs.sort();
    refs.dedup();
    let truncated = refs.len() > MAX_REFS;
    if truncated {
        refs.truncate(MAX_REFS);
    }
    Ok((refs, truncated))
}

fn config_records_are_safe(output: &str) -> bool {
    for record in output.split('\0') {
        if record.is_empty() {
            continue;
        }
        let (key, value) = match record.split_once('\n') {
            Some((key, value)) => (key, value.trim()),
            None => (record, ""),
        };
        let key = key.to_ascii_lowercase();
        if key == "include.path" || (key.starts_with("includeif.") && key.ends_with(".path")) {
            return false;
        }
        if value.is_empty() {
            continue;
        }
        let executable_filter = key.starts_with("filter.")
            && (key.ends_with(".clean") || key.ends_with(".smudge") || key.ends_with(".process"));
        let external_diff = (key.starts_with("diff.")
            && (key.ends_with(".command") || key.ends_with(".textconv")))
            || key == "diff.external";
        if executable_filter || external_diff {
            return false;
        }
    }
    true
}

/// Validates the explicit file's containment and size before Git parses it with includes disabled.
fn validate_config_file(path: &Path, boundary: &Path) -> Result<Option<PathBuf>, AppError> {
    let info = match fs::symlink_metadata(path) {
        Ok(info) => info,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(AppError::new("Could not read repository configuration")),
    };
    if !info.is_file() && !info.file_type().is_symlink() {
        return Err(AppError::new(
            "Repository configuration is not a regular file",
        ));
    }
    let canonical = crate::platform::canonicalize_path(path)
        .map_err(|_| AppError::new("Could not read repository configuration"))?;
    if !crate::metadata::is_contained(boundary, &canonical) {
        return Err(AppError::new(
            "Repository configuration resolves outside the Git directory",
        ));
    }
    let metadata = fs::metadata(&canonical)
        .map_err(|_| AppError::new("Could not read repository configuration"))?;
    if !metadata.is_file() || metadata.len() > MAX_CONFIG_FILE_BYTES {
        return Err(AppError::new(
            "Repository configuration exceeds the inspection limit",
        ));
    }
    Ok(Some(canonical))
}

/// Fail-closed pure-Rust pre-screen for ordinary repository config files. Returns `true` only when
/// the file is plain UTF-8 with no BOM, no line continuations, well-formed section headers, and no
/// `[include]`, `[includeif]`, `[filter]`, or `[diff]` section; anything else falls back to
/// `git config --file --no-includes --null --list`.
fn config_bytes_definitely_safe(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) || bytes.contains(&0) {
        return false;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut in_section = false;
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim_end().ends_with('\\') {
            return false;
        }
        let trimmed = line.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('[') {
            let Some((header, after)) = rest.split_once(']') else {
                return false;
            };
            if header.contains('[') {
                return false;
            }
            let trailing = after.trim_start_matches([' ', '\t']);
            if !trailing.is_empty() && !trailing.starts_with('#') && !trailing.starts_with(';') {
                return false;
            }
            let section_end = header
                .find(|character: char| {
                    character.is_ascii_whitespace() || character == '"' || character == '.'
                })
                .unwrap_or(header.len());
            let section = &header[..section_end];
            if section.is_empty()
                || !section
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            {
                return false;
            }
            if section.eq_ignore_ascii_case("include")
                || section.eq_ignore_ascii_case("includeif")
                || section.eq_ignore_ascii_case("filter")
                || section.eq_ignore_ascii_case("diff")
            {
                return false;
            }
            in_section = true;
            continue;
        }
        if !in_section {
            return false;
        }
        let key = trimmed
            .split_once('=')
            .map_or(trimmed, |(left, _)| left)
            .trim_end_matches([' ', '\t']);
        if key.is_empty()
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return false;
        }
    }
    true
}

fn config_file_fast_safe(file: &Path) -> bool {
    use std::io::Read;

    let Ok(handle) = fs::File::open(file) else {
        return false;
    };
    let mut bytes = Vec::new();
    if handle
        .take(MAX_CONFIG_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return false;
    }
    if bytes.len() as u64 > MAX_CONFIG_FILE_BYTES {
        return false;
    }
    config_bytes_definitely_safe(&bytes)
}

pub async fn repository_config_is_safe(metadata: &GitMetadata) -> Result<bool, AppError> {
    let local_path = metadata.common_dir.join("config");
    if let Some(file) = validate_config_file(&local_path, &metadata.common_dir)? {
        if !config_file_fast_safe(&file) {
            let output = run_config_file(&file)
                .await
                .map_err(|_| AppError::new("Git command could not be started"))?;
            if output.timed_out {
                return Err(AppError::new(
                    "Repository configuration read timed out",
                ));
            }
            if output.overflow {
                return Err(AppError::new(
                    "Repository configuration exceeds the inspection limit",
                ));
            }
            if output.code != Some(0) {
                return Err(AppError::new("Could not read repository configuration"));
            }
            if !config_records_are_safe(&output.stdout) {
                return Ok(false);
            }
        }
    }

    // Worktree config only counts when present; a read/parse/command failure is fail-closed.
    let worktree_path = metadata.git_dir.join("config.worktree");
    if let Some(file) = validate_config_file(&worktree_path, &metadata.git_dir)? {
        if !config_file_fast_safe(&file) {
            let output = run_config_file(&file)
                .await
                .map_err(|_| AppError::new("Git command could not be started"))?;
            if output.timed_out {
                return Err(AppError::new("Worktree configuration read timed out"));
            }
            if output.overflow {
                return Err(AppError::new(
                    "Repository configuration exceeds the inspection limit",
                ));
            }
            if output.code != Some(0) {
                return Err(AppError::new("Could not read worktree configuration"));
            }
            if !config_records_are_safe(&output.stdout) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Guards every Git read of a repository: a missing binding or a configuration that enables
/// includes or external commands fails closed before any command runs.
pub(crate) async fn ensure_config_safe(metadata: Option<&GitMetadata>) -> Result<(), AppError> {
    let metadata = metadata.ok_or_else(|| AppError::new("Repository metadata is unavailable"))?;
    match repository_config_is_safe(metadata).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(AppError::new(
            "Repository Git configuration contains includes or enables external commands",
        )),
        Err(_) => Err(AppError::new("Could not read repository configuration")),
    }
}

pub struct DiffRequest {
    pub mode: DiffMode,
    pub path: Option<String>,
    pub reference: Option<String>,
}

pub(crate) fn is_binary_patch(patch: &str) -> bool {
    patch.contains("GIT binary patch")
        || patch
            .lines()
            .any(|line| line.starts_with("Binary files ") && line.ends_with(" differ"))
}

pub(crate) async fn diff_result_from(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    args: &[&str],
    allow_exit_one: bool,
) -> Result<DiffResult, AppError> {
    let output = run_git(repo, metadata, args, DIFF_TIMEOUT, DIFF_MAX_BYTES)
        .await
        .map_err(|_| AppError::new("Git command could not be started"))?;
    let interrupted = output.overflow || output.timed_out;
    let allowed = if allow_exit_one {
        output.code == Some(0) || output.code == Some(1)
    } else {
        output.code == Some(0)
    };
    if !allowed && !interrupted {
        return Err(AppError::new("Could not read Git diff"));
    }
    Ok(DiffResult {
        binary: is_binary_patch(&output.stdout),
        patch: output.stdout,
        truncated: interrupted,
    })
}

/// Checks whether any unmerged (conflicted) index entries exist for `relative_path` (or across the
/// whole index when `None`) without scanning the working tree.
pub(crate) async fn has_unmerged_entries(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    relative_path: Option<&str>,
) -> Result<bool, AppError> {
    let mut args = vec!["ls-files", "--unmerged", "-z"];
    if let Some(relative) = relative_path {
        args.push("--");
        args.push(relative);
    }
    let output = run_git(repo, metadata, &args, GIT_TIMEOUT, STATUS_MAX_BYTES)
        .await
        .map_err(|_| AppError::new("Git command could not be started"))?;
    if output.timed_out {
        return Err(AppError::new("Git status timed out"));
    }
    if output.overflow {
        return Err(AppError::new(
            "Git status output exceeds the inspection limit",
        ));
    }
    if output.code != Some(0) {
        return Err(AppError::new("Could not read Git status"));
    }
    Ok(!output.stdout.is_empty())
}

/// Returns true when any ancestor directory of `relative` inside `repo` contains a `.git` marker,
/// mirroring `git status --ignore-submodules=all` which never reports files inside nested repos.
fn has_nested_git_ancestor(repo: &Path, relative: &str) -> bool {
    let mut cursor = repo.to_path_buf();
    let segments: Vec<&str> = relative.split('/').collect();
    if segments.len() <= 1 {
        return false;
    }
    for segment in &segments[..segments.len() - 1] {
        cursor.push(segment);
        if fs::symlink_metadata(cursor.join(".git")).is_ok() {
            return true;
        }
    }
    false
}

/// Checks whether a single resolved relative path is an untracked, non-ignored file without
/// walking unrelated directories in the repository.
async fn is_untracked_file(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    relative: &str,
) -> Result<bool, AppError> {
    if has_nested_git_ancestor(repo, relative) {
        return Ok(false);
    }
    let output = run_git(
        repo,
        metadata,
        &["ls-files", "--others", "--exclude-standard", "-z", "--", relative],
        GIT_TIMEOUT,
        STATUS_MAX_BYTES,
    )
    .await
    .map_err(|_| AppError::new("Git command could not be started"))?;
    if output.timed_out {
        return Err(AppError::new("Git status timed out"));
    }
    if output.overflow {
        return Err(AppError::new(
            "Git status output exceeds the inspection limit",
        ));
    }
    if output.code != Some(0) {
        return Err(AppError::new("Could not read Git status"));
    }
    Ok(output.stdout.split('\0').any(|entry| entry == relative))
}

pub async fn repository_diff(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    request: DiffRequest,
) -> Result<DiffResult, AppError> {
    let relative_path = match request.path.as_deref() {
        Some(value) => Some(resolve_repository_path(repo, metadata, value).await?),
        None => None,
    };

    if request.mode == DiffMode::Untracked {
        let Some(relative) = relative_path.as_deref() else {
            return Err(AppError::new("Untracked diff requires a path"));
        };
        if !is_untracked_file(repo, metadata, relative).await? {
            return Err(AppError::new(
                "Path is not an untracked file in this repository",
            ));
        }
        let file_metadata = match fs::symlink_metadata(repo.join(relative)) {
            Ok(metadata) => metadata,
            Err(_) => return Err(AppError::new("Untracked file no longer exists")),
        };
        if !file_metadata.is_file() && !file_metadata.file_type().is_symlink() {
            return Err(AppError::new("Untracked path is not a regular file"));
        }
        let path_arg = format!("./{relative}");
        return diff_result_from(
            repo,
            metadata,
            &[
                "diff",
                "--no-index",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "/dev/null",
                &path_arg,
            ],
            true,
        )
        .await;
    }

    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--patch",
        "--ignore-submodules=all",
    ];
    if request.mode == DiffMode::Staged {
        args.push("--cached");
    }

    if request.mode == DiffMode::Unstaged
        && has_unmerged_entries(repo, metadata, relative_path.as_deref()).await?
    {
        // A two-way diff against our side instead of an unparsable combined diff.
        args.push("--ours");
    }

    let compare_target = if request.mode == DiffMode::Compare {
        let reference = request
            .reference
            .as_deref()
            .ok_or_else(|| AppError::new("Compare diff requires a ref"))?;
        let target = resolve_commit_ref(repo, metadata, reference).await?;
        ensure_head_commit(repo, metadata).await?;
        Some(target)
    } else {
        None
    };

    let compare_arg = compare_target.map(|target| format!("{target}...HEAD"));
    let mut owned_args: Vec<String> = args.iter().map(|value| (*value).to_string()).collect();
    if let Some(compare_arg) = compare_arg.as_deref() {
        owned_args.push(compare_arg.to_string());
    }
    if let Some(relative) = relative_path.as_deref() {
        owned_args.push("--".to_string());
        owned_args.push(relative.to_string());
    }
    let arg_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();
    diff_result_from(repo, metadata, &arg_refs, false).await
}

pub(crate) fn sanitize_commit_field(value: &str, max_chars: usize) -> String {
    let cleaned: String = value
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    let mut chars = trimmed.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

pub fn parse_commit_log(output: &str) -> Vec<CommitInfo> {
    let mut commits = Vec::new();
    for record in output.split('\0') {
        if record.is_empty() {
            continue;
        }
        let mut fields = record.splitn(5, '\x1f');
        let Some(hash) = fields.next().map(str::trim) else {
            continue;
        };
        let Some(short_hash) = fields.next().map(str::trim) else {
            continue;
        };
        let Some(subject) = fields.next() else {
            continue;
        };
        let Some(author) = fields.next() else {
            continue;
        };
        let Some(authored_at) = fields.next().map(str::trim) else {
            continue;
        };
        if !is_oid(hash) || short_hash.is_empty() {
            continue;
        }
        commits.push(CommitInfo {
            hash: hash.to_string(),
            short_hash: short_hash.to_string(),
            subject: sanitize_commit_field(subject, MAX_COMMIT_SUBJECT_CHARS),
            author: sanitize_commit_field(author, MAX_COMMIT_AUTHOR_CHARS),
            authored_at: authored_at.to_string(),
        });
    }
    commits
}

async fn read_commit_log(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    rev_range: &str,
    limit: usize,
) -> Result<(Vec<CommitInfo>, bool), AppError> {
    let max_count = format!("--max-count={}", limit.saturating_add(1));
    let output = run_git(
        repo,
        metadata,
        &[
            "log",
            "--no-decorate",
            &max_count,
            "-z",
            "--format=%H%x1f%h%x1f%s%x1f%an%x1f%aI",
            "--end-of-options",
            rev_range,
        ],
        GIT_TIMEOUT,
        COMMIT_LOG_MAX_BYTES,
    )
    .await
    .map_err(|_| AppError::new("Git command could not be started"))?;
    if output.timed_out || output.overflow || output.code != Some(0) {
        return Err(AppError::new(git_failure(&output)));
    }
    let mut commits = parse_commit_log(&output.stdout);
    let truncated = commits.len() > limit;
    if truncated {
        commits.truncate(limit);
    }
    Ok((commits, truncated))
}

pub async fn repository_commits(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    upstream: Option<&str>,
    ahead: i64,
    behind: i64,
) -> (RepositoryCommits, Vec<String>) {
    let Ok(head_oid) = ensure_head_commit(repo, metadata).await else {
        return (RepositoryCommits::default(), Vec::new());
    };
    let upstream_oid = if ahead > 0 || behind > 0 {
        match upstream {
            Some(reference) => resolve_commit_ref(repo, metadata, reference).await.ok(),
            None => None,
        }
    } else {
        None
    };

    let ahead_range = (ahead > 0)
        .then(|| upstream_oid.as_deref().map(|up| format!("{up}..{head_oid}")))
        .flatten();
    let behind_range = (behind > 0)
        .then(|| upstream_oid.as_deref().map(|up| format!("{head_oid}..{up}")))
        .flatten();

    let (recent_res, ahead_res, behind_res) = tokio::join!(
        read_commit_log(repo, metadata, &head_oid, MAX_PREVIEW_COMMITS),
        async {
            match ahead_range.as_deref() {
                Some(range) => Some(read_commit_log(repo, metadata, range, MAX_PREVIEW_COMMITS).await),
                None => None,
            }
        },
        async {
            match behind_range.as_deref() {
                Some(range) => Some(read_commit_log(repo, metadata, range, MAX_PREVIEW_COMMITS).await),
                None => None,
            }
        },
    );

    let mut warnings = Vec::new();
    let mut warn_once = || {
        let message = "Commit preview is unavailable or exceeded read limits".to_string();
        if !warnings.contains(&message) {
            warnings.push(message);
        }
    };

    let recent = match recent_res {
        Ok((commits, _)) => commits,
        Err(_) => {
            warn_once();
            Vec::new()
        }
    };
    let (ahead_commits, ahead_truncated) = match ahead_res {
        Some(Ok(result)) => result,
        Some(Err(_)) => {
            warn_once();
            (Vec::new(), false)
        }
        None => (Vec::new(), false),
    };
    let (behind_commits, behind_truncated) = match behind_res {
        Some(Ok(result)) => result,
        Some(Err(_)) => {
            warn_once();
            (Vec::new(), false)
        }
        None => (Vec::new(), false),
    };

    (
        RepositoryCommits {
            recent,
            ahead: ahead_commits,
            behind: behind_commits,
            ahead_truncated,
            behind_truncated,
        },
        warnings,
    )
}

/// Shared read-only detail assembly from an already inspected repository. The GUI keeps its own
/// observation and activity reinjection around it, while the headless query path never writes
/// `activity.json`.
pub(crate) async fn assemble_repository_detail(
    inspection: Inspection,
    repo: &Path,
    metadata: Option<&GitMetadata>,
    workspace_repos: &[crate::submodules::WorkspaceRepoRef],
) -> Result<RepositoryDetail, AppError> {
    let mut summary = inspection.summary;
    let upstream = summary.upstream.clone();
    let ahead = summary.ahead;
    let behind = summary.behind;
    let catalog = if crate::submodules::count_submodules(repo) > 0 {
        metadata.and_then(|meta| {
            crate::submodules::WorkspaceSubmoduleCatalog::new(
                workspace_repos,
                meta.workspace_root.clone(),
            )
            .map(Arc::new)
        })
    } else {
        None
    };

    let repo_for_meta = repo.to_path_buf();
    let common_dir_for_stash = metadata.map(|meta| meta.common_dir.clone());
    let (refs_result, (commits, commit_warnings), submodule_inspection, meta_extra) = tokio::join!(
        repository_refs(repo, metadata),
        repository_commits(repo, metadata, upstream.as_deref(), ahead, behind),
        crate::submodules::inspect_submodules(repo, metadata, catalog.as_deref()),
        async move {
            tokio::task::spawn_blocking(move || {
                let stack = crate::project_stack::inspect_project_stack(&repo_for_meta);
                let stash_inspection = common_dir_for_stash
                    .as_deref()
                    .map(crate::stash::inspect_stashes)
                    .unwrap_or_default();
                (stack, stash_inspection)
            })
            .await
            .unwrap_or_else(|_| (None, crate::stash::StashInspection::default()))
        },
    );
    let (project_stack, stash_inspection) = meta_extra;
    let (refs, truncated) = refs_result?;
    if truncated {
        summary
            .warnings
            .push(format!("Refs are limited to the first {} entries", refs.len()));
    }
    for warning in commit_warnings {
        if !summary.warnings.contains(&warning) {
            summary.warnings.push(warning);
        }
    }
    let branch_inspection = inspection.branches;
    if branch_inspection.truncated {
        summary.warnings.push(format!(
            "Local branches are limited to the first {} entries",
            branch_inspection.branches.len()
        ));
    }
    if submodule_inspection.truncated {
        summary.warnings.push(format!(
            "Submodules are limited to the first {} entries",
            submodule_inspection.submodules.len()
        ));
    }
    summary.submodule_count = submodule_inspection.submodules.len();
    summary.submodules = crate::submodules::summarize_submodules(&submodule_inspection.submodules);
    if stash_inspection.truncated {
        summary.warnings.push(format!(
            "Stashes are limited to the first {} entries",
            stash_inspection.stashes.len()
        ));
    }
    if summary.stash_count == 0 && !stash_inspection.stashes.is_empty() {
        summary.stash_count = stash_inspection.stashes.len();
    }
    Ok(RepositoryDetail {
        repository: summary,
        files: inspection.files,
        refs,
        commits,
        branches: branch_inspection.branches,
        branches_base_ref: branch_inspection.base_ref,
        branches_truncated: branch_inspection.truncated,
        submodules: submodule_inspection.submodules,
        submodules_truncated: submodule_inspection.truncated,
        stack: project_stack,
        stashes: stash_inspection.stashes,
        stashes_truncated: stash_inspection.truncated,
    })
}

/// Headless detail read. The binding is mandatory so this entry point can never skip the
/// configuration preflight; `inspect_repository` reads status once without computing the two
/// freshness fingerprints the GUI needs.
pub async fn repository_detail(
    repo: &Path,
    metadata: &GitMetadata,
) -> Result<RepositoryDetail, AppError> {
    repository_detail_with_workspace(repo, metadata, &[]).await
}

pub async fn repository_detail_with_workspace(
    repo: &Path,
    metadata: &GitMetadata,
    workspace_repos: &[crate::submodules::WorkspaceRepoRef],
) -> Result<RepositoryDetail, AppError> {
    ensure_config_safe(Some(metadata)).await?;
    let status = read_status(repo, Some(metadata)).await?;
    let inspection =
        inspect_observed_repository_without_submodules(repo, Some(metadata), status).await?;
    assemble_repository_detail(inspection, repo, Some(metadata), workspace_repos).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_fast_path_accepts_plain_configs_and_falls_back_on_sensitive_or_ambiguous_syntax() {
        let plain = b"[core]\n\trepositoryformatversion = 0\n\tfilemode = false\n[remote \"origin\"]\n\turl = https://example.com/org/repo.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n[branch \"main\"]\n\tremote = origin\n\tmerge = refs/heads/main\n[submodule \"libs/core\"]\n\turl = ../shared-core.git\n";
        assert!(config_bytes_definitely_safe(plain));

        for fallback in [
            b"\xEF\xBB\xBF[core]\n\tbare = false\n".as_slice(),
            b"[include]\n\tpath = extra.conf\n".as_slice(),
            b"[includeIf \"gitdir:/tmp/\"]\n\tpath = extra.conf\n".as_slice(),
            b"[filter \"lfs\"]\n\tclean = git-lfs clean\n".as_slice(),
            b"[diff \"bin\"]\n\ttextconv = strings\n".as_slice(),
            b"[core] bare = false\n".as_slice(),
            b"[core]\n\tcomment = line \\\n\tcontinued\n".as_slice(),
            b"bare = false\n".as_slice(),
            b"[core]\n\tbare = false\0".as_slice(),
        ] {
            assert!(
                !config_bytes_definitely_safe(fallback),
                "expected fallback for {:?}",
                String::from_utf8_lossy(fallback)
            );
        }
    }

    #[test]
    fn parse_status_captures_valid_head_oid_and_ignores_initial() {
        let born = parse_status(
            "# branch.oid 0123456789abcdef0123456789abcdef01234567\0# branch.head main\0",
        );
        assert_eq!(
            born.head_oid.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(born.branch, "main");

        let unborn = parse_status("# branch.oid (initial)\0# branch.head main\0");
        assert_eq!(unborn.head_oid, None);
    }

    #[test]
    fn working_tree_defaults_allowlist_and_precedence() {
        let mut defaults = WorkingTreeConfigDefaults::default();
        parse_working_tree_defaults(
            "core.autocrlf\ntrue\0core.eol\nCRLF\0core.longpaths\nyes\0core.hooksPath\n/tmp/evil\0diff.external\n/tmp/evil\0",
            &mut defaults,
        );
        assert_eq!(defaults.autocrlf, Some("true"));
        assert_eq!(defaults.eol, Some("crlf"));
        assert_eq!(defaults.longpaths, Some("true"));

        // Global overrides system; invalid values are ignored; empty boolean is false; bare key is true.
        parse_working_tree_defaults(
            "core.autocrlf\ninput\0core.eol\n$(evil)\0core.longpaths\n\0",
            &mut defaults,
        );
        assert_eq!(defaults.autocrlf, Some("input"));
        assert_eq!(defaults.eol, Some("crlf"));
        assert_eq!(defaults.longpaths, Some("false"));

        parse_working_tree_defaults("core.autocrlf\0core.longpaths\0", &mut defaults);
        assert_eq!(defaults.autocrlf, Some("true"));
        assert_eq!(defaults.longpaths, Some("true"));

        let fallback = defaults.fallback_args(LocalCoreOverrides {
            autocrlf: true,
            eol: false,
            longpaths: false,
        });
        assert_eq!(
            fallback,
            vec!["-c", "core.eol=crlf", "-c", "core.longpaths=true"]
        );
    }

    #[test]
    fn plain_config_core_key_detection_and_fallbacks() {
        let plain = b"[core]\n\tfilemode = false\n\tautocrlf = false # comment\n[core \"sub\"]\n\teol = lf\n[CORE]\n\tlongpaths\n";
        let overrides = parse_plain_config_core_keys(plain).expect("plain config");
        assert!(overrides.autocrlf);
        assert!(!overrides.eol);
        assert!(overrides.longpaths);

        for fallback in [
            b"\xEF\xBB\xBF[core]\n\tautocrlf = false\n".as_slice(),
            b"[core] autocrlf = false\n".as_slice(),
            b"[core]\n\tautocrlf = \\\n\tfalse\n".as_slice(),
        ] {
            assert!(
                parse_plain_config_core_keys(fallback).is_none(),
                "expected fallback for {:?}",
                String::from_utf8_lossy(fallback)
            );
        }
    }

    #[tokio::test]
    async fn host_working_tree_defaults_reads_system_and_global_without_includes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let included = dir.path().join("included.gitconfig");
        let system = dir.path().join("system.gitconfig");
        let global = dir.path().join("global.gitconfig");
        fs::write(&included, "[core]\n\tautocrlf = false\n\teol = crlf\n").unwrap();
        fs::write(
            &system,
            "[core]\n\tautocrlf = true\n\tlongpaths = true\n\teol = native\n\thooksPath = /tmp/evil\n",
        )
        .unwrap();
        fs::write(
            &global,
            format!(
                "[include]\n\tpath = {}\n[core]\n\teol = lf\n[diff]\n\texternal = /tmp/evil\n",
                included.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();

        let defaults = read_host_working_tree_defaults(&[
            (
                "GIT_CONFIG_SYSTEM".to_string(),
                system.to_string_lossy().into_owned(),
            ),
            (
                "GIT_CONFIG_GLOBAL".to_string(),
                global.to_string_lossy().into_owned(),
            ),
            ("GIT_CONFIG_NOSYSTEM".to_string(), "0".to_string()),
        ])
        .await;

        assert_eq!(defaults.autocrlf, Some("true"));
        assert_eq!(defaults.eol, Some("lf"));
        assert_eq!(defaults.longpaths, Some("true"));
    }

    #[tokio::test]
    async fn crlf_working_tree_respects_host_autocrlf_and_local_override() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = crate::platform::canonicalize_path(dir.path()).expect("canonical root");
        let repo = root.join("crlf-repo");
        fs::create_dir_all(&repo).unwrap();

        let run_setup_git = |args: &[&str]| {
            let status = std::process::Command::new(git_binary())
                .args(args)
                .current_dir(&repo)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_SYSTEM", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .status()
                .expect("spawn git");
            assert!(status.success(), "git {:?} failed", args);
        };

        run_setup_git(&["init", "-q", "-b", "main"]);
        run_setup_git(&["config", "user.name", "Test User"]);
        run_setup_git(&["config", "user.email", "test@example.com"]);
        run_setup_git(&["config", "commit.gpgSign", "false"]);
        fs::write(repo.join("tracked.txt"), "line1\nline2\nline3\n").unwrap();
        run_setup_git(&["add", "tracked.txt"]);
        run_setup_git(&["commit", "-q", "-m", "initial"]);

        // Simulate a Windows checkout under `core.autocrlf=true` (LF in index, CRLF on disk),
        // then advance mtime so `.git/index` stat-cache cannot short-circuit content comparison.
        let tracked_path = repo.join("tracked.txt");
        fs::remove_file(&tracked_path).unwrap();
        run_setup_git(&["-c", "core.autocrlf=true", "checkout", "--", "tracked.txt"]);
        assert_eq!(fs::read(&tracked_path).unwrap(), b"line1\r\nline2\r\nline3\r\n");
        let future = std::time::SystemTime::now() + Duration::from_secs(60);
        fs::OpenOptions::new()
            .write(true)
            .open(&tracked_path)
            .unwrap()
            .set_modified(future)
            .unwrap();

        let metadata = crate::metadata::validate_repository_metadata(&repo, &root)
            .expect("repository metadata");

        let host_true = WorkingTreeConfigDefaults {
            autocrlf: Some("true"),
            eol: None,
            longpaths: None,
        };
        let status_clean = run_git_with_defaults(
            &repo,
            Some(&metadata),
            &["status", "--porcelain=v2", "-z", "--untracked-files=normal"],
            GIT_TIMEOUT,
            STATUS_MAX_BYTES,
            host_true,
        )
        .await
        .unwrap();
        assert_eq!(status_clean.code, Some(0));
        assert!(parse_status(&status_clean.stdout).entries.is_empty());

        // Local `.git/config` `core.autocrlf = false` must override the host default `true`.
        run_setup_git(&["config", "core.autocrlf", "false"]);
        let numstat_local_false = run_git_with_defaults(
            &repo,
            Some(&metadata),
            &["diff", "--no-ext-diff", "--no-textconv", "--numstat", "-z"],
            GIT_TIMEOUT,
            NUMSTAT_MAX_BYTES,
            host_true,
        )
        .await
        .unwrap();
        assert_eq!(numstat_local_false.code, Some(0));
        let stats = parse_numstat(&numstat_local_false.stdout);
        let tracked = stats.get("tracked.txt").expect("CRLF diff reported");
        assert_eq!((tracked.additions, tracked.deletions), (3, 3));

        // Local `.git/config` `core.autocrlf = true` must work even with empty host defaults.
        run_setup_git(&["config", "core.autocrlf", "true"]);
        let status_local_true = run_git_with_defaults(
            &repo,
            Some(&metadata),
            &["status", "--porcelain=v2", "-z", "--untracked-files=normal"],
            GIT_TIMEOUT,
            STATUS_MAX_BYTES,
            WorkingTreeConfigDefaults::default(),
        )
        .await
        .unwrap();
        assert_eq!(status_local_true.code, Some(0));
        assert!(parse_status(&status_local_true.stdout).entries.is_empty());

        // Worktree config (`config.worktree`) must also win over host defaults.
        run_setup_git(&["config", "--unset", "core.autocrlf"]);
        run_setup_git(&["config", "extensions.worktreeConfig", "true"]);
        run_setup_git(&["config", "--worktree", "core.autocrlf", "false"]);
        let numstat_worktree_false = run_git_with_defaults(
            &repo,
            Some(&metadata),
            &["diff", "--no-ext-diff", "--no-textconv", "--numstat", "-z"],
            GIT_TIMEOUT,
            NUMSTAT_MAX_BYTES,
            host_true,
        )
        .await
        .unwrap();
        assert_eq!(numstat_worktree_false.code, Some(0));
        let wt_stats = parse_numstat(&numstat_worktree_false.stdout);
        assert_eq!(wt_stats.get("tracked.txt").map(|s| (s.additions, s.deletions)), Some((3, 3)));
    }

    #[tokio::test]
    async fn external_git_status_index_refresh_preserves_activity_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonicalize_path(dir.path()).unwrap();
        let repo = root.join("index-stat-cache");
        fs::create_dir_all(&repo).unwrap();

        let run_setup_git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.com")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.com")
                .status()
                .expect("git setup command");
            assert!(status.success(), "git {:?} failed", args);
        };

        run_setup_git(&["init", "-q", "-b", "main"]);
        fs::write(repo.join("tracked.txt"), "alpha\nbeta\n").unwrap();
        run_setup_git(&["add", "tracked.txt"]);
        run_setup_git(&["commit", "-q", "-m", "initial"]);

        // Shift tracked file mtime so `.git/index` stat-cache is stale while content is identical.
        let future = std::time::SystemTime::now() + Duration::from_secs(60);
        let file = fs::OpenOptions::new()
            .write(true)
            .open(repo.join("tracked.txt"))
            .unwrap();
        file.set_modified(future).unwrap();
        drop(file);

        let metadata = crate::metadata::validate_repository_metadata(&repo, &root)
            .expect("repository metadata");
        let before = observe_status(&repo, Some(&metadata)).await.unwrap();

        // Simulate an external `git status` (without `--no-optional-locks`) rewriting `.git/index`.
        let past = std::time::SystemTime::now() - Duration::from_secs(3_600);
        let idx = fs::OpenOptions::new()
            .write(true)
            .open(repo.join(".git").join("index"))
            .unwrap();
        idx.set_modified(past).unwrap();
        drop(idx);
        let index_mtime_before = fs::metadata(repo.join(".git").join("index"))
            .unwrap()
            .modified()
            .unwrap();

        run_setup_git(&["status", "-s"]);
        let index_mtime_after = fs::metadata(repo.join(".git").join("index"))
            .unwrap()
            .modified()
            .unwrap();
        assert_ne!(
            index_mtime_before, index_mtime_after,
            "external git status should refresh .git/index stat-cache"
        );

        let after_status = observe_status(&repo, Some(&metadata)).await.unwrap();
        assert_eq!(
            before.activity_fingerprint, after_status.activity_fingerprint,
            "stat-cache-only .git/index rewrite must not trigger false Active activity"
        );
        assert_ne!(
            before.fingerprint, after_status.fingerprint,
            "refresh cache fingerprint still notices .git/index stat updates"
        );

        // Real changes (working-tree edit, staging, FETCH_HEAD update) must still change activity.
        fs::write(repo.join("tracked.txt"), "alpha\nbeta\ngamma\n").unwrap();
        let after_edit = observe_status(&repo, Some(&metadata)).await.unwrap();
        assert_ne!(after_status.activity_fingerprint, after_edit.activity_fingerprint);

        run_setup_git(&["add", "tracked.txt"]);
        let after_stage = observe_status(&repo, Some(&metadata)).await.unwrap();
        assert_ne!(after_edit.activity_fingerprint, after_stage.activity_fingerprint);

        fs::write(repo.join(".git").join("FETCH_HEAD"), "fetched\n").unwrap();
        let after_fetch = observe_status(&repo, Some(&metadata)).await.unwrap();
        assert_ne!(after_stage.activity_fingerprint, after_fetch.activity_fingerprint);
    }

    #[tokio::test]
    async fn untracked_diff_fast_path_accepts_untracked_and_rejects_tracked_ignored_and_nested_git() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = crate::platform::canonicalize_path(temp.path()).unwrap();
        let repo = root.join("sample");
        fs::create_dir_all(&repo).unwrap();

        let run_setup_git = |cwd: &Path, args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(cwd)
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.com")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.com")
                .status()
                .expect("git setup command");
            assert!(status.success(), "git {:?} failed", args);
        };

        run_setup_git(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join(".gitignore"), "ignored.log\n").unwrap();
        fs::write(repo.join("tracked.txt"), "hello\n").unwrap();
        run_setup_git(&repo, &["add", ".gitignore", "tracked.txt"]);
        run_setup_git(&repo, &["commit", "-q", "-m", "initial"]);

        fs::write(repo.join("fresh.txt"), "new content\n").unwrap();
        fs::write(repo.join("ignored.log"), "secret\n").unwrap();
        let nested = repo.join("sub-repo");
        fs::create_dir_all(&nested).unwrap();
        run_setup_git(&nested, &["init", "-q", "-b", "main"]);
        fs::write(nested.join("inside.txt"), "nested\n").unwrap();

        let metadata = crate::metadata::validate_repository_metadata(&repo, &root)
            .expect("repository metadata");

        let ok_diff = repository_diff(
            &repo,
            Some(&metadata),
            DiffRequest {
                mode: DiffMode::Untracked,
                path: Some("fresh.txt".to_string()),
                reference: None,
            },
        )
        .await
        .expect("untracked file diff");
        assert!(ok_diff.patch.contains("+new content"));

        for rejected in ["tracked.txt", "ignored.log", "sub-repo/inside.txt"] {
            assert!(
                repository_diff(
                    &repo,
                    Some(&metadata),
                    DiffRequest {
                        mode: DiffMode::Untracked,
                        path: Some(rejected.to_string()),
                        reference: None,
                    },
                )
                .await
                .is_err(),
                "{rejected} must not be accepted as an untracked diff target"
            );
        }
    }
}
