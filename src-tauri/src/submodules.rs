use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::contracts::{SubmoduleHygieneSummary, SubmoduleInfo, SubmoduleState};
use crate::fs_util::{read_bounded_utf8, BoundedRead};
use crate::git;
use crate::local_modification::is_safe_relative_path;
use crate::metadata::{self, GitMetadata};

const MAX_GITMODULES_BYTES: u64 = 128 * 1024;
const MAX_CONFIG_BYTES: u64 = 256 * 1024;
const MAX_SUBMODULES: usize = 50;
const MAX_LS_TREE_BYTES: usize = 256 * 1024;
const MAX_SUBMODULE_STATUS_BYTES: usize = 512 * 1024;
const MAX_URL_CHARS: usize = 240;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitmoduleEntry {
    pub name: String,
    pub path: String,
    pub url: Option<String>,
    pub branch: Option<String>,
}

/// Workspace repository descriptor used for intra-workspace white-label submodule correlation.
#[derive(Debug, Clone)]
pub struct WorkspaceRepoRef {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub common_dir: PathBuf,
}

#[derive(Debug, Default)]
pub struct SubmoduleInspection {
    pub submodules: Vec<SubmoduleInfo>,
    pub truncated: bool,
}

/// Fast pure-Rust count of declared submodules from `.gitmodules` (no subprocesses, rejects
/// symlinks and oversized files). Used during workspace scans to keep 300-repo scans fast.
pub fn count_submodules(repo: &Path) -> usize {
    let (entries, _) = read_gitmodules_entries(repo);
    entries.len()
}

/// Summarizes an already-inspected list of submodules into factual hygiene counts.
pub fn summarize_submodules(submodules: &[SubmoduleInfo]) -> SubmoduleHygieneSummary {
    let mut summary = SubmoduleHygieneSummary {
        total: submodules.len(),
        ..SubmoduleHygieneSummary::default()
    };
    for submodule in submodules {
        match submodule.state {
            SubmoduleState::Clean => {}
            SubmoduleState::Dirty => summary.dirty += 1,
            SubmoduleState::Drifted => summary.drifted += 1,
            SubmoduleState::Uninitialized => summary.uninitialized += 1,
        }
    }
    summary
}

/// Bounded read-only submodule summary for workspace scans and alignment reports. Returns
/// immediately with zero subprocesses when `.gitmodules` is absent or empty.
pub async fn inspect_submodule_summary(
    repo: &Path,
    metadata: Option<&GitMetadata>,
) -> SubmoduleHygieneSummary {
    let (entries, _) = read_gitmodules_entries(repo);
    if entries.is_empty() {
        return SubmoduleHygieneSummary::default();
    }

    let paths: Vec<String> = entries.iter().map(|entry| entry.path.clone()).collect();
    let expected_commits = read_gitlinks(repo, metadata, &paths).await;
    let workspace_root = metadata
        .map(|meta| meta.workspace_root.clone())
        .or_else(|| crate::platform::canonicalize_path(repo).ok());

    let mut summary = SubmoduleHygieneSummary {
        total: entries.len(),
        ..SubmoduleHygieneSummary::default()
    };
    for entry in entries {
        let expected_commit = expected_commits.get(&entry.path).cloned();
        let (_, _, state) = inspect_submodule_working_tree(
            repo,
            workspace_root.as_deref(),
            &entry.path,
            expected_commit.as_deref(),
        )
        .await;
        match state {
            SubmoduleState::Clean => {}
            SubmoduleState::Dirty => summary.dirty += 1,
            SubmoduleState::Drifted => summary.drifted += 1,
            SubmoduleState::Uninitialized => summary.uninitialized += 1,
        }
    }
    summary
}

/// Bounded read-only inspection of `.gitmodules`, HEAD gitlinks, local submodule status, and
/// intra-workspace white-label correlation. Never initializes, updates, fetches, or writes.
pub async fn inspect_submodules(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    workspace_repos: &[WorkspaceRepoRef],
) -> SubmoduleInspection {
    let (entries, truncated) = read_gitmodules_entries(repo);
    if entries.is_empty() {
        return SubmoduleInspection {
            submodules: Vec::new(),
            truncated,
        };
    }

    let paths: Vec<String> = entries.iter().map(|entry| entry.path.clone()).collect();
    let expected_commits = read_gitlinks(repo, metadata, &paths).await;
    let parent_origin = metadata
        .and_then(|meta| read_origin_url_from_config(&meta.common_dir))
        .or_else(|| read_origin_url_from_config(&repo.join(".git")));
    let parent_id = git::repository_id(repo);
    let workspace_root = metadata
        .map(|meta| meta.workspace_root.clone())
        .or_else(|| crate::platform::canonicalize_path(repo).ok());

    let origin_index = build_workspace_origin_index(workspace_repos, &parent_id);
    let mut linked_head_cache: HashMap<String, Option<String>> = HashMap::new();
    let mut submodules = Vec::with_capacity(entries.len());

    for entry in entries {
        let expected_commit = expected_commits.get(&entry.path).cloned();
        let (checked_out_commit, branch, state) = inspect_submodule_working_tree(
            repo,
            workspace_root.as_deref(),
            &entry.path,
            expected_commit.as_deref(),
        )
        .await;

        let sanitized_url = entry.url.as_deref().and_then(sanitize_remote_url);
        let normalized_url = entry
            .url
            .as_deref()
            .and_then(|url| normalize_remote_url(url, parent_origin.as_deref()));

        let mut linked_repository_id = None;
        let mut linked_repository_name = None;
        let mut behind_linked_head = false;

        if let Some(normalized) = normalized_url {
            if let Some(target) = origin_index.get(&normalized) {
                linked_repository_id = Some(target.id.clone());
                linked_repository_name = Some(target.name.clone());

                let linked_head = if let Some(cached) = linked_head_cache.get(&target.id) {
                    cached.clone()
                } else {
                    let resolved = resolve_linked_repo_head(
                        &target.path,
                        workspace_root.as_deref(),
                    )
                    .await;
                    linked_head_cache.insert(target.id.clone(), resolved.clone());
                    resolved
                };

                let effective_commit = checked_out_commit
                    .as_deref()
                    .or(expected_commit.as_deref());
                if let (Some(linked), Some(effective)) = (linked_head.as_deref(), effective_commit)
                {
                    behind_linked_head = effective != linked;
                }
            }
        }

        submodules.push(SubmoduleInfo {
            name: entry.name,
            path: entry.path,
            expected_commit,
            checked_out_commit,
            branch,
            state,
            url: sanitized_url,
            linked_repository_id,
            linked_repository_name,
            behind_linked_head,
        });
    }

    submodules.sort_by(|left, right| left.path.cmp(&right.path));
    SubmoduleInspection {
        submodules,
        truncated,
    }
}

fn read_gitmodules_entries(repo: &Path) -> (Vec<GitmoduleEntry>, bool) {
    let gitmodules_path = repo.join(".gitmodules");
    let text = match read_bounded_utf8(&gitmodules_path, MAX_GITMODULES_BYTES) {
        BoundedRead::Text(text) => text,
        _ => return (Vec::new(), false),
    };
    parse_gitmodules(&text)
}

pub(crate) fn parse_gitmodules(content: &str) -> (Vec<GitmoduleEntry>, bool) {
    let mut current_name: Option<String> = None;
    let mut current_path: Option<String> = None;
    let mut current_url: Option<String> = None;
    let mut current_branch: Option<String> = None;
    let mut entries = Vec::new();
    let mut seen_paths = HashSet::new();
    let mut truncated = false;

    let flush = |name: &mut Option<String>,
                 path: &mut Option<String>,
                 url: &mut Option<String>,
                 branch: &mut Option<String>,
                 entries: &mut Vec<GitmoduleEntry>,
                 seen_paths: &mut HashSet<String>,
                 truncated: &mut bool| {
        let (Some(entry_name), Some(raw_path)) = (name.take(), path.take()) else {
            *url = None;
            *branch = None;
            return;
        };
        let entry_url = url.take();
        let entry_branch = branch.take();
        let normalized_path = raw_path.replace('\\', "/").trim_matches('/').to_string();
        if !is_safe_relative_path(&normalized_path) {
            return;
        }
        if !seen_paths.insert(normalized_path.clone()) {
            return;
        }
        if entries.len() >= MAX_SUBMODULES {
            *truncated = true;
            return;
        }
        entries.push(GitmoduleEntry {
            name: sanitize_label(&entry_name, 120),
            path: normalized_path,
            url: entry_url,
            branch: entry_branch,
        });
    };

    for raw_line in content.lines() {
        let line = strip_ini_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush(
                &mut current_name,
                &mut current_path,
                &mut current_url,
                &mut current_branch,
                &mut entries,
                &mut seen_paths,
                &mut truncated,
            );
            current_name = parse_submodule_section_header(line);
            continue;
        }
        if current_name.is_none() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = unquote_ini_value(value.trim());
        if value.is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("path") {
            current_path = Some(value);
        } else if key.eq_ignore_ascii_case("url") {
            current_url = Some(value);
        } else if key.eq_ignore_ascii_case("branch") {
            current_branch = Some(value);
        }
    }

    flush(
        &mut current_name,
        &mut current_path,
        &mut current_url,
        &mut current_branch,
        &mut entries,
        &mut seen_paths,
        &mut truncated,
    );

    (entries, truncated)
}

fn parse_submodule_section_header(header: &str) -> Option<String> {
    let inner = header.strip_prefix('[')?.strip_suffix(']')?.trim();
    let rest = if inner
        .as_bytes()
        .get(..9)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"submodule"))
    {
        &inner[9..]
    } else {
        return None;
    }
    .trim();
    let quoted = rest.strip_prefix('"')?.strip_suffix('"')?;
    let unescaped = quoted.replace(r#"\""#, "\"").replace(r"\\", r"\");
    let trimmed = unescaped.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn strip_ini_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if !in_quotes && matches!(ch, '#' | ';') {
            return &line[..idx];
        }
    }
    line
}

fn unquote_ini_value(value: &str) -> String {
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        value[1..value.len() - 1]
            .replace(r#"\""#, "\"")
            .replace(r"\\", r"\")
            .trim()
            .to_string()
    } else {
        value.trim().to_string()
    }
}

fn sanitize_label(value: &str, max_chars: usize) -> String {
    let cleaned: String = value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let trimmed = cleaned.trim();
    let mut chars = trimmed.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}…")
    } else {
        out
    }
}

/// Strips embedded URL credentials (`user:pass@` or `token@`) and control characters before
/// exposing a remote URL to the UI, CLI, or MCP.
pub(crate) fn sanitize_remote_url(raw: &str) -> Option<String> {
    let cleaned = sanitize_label(raw, MAX_URL_CHARS);
    if cleaned.is_empty() {
        return None;
    }
    if let Some(scheme_end) = cleaned.find("://") {
        let after_scheme = &cleaned[scheme_end + 3..];
        let authority_end = after_scheme.find('/').unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        if let Some(at_pos) = authority.rfind('@') {
            let mut result = String::with_capacity(cleaned.len());
            result.push_str(&cleaned[..scheme_end + 3]);
            result.push_str(&authority[at_pos + 1..]);
            result.push_str(&after_scheme[authority_end..]);
            return Some(result);
        }
    }
    Some(cleaned)
}

/// Normalizes SSH, SCP, HTTPS, and relative (`../repo`) Git remote URLs into a canonical
/// comparison key (`host/org/repo`) so white-label submodules match root repositories across
/// transport differences.
pub(crate) fn normalize_remote_url(raw: &str, parent_origin: Option<&str>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }

    if trimmed.starts_with("./") || trimmed.starts_with("../") {
        let parent_key = parent_origin.and_then(|origin| normalize_remote_url(origin, None))?;
        return resolve_relative_key(&parent_key, trimmed);
    }

    // Standard URL with scheme: https://, http://, ssh://, git://, file://
    if let Some(scheme_end) = trimmed.find("://") {
        let scheme = &trimmed[..scheme_end];
        let rest = &trimmed[scheme_end + 3..];
        if scheme.eq_ignore_ascii_case("file") {
            return normalize_local_remote(rest);
        }
        let slash = rest.find('/')?;
        let authority = &rest[..slash];
        let path_part = &rest[slash + 1..];
        let host_port = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        let host = strip_port(host_port);
        return finalize_remote_key(host, path_part);
    }

    // SCP-like syntax: [user@]host:org/repo(.git) — exclude Windows drive letters like C:\...
    let bytes = trimmed.as_bytes();
    let is_windows_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if !is_windows_drive && !trimmed.starts_with('/') {
        if let Some((left, right)) = trimmed.split_once(':') {
            if !left.contains('/') && !left.contains('\\') && !right.is_empty() {
                let host = left.rsplit_once('@').map_or(left, |(_, host)| host);
                return finalize_remote_key(host, right);
            }
        }
    }

    normalize_local_remote(trimmed)
}

fn strip_port(host_port: &str) -> &str {
    if host_port.starts_with('[') {
        if let Some(end) = host_port.find(']') {
            return &host_port[..=end];
        }
        return host_port;
    }
    match host_port.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => host_port,
    }
}

fn finalize_remote_key(host: &str, path_part: &str) -> Option<String> {
    let host = host.trim().to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let cleaned_path = path_part
        .replace('\\', "/")
        .trim_matches('/')
        .to_string();
    let stripped = strip_git_suffix(&cleaned_path).trim_matches('/');
    if stripped.is_empty() {
        return None;
    }
    Some(format!("{host}/{}", stripped.to_ascii_lowercase()))
}

fn normalize_local_remote(raw: &str) -> Option<String> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim().trim_end_matches('/');
    let stripped = strip_git_suffix(trimmed).trim_end_matches('/');
    if stripped.is_empty() {
        return None;
    }
    Some(stripped.to_ascii_lowercase())
}

fn strip_git_suffix(path: &str) -> &str {
    let bytes = path.as_bytes();
    if bytes.len() > 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".git") {
        &path[..path.len() - 4]
    } else {
        path
    }
}

fn resolve_relative_key(parent_key: &str, relative: &str) -> Option<String> {
    let leading_slash = parent_key.starts_with('/');
    let mut parts: Vec<String> = parent_key
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(ToString::to_string)
        .collect();
    if parts.is_empty() {
        return None;
    }
    let rel = relative.replace('\\', "/");
    for segment in rel.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if parts.len() <= 1 {
                    return None;
                }
                parts.pop();
            }
            other => parts.push(other.to_ascii_lowercase()),
        }
    }
    if let Some(last) = parts.last_mut() {
        *last = strip_git_suffix(last).to_string();
        if last.is_empty() {
            parts.pop();
        }
    }
    if parts.is_empty() {
        None
    } else if leading_slash {
        Some(format!("/{}", parts.join("/")))
    } else {
        Some(parts.join("/"))
    }
}

/// Pure-Rust bounded reader for `[remote "origin"] url = ...` inside a validated Git common dir.
pub(crate) fn read_origin_url_from_config(common_dir: &Path) -> Option<String> {
    let config_path = common_dir.join("config");
    let text = match read_bounded_utf8(&config_path, MAX_CONFIG_BYTES) {
        BoundedRead::Text(text) => text,
        _ => return None,
    };
    parse_origin_url_from_config(&text)
}

pub(crate) fn parse_origin_url_from_config(content: &str) -> Option<String> {
    let mut in_origin = false;
    for raw_line in content.lines() {
        let line = strip_ini_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let inner = line[1..line.len() - 1].trim();
            in_origin = inner
                .as_bytes()
                .get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"remote"))
                && inner[6..].trim() == r#""origin""#;
            continue;
        }
        if !in_origin {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim().eq_ignore_ascii_case("url") {
                let url = unquote_ini_value(value.trim());
                if !url.is_empty() {
                    return Some(url);
                }
            }
        }
    }
    None
}

fn build_workspace_origin_index<'a>(
    workspace_repos: &'a [WorkspaceRepoRef],
    exclude_id: &str,
) -> HashMap<String, &'a WorkspaceRepoRef> {
    let mut index: HashMap<String, &'a WorkspaceRepoRef> = HashMap::new();
    for repo in workspace_repos {
        if repo.id == exclude_id {
            continue;
        }
        let Some(origin) = read_origin_url_from_config(&repo.common_dir) else {
            continue;
        };
        let Some(normalized) = normalize_remote_url(&origin, None) else {
            continue;
        };
        let replace = match index.get(&normalized) {
            None => true,
            Some(existing) => {
                // Prefer shallower (top-level root) repositories over deeper nested worktrees/copies.
                let new_depth = repo.path.components().count();
                let old_depth = existing.path.components().count();
                new_depth < old_depth || (new_depth == old_depth && repo.path < existing.path)
            }
        };
        if replace {
            index.insert(normalized, repo);
        }
    }
    index
}

async fn read_gitlinks(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    paths: &[String],
) -> HashMap<String, String> {
    if paths.is_empty() {
        return HashMap::new();
    }
    let mut args = vec!["ls-tree", "-z", "HEAD", "--"];
    for path in paths {
        args.push(path.as_str());
    }
    let Ok(output) = git::run_git(repo, metadata, &args, git::GIT_TIMEOUT, MAX_LS_TREE_BYTES).await
    else {
        return HashMap::new();
    };
    if output.timed_out || output.overflow || output.code != Some(0) {
        return HashMap::new();
    }
    parse_ls_tree_gitlinks(&output.stdout)
}

pub(crate) fn parse_ls_tree_gitlinks(output: &str) -> HashMap<String, String> {
    let mut links = HashMap::new();
    for record in output.split('\0') {
        if record.is_empty() {
            continue;
        }
        let Some((meta, path)) = record.split_once('\t') else {
            continue;
        };
        let mut parts = meta.split_whitespace();
        let Some(mode) = parts.next() else {
            continue;
        };
        let Some(kind) = parts.next() else {
            continue;
        };
        let Some(oid) = parts.next() else {
            continue;
        };
        if mode == "160000" && kind == "commit" && is_oid(oid) && !path.is_empty() {
            links.insert(path.replace('\\', "/"), oid.to_string());
        }
    }
    links
}

fn is_oid(value: &str) -> bool {
    (40..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

async fn inspect_submodule_working_tree(
    repo: &Path,
    workspace_root: Option<&Path>,
    relative_path: &str,
    expected_commit: Option<&str>,
) -> (Option<String>, Option<String>, SubmoduleState) {
    let Some(root) = workspace_root else {
        return (None, None, SubmoduleState::Uninitialized);
    };

    // Walk segments without following symlinks so a hostile symlink cannot escape the repo.
    let mut sub_dir = repo.to_path_buf();
    for segment in relative_path.split('/') {
        sub_dir.push(segment);
        let Ok(meta) = fs::symlink_metadata(&sub_dir) else {
            return (None, None, SubmoduleState::Uninitialized);
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return (None, None, SubmoduleState::Uninitialized);
        }
    }

    if fs::symlink_metadata(sub_dir.join(".git")).is_err() {
        return (None, None, SubmoduleState::Uninitialized);
    }

    let Some(sub_meta) = metadata::validate_repository_metadata(&sub_dir, root) else {
        return (None, None, SubmoduleState::Uninitialized);
    };
    if git::ensure_config_safe(Some(&sub_meta)).await.is_err() {
        return (None, None, SubmoduleState::Uninitialized);
    }

    let Ok(output) = git::run_git(
        &sub_dir,
        Some(&sub_meta),
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--ignore-submodules=all",
        ],
        git::GIT_TIMEOUT,
        MAX_SUBMODULE_STATUS_BYTES,
    )
    .await
    else {
        return (None, None, SubmoduleState::Uninitialized);
    };
    if output.timed_out || output.overflow || output.code != Some(0) {
        return (None, None, SubmoduleState::Uninitialized);
    }

    let (oid, branch, dirty) = parse_submodule_porcelain_v2(&output.stdout);
    let state = if dirty {
        SubmoduleState::Dirty
    } else if expected_commit.is_some() && oid.as_deref() != expected_commit {
        SubmoduleState::Drifted
    } else {
        SubmoduleState::Clean
    };
    (oid, branch, state)
}

pub(crate) fn parse_submodule_porcelain_v2(output: &str) -> (Option<String>, Option<String>, bool) {
    let mut oid = None;
    let mut branch = None;
    let mut dirty = false;
    let tokens: Vec<&str> = output.split('\0').collect();
    let mut index = 0_usize;

    while index < tokens.len() {
        let token = tokens[index];
        if token.is_empty() {
            index += 1;
            continue;
        }
        if let Some(value) = token.strip_prefix("# branch.oid ") {
            let trimmed = value.trim();
            if is_oid(trimmed) {
                oid = Some(trimmed.to_string());
            }
            index += 1;
            continue;
        }
        if let Some(value) = token.strip_prefix("# branch.head ") {
            let trimmed = value.trim();
            if !trimmed.is_empty() && trimmed != "(detached)" && trimmed != "(initial)" {
                branch = Some(trimmed.to_string());
            }
            index += 1;
            continue;
        }
        if token.starts_with("# ") || token.starts_with('!') {
            index += 1;
            continue;
        }
        // Any tracked/renamed/unmerged/untracked record indicates local modifications.
        dirty = true;
        if token.starts_with('2') {
            index += 2;
        } else {
            index += 1;
        }
    }

    (oid, branch, dirty)
}

async fn resolve_linked_repo_head(
    linked_path: &Path,
    workspace_root: Option<&Path>,
) -> Option<String> {
    let root = workspace_root?;
    let meta = metadata::validate_repository_metadata(linked_path, root)?;
    if git::ensure_config_safe(Some(&meta)).await.is_err() {
        return None;
    }
    let output = git::run_git(
        linked_path,
        Some(&meta),
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            "HEAD^{commit}",
        ],
        git::GIT_TIMEOUT,
        16 * 1024,
    )
    .await
    .ok()?;
    if output.timed_out || output.overflow || output.code != Some(0) {
        return None;
    }
    let oid = output.stdout.trim();
    is_oid(oid).then(|| oid.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gitmodules_with_quotes_comments_and_rejects_escapes() {
        let sample = r#"
# Shared white-label core
[submodule "libs/core"]
	path = libs/core
	url = https://user:secret@gitlab.corp.local/team/shared-core.git # inline comment
	branch = main

[submodule "escape"]
	path = ../outside
	url = https://gitlab.corp.local/team/evil.git

[submodule "theme"]
	path = "packages/white-label"
	url = ../shared-theme.git
"#;
        let (entries, truncated) = parse_gitmodules(sample);
        assert!(!truncated);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "libs/core");
        assert_eq!(entries[0].path, "libs/core");
        assert_eq!(
            sanitize_remote_url(entries[0].url.as_deref().unwrap()),
            Some("https://gitlab.corp.local/team/shared-core.git".to_string())
        );
        assert_eq!(entries[1].path, "packages/white-label");
        assert_eq!(entries[1].url.as_deref(), Some("../shared-theme.git"));
    }

    #[test]
    fn normalizes_ssh_https_and_relative_urls_identically() {
        let expected = Some("gitlab.corp.local/team/shared-core".to_string());
        assert_eq!(
            normalize_remote_url("git@gitlab.corp.local:Team/Shared-Core.git", None),
            expected
        );
        assert_eq!(
            normalize_remote_url(
                "https://token:pass@gitlab.corp.local/team/shared-core.git/",
                None
            ),
            expected
        );
        assert_eq!(
            normalize_remote_url("ssh://git@gitlab.corp.local:2222/team/shared-core", None),
            expected
        );
        assert_eq!(
            normalize_remote_url(
                "../shared-core.git",
                Some("git@gitlab.corp.local:team/project-a.git")
            ),
            expected
        );
    }

    #[test]
    fn parses_origin_url_from_git_config() {
        let config = r#"
[core]
	repositoryformatversion = 0
[remote "upstream"]
	url = https://example.com/upstream/repo.git
[remote "origin"]
	url = git@gitlab.corp.local:team/shared-core.git
	fetch = +refs/heads/*:refs/remotes/origin/*
"#;
        assert_eq!(
            parse_origin_url_from_config(config),
            Some("git@gitlab.corp.local:team/shared-core.git".to_string())
        );
    }

    #[test]
    fn parses_ls_tree_and_submodule_porcelain() {
        let sha = "a".repeat(40);
        let ls_tree = format!("160000 commit {sha}\tlibs/core\0100644 blob {sha}\tREADME.md\0");
        let links = parse_ls_tree_gitlinks(&ls_tree);
        assert_eq!(links.len(), 1);
        assert_eq!(links.get("libs/core"), Some(&sha));

        let clean = format!("# branch.oid {sha}\0# branch.head main\0");
        assert_eq!(
            parse_submodule_porcelain_v2(&clean),
            (Some(sha.clone()), Some("main".to_string()), false)
        );

        let dirty = format!("# branch.oid {sha}\0# branch.head (detached)\0? untracked.txt\0");
        assert_eq!(parse_submodule_porcelain_v2(&dirty), (Some(sha), None, true));
    }

    #[test]
    fn handles_non_ascii_headers_and_urls_without_panicking() {
        let gitmodules = r#"
[aééééé]
	path = ignored
[Submodule "libs/été"]
	path = libs/core
	url = https://gitlab.corp.local/team/abééa.GIT
"#;
        let (entries, truncated) = parse_gitmodules(gitmodules);
        assert!(!truncated);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "libs/été");
        assert_eq!(
            normalize_remote_url("https://gitlab.corp.local/team/abééa", None),
            Some("gitlab.corp.local/team/abééa".to_string())
        );
        assert_eq!(
            normalize_remote_url("https://gitlab.corp.local/team/abééa.GIT", None),
            Some("gitlab.corp.local/team/abééa".to_string())
        );

        let config = r#"
[aééé]
	foo = bar
[branch "éééé"]
	remote = origin
[Remote "origin"]
	url = git@gitlab.corp.local:team/abééa.git
"#;
        assert_eq!(
            parse_origin_url_from_config(config),
            Some("git@gitlab.corp.local:team/abééa.git".to_string())
        );
    }
}
