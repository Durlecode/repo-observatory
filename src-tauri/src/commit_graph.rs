use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::contracts::DiffResult;
use crate::error::AppError;
use crate::git::{
    ensure_head_commit, git_failure, is_binary_patch, is_oid, run_git, sanitize_commit_field,
    DIFF_MAX_BYTES, DIFF_TIMEOUT, GIT_TIMEOUT,
};
use crate::local_modification::is_safe_relative_path;
use crate::metadata::GitMetadata;

pub const DEFAULT_GRAPH_LIMIT: usize = 80;
pub const MAX_GRAPH_LIMIT: usize = 400;
const GRAPH_LOG_MAX_BYTES: usize = 512 * 1024;
const COMMIT_DETAIL_MAX_BYTES: usize = 256 * 1024;
const MAX_COMMIT_SUBJECT_CHARS: usize = 240;
const MAX_COMMIT_AUTHOR_CHARS: usize = 120;
const MAX_COMMIT_EMAIL_CHARS: usize = 160;
const MAX_COMMIT_BODY_CHARS: usize = 8_000;
const MAX_COMMIT_FILES: usize = 200;
const MAX_REFS_PER_COMMIT: usize = 24;
const MAX_PATH_LEN: usize = 4_096;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommitGraphScope {
    #[default]
    All,
    Current,
}

impl CommitGraphScope {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "all" => Some(Self::All),
            "current" => Some(Self::Current),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommitRefKind {
    Head,
    Local,
    Remote,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitGraphRef {
    pub name: String,
    pub kind: CommitRefKind,
    pub is_current: bool,
    pub is_agent_branch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitGraphNode {
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
    pub refs: Vec<CommitGraphRef>,
    pub subject: String,
    pub author: String,
    pub authored_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitGraphPage {
    pub scope: CommitGraphScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_hash: Option<String>,
    pub commits: Vec<CommitGraphNode>,
    pub has_more: bool,
    pub can_load_more: bool,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitFileChange {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_path: Option<String>,
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    pub binary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitDetail {
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
    pub subject: String,
    pub body: String,
    pub author: String,
    pub author_email: String,
    pub authored_at: String,
    pub committer: String,
    pub committed_at: String,
    pub files: Vec<CommitFileChange>,
    pub files_truncated: bool,
    pub total_additions: u64,
    pub total_deletions: u64,
}

fn sanitize_multiline_body(value: &str, max_chars: usize) -> String {
    let normalized = value.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned: String = normalized
        .chars()
        .filter(|ch| *ch == '\n' || *ch == '\t' || !ch.is_control())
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

fn is_agent_remote_branch(remote_ref_name: &str) -> bool {
    remote_ref_name
        .split_once('/')
        .map(|(_, branch)| branch.starts_with("agent/"))
        .unwrap_or(false)
}

pub fn parse_decorations(raw: &str) -> Vec<CommitGraphRef> {
    let mut refs = Vec::new();
    for token in raw.split(", ") {
        if refs.len() >= MAX_REFS_PER_COMMIT {
            break;
        }
        let item = token.trim();
        if item.is_empty() {
            continue;
        }
        if let Some(branch) = item.strip_prefix("HEAD -> refs/heads/") {
            if !branch.is_empty() {
                refs.push(CommitGraphRef {
                    name: branch.to_string(),
                    kind: CommitRefKind::Local,
                    is_current: true,
                    is_agent_branch: branch.starts_with("agent/"),
                });
            }
        } else if item == "HEAD" {
            refs.push(CommitGraphRef {
                name: "HEAD".to_string(),
                kind: CommitRefKind::Head,
                is_current: true,
                is_agent_branch: false,
            });
        } else if let Some(branch) = item.strip_prefix("refs/heads/") {
            if !branch.is_empty() {
                refs.push(CommitGraphRef {
                    name: branch.to_string(),
                    kind: CommitRefKind::Local,
                    is_current: false,
                    is_agent_branch: branch.starts_with("agent/"),
                });
            }
        } else if let Some(remote_ref) = item.strip_prefix("refs/remotes/") {
            // Skip symbolic `<remote>/HEAD` pointers — they duplicate `<remote>/<default>`.
            if remote_ref.is_empty() || remote_ref.ends_with("/HEAD") {
                continue;
            }
            refs.push(CommitGraphRef {
                name: remote_ref.to_string(),
                kind: CommitRefKind::Remote,
                is_current: false,
                is_agent_branch: is_agent_remote_branch(remote_ref),
            });
        } else if let Some(tag) = item
            .strip_prefix("tag: refs/tags/")
            .or_else(|| item.strip_prefix("refs/tags/"))
        {
            if !tag.is_empty() {
                refs.push(CommitGraphRef {
                    name: tag.to_string(),
                    kind: CommitRefKind::Tag,
                    is_current: false,
                    is_agent_branch: false,
                });
            }
        }
    }
    refs
}

pub fn parse_commit_graph_log(output: &str) -> Vec<CommitGraphNode> {
    let mut commits = Vec::new();
    for record in output.split('\0') {
        if record.is_empty() {
            continue;
        }
        let mut fields = record.splitn(7, '\x1f');
        let Some(hash) = fields.next().map(str::trim) else {
            continue;
        };
        let Some(short_hash) = fields.next().map(str::trim) else {
            continue;
        };
        let Some(parents_raw) = fields.next() else {
            continue;
        };
        let Some(decorations_raw) = fields.next() else {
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
        let parents: Vec<String> = parents_raw
            .split_whitespace()
            .filter(|parent| is_oid(parent))
            .map(str::to_string)
            .collect();
        commits.push(CommitGraphNode {
            hash: hash.to_string(),
            short_hash: short_hash.to_string(),
            parents,
            refs: parse_decorations(decorations_raw),
            subject: sanitize_commit_field(subject, MAX_COMMIT_SUBJECT_CHARS),
            author: sanitize_commit_field(author, MAX_COMMIT_AUTHOR_CHARS),
            authored_at: authored_at.to_string(),
        });
    }
    commits
}

pub async fn commit_graph(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    scope: CommitGraphScope,
    requested_limit: Option<usize>,
) -> Result<CommitGraphPage, AppError> {
    let limit = requested_limit
        .unwrap_or(DEFAULT_GRAPH_LIMIT)
        .clamp(1, MAX_GRAPH_LIMIT);
    let head_hash = ensure_head_commit(repo, metadata).await.ok();

    if scope == CommitGraphScope::Current && head_hash.is_none() {
        return Ok(CommitGraphPage {
            scope,
            head_hash: None,
            commits: Vec::new(),
            has_more: false,
            can_load_more: false,
            truncated: false,
        });
    }

    let max_count = format!("--max-count={}", limit.saturating_add(1));
    let mut args: Vec<&str> = vec![
        "log",
        "--topo-order",
        "--decorate=full",
        &max_count,
        "-z",
        "--format=%H%x1f%h%x1f%P%x1f%D%x1f%s%x1f%an%x1f%aI",
    ];

    match scope {
        CommitGraphScope::All => {
            args.push("--branches");
            args.push("--remotes");
            if let Some(head) = head_hash.as_deref() {
                args.push("--end-of-options");
                args.push(head);
            }
        }
        CommitGraphScope::Current => {
            if let Some(head) = head_hash.as_deref() {
                args.push("--end-of-options");
                args.push(head);
            }
        }
    }

    let output = run_git(repo, metadata, &args, GIT_TIMEOUT, GRAPH_LOG_MAX_BYTES)
        .await
        .map_err(|_| AppError::new("Git command could not be started"))?;

    if output.timed_out {
        return Err(AppError::new("Git commit graph timed out"));
    }
    let truncated = output.overflow;
    if !truncated && output.code != Some(0) {
        return Err(AppError::new(git_failure(&output)));
    }

    let mut commits = parse_commit_graph_log(&output.stdout);
    let has_more = commits.len() > limit || truncated;
    if commits.len() > limit {
        commits.truncate(limit);
    }
    let can_load_more = has_more && !truncated && limit < MAX_GRAPH_LIMIT;

    Ok(CommitGraphPage {
        scope,
        head_hash,
        commits,
        has_more,
        can_load_more,
        truncated,
    })
}

fn parse_name_status_z(output: &str) -> Vec<(String, String, Option<String>)> {
    let mut tokens = output.split('\0');
    let mut entries = Vec::new();
    while let Some(raw_status) = tokens.next() {
        let status = raw_status.trim();
        if status.is_empty() {
            continue;
        }
        let code = status.chars().next().unwrap_or('M');
        if code == 'R' || code == 'C' {
            let Some(old_path) = tokens.next() else {
                break;
            };
            let Some(new_path) = tokens.next() else {
                break;
            };
            if !new_path.is_empty() {
                entries.push((
                    code.to_string(),
                    new_path.to_string(),
                    (!old_path.is_empty()).then(|| old_path.to_string()),
                ));
            }
        } else {
            let Some(path) = tokens.next() else {
                break;
            };
            if !path.is_empty() {
                entries.push((code.to_string(), path.to_string(), None));
            }
        }
    }
    entries
}

fn parse_numstat_z(output: &str) -> HashMap<String, (u64, u64, bool)> {
    let mut tokens = output.split('\0');
    let mut stats = HashMap::new();
    while let Some(entry) = tokens.next() {
        if entry.is_empty() {
            continue;
        }
        let mut parts = entry.splitn(3, '\t');
        let Some(adds_raw) = parts.next() else {
            continue;
        };
        let Some(dels_raw) = parts.next() else {
            continue;
        };
        let Some(path_part) = parts.next() else {
            continue;
        };
        let binary = adds_raw == "-" || dels_raw == "-";
        let additions = adds_raw.parse::<u64>().unwrap_or(0);
        let deletions = dels_raw.parse::<u64>().unwrap_or(0);
        let path = if path_part.is_empty() {
            // Rename/copy under `--numstat -z`: `<adds>\t<dels>\t\0<old>\0<new>\0`.
            let Some(_old_path) = tokens.next() else {
                break;
            };
            let Some(new_path) = tokens.next() else {
                break;
            };
            new_path.to_string()
        } else {
            path_part.to_string()
        };
        if !path.is_empty() {
            stats.insert(path, (additions, deletions, binary));
        }
    }
    stats
}

fn assemble_commit_files(
    name_status_out: &str,
    numstat_out: &str,
) -> (Vec<CommitFileChange>, bool, u64, u64) {
    let status_entries = parse_name_status_z(name_status_out);
    let numstat = parse_numstat_z(numstat_out);
    let mut files = Vec::new();
    let mut total_additions = 0u64;
    let mut total_deletions = 0u64;
    let mut truncated = false;

    for (status, path, previous_path) in status_entries {
        let (additions, deletions, binary) = numstat.get(&path).copied().unwrap_or((0, 0, false));
        total_additions = total_additions.saturating_add(additions);
        total_deletions = total_deletions.saturating_add(deletions);
        if files.len() < MAX_COMMIT_FILES {
            files.push(CommitFileChange {
                path,
                previous_path,
                status,
                additions,
                deletions,
                binary,
            });
        } else {
            truncated = true;
        }
    }

    (files, truncated, total_additions, total_deletions)
}

pub async fn commit_detail(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    hash: &str,
) -> Result<CommitDetail, AppError> {
    if !is_oid(hash) {
        return Err(AppError::new("Commit hash is invalid"));
    }

    let meta_args = [
        "show",
        "--no-patch",
        "--format=%H%x1f%h%x1f%P%x1f%s%x1f%b%x1f%an%x1f%ae%x1f%aI%x1f%cn%x1f%cI",
        "--end-of-options",
        hash,
    ];
    let status_args = [
        "show",
        "--first-parent",
        "-m",
        "--format=",
        "-M",
        "--ignore-submodules=all",
        "--name-status",
        "-z",
        "--end-of-options",
        hash,
    ];
    let numstat_args = [
        "show",
        "--first-parent",
        "-m",
        "--format=",
        "-M",
        "--ignore-submodules=all",
        "--numstat",
        "-z",
        "--end-of-options",
        hash,
    ];

    let (meta_res, status_res, numstat_res) = tokio::join!(
        run_git(
            repo,
            metadata,
            &meta_args,
            GIT_TIMEOUT,
            COMMIT_DETAIL_MAX_BYTES,
        ),
        run_git(
            repo,
            metadata,
            &status_args,
            GIT_TIMEOUT,
            COMMIT_DETAIL_MAX_BYTES,
        ),
        run_git(
            repo,
            metadata,
            &numstat_args,
            GIT_TIMEOUT,
            COMMIT_DETAIL_MAX_BYTES,
        ),
    );

    let meta_out = meta_res.map_err(|_| AppError::new("Git command could not be started"))?;
    if meta_out.timed_out || meta_out.code != Some(0) {
        return Err(AppError::new(git_failure(&meta_out)));
    }
    let mut fields = meta_out.stdout.splitn(10, '\x1f');
    let full_hash = fields
        .next()
        .map(str::trim)
        .filter(|value| is_oid(value))
        .ok_or_else(|| AppError::new("Could not read commit metadata"))?;
    let short_hash = fields
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::new("Could not read commit metadata"))?;
    let parents_raw = fields.next().unwrap_or("");
    let subject = fields.next().unwrap_or("");
    let body = fields.next().unwrap_or("");
    let author = fields.next().unwrap_or("");
    let author_email = fields.next().unwrap_or("");
    let authored_at = fields.next().map(str::trim).unwrap_or("");
    let committer = fields.next().unwrap_or("");
    let committed_at = fields.next().map(str::trim).unwrap_or("");

    let parents: Vec<String> = parents_raw
        .split_whitespace()
        .filter(|parent| is_oid(parent))
        .map(str::to_string)
        .collect();

    let (files, files_truncated, total_additions, total_deletions) =
        match (status_res, numstat_res) {
            (Ok(status_out), Ok(numstat_out))
                if !status_out.timed_out
                    && !numstat_out.timed_out
                    && (status_out.code == Some(0) || status_out.overflow)
                    && (numstat_out.code == Some(0) || numstat_out.overflow) =>
            {
                let (files, capped, adds, dels) =
                    assemble_commit_files(&status_out.stdout, &numstat_out.stdout);
                (
                    files,
                    capped || status_out.overflow || numstat_out.overflow,
                    adds,
                    dels,
                )
            }
            _ => (Vec::new(), false, 0, 0),
        };

    Ok(CommitDetail {
        hash: full_hash.to_string(),
        short_hash: short_hash.to_string(),
        parents,
        subject: sanitize_commit_field(subject, MAX_COMMIT_SUBJECT_CHARS),
        body: sanitize_multiline_body(body, MAX_COMMIT_BODY_CHARS),
        author: sanitize_commit_field(author, MAX_COMMIT_AUTHOR_CHARS),
        author_email: sanitize_commit_field(author_email, MAX_COMMIT_EMAIL_CHARS),
        authored_at: authored_at.to_string(),
        committer: sanitize_commit_field(committer, MAX_COMMIT_AUTHOR_CHARS),
        committed_at: committed_at.to_string(),
        files,
        files_truncated,
        total_additions,
        total_deletions,
    })
}

fn validate_commit_file_path(value: &str) -> Result<&str, AppError> {
    if value.is_empty() || value.len() > MAX_PATH_LEN || !is_safe_relative_path(value) {
        return Err(AppError::new("Commit file path is invalid"));
    }
    Ok(value)
}

pub async fn commit_file_diff(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    hash: &str,
    file_path: &str,
    previous_path: Option<&str>,
) -> Result<DiffResult, AppError> {
    if !is_oid(hash) {
        return Err(AppError::new("Commit hash is invalid"));
    }
    let validated_path = validate_commit_file_path(file_path)?;
    let validated_previous = match previous_path {
        Some(value) if !value.is_empty() => Some(validate_commit_file_path(value)?),
        _ => None,
    };

    let mut args = vec![
        "show",
        "--first-parent",
        "-m",
        "--format=",
        "-M",
        "--patch",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--ignore-submodules=all",
        hash,
        "--",
        validated_path,
    ];
    if let Some(prev) = validated_previous {
        if prev != validated_path {
            args.push(prev);
        }
    }

    let output = run_git(repo, metadata, &args, DIFF_TIMEOUT, DIFF_MAX_BYTES)
        .await
        .map_err(|_| AppError::new("Git command could not be started"))?;
    let interrupted = output.overflow || output.timed_out;
    if output.code != Some(0) && !interrupted {
        return Err(AppError::new("Could not read commit diff"));
    }
    Ok(DiffResult {
        binary: is_binary_patch(&output.stdout),
        patch: output.stdout,
        truncated: interrupted,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;

    fn git(repo: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(repo)
            .env("GIT_AUTHOR_NAME", "Bishop")
            .env("GIT_AUTHOR_EMAIL", "bishop@example.test")
            .env("GIT_COMMITTER_NAME", "Bishop")
            .env("GIT_COMMITTER_EMAIL", "bishop@example.test")
            .args(args)
            .output()
            .expect("git should run");
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    #[test]
    fn parses_decorations_and_filters_symbolic_remote_head() {
        let refs = parse_decorations(
            "HEAD -> refs/heads/agent/commit-graph, tag: refs/tags/v0.9.3, refs/remotes/origin/main, refs/remotes/origin/HEAD, refs/heads/main, refs/stash",
        );
        assert_eq!(refs.len(), 4);
        assert_eq!(refs[0].name, "agent/commit-graph");
        assert_eq!(refs[0].kind, CommitRefKind::Local);
        assert!(refs[0].is_current);
        assert!(refs[0].is_agent_branch);

        assert_eq!(refs[1].name, "v0.9.3");
        assert_eq!(refs[1].kind, CommitRefKind::Tag);

        assert_eq!(refs[2].name, "origin/main");
        assert_eq!(refs[2].kind, CommitRefKind::Remote);
        assert!(!refs[2].is_agent_branch);

        assert_eq!(refs[3].name, "main");
        assert_eq!(refs[3].kind, CommitRefKind::Local);
        assert!(!refs[3].is_current);
    }

    #[test]
    fn parses_detached_head_and_remote_agent_branch() {
        let refs = parse_decorations("HEAD, refs/remotes/origin/agent/ui-pass");
        assert_eq!(refs.len(), 2);
        assert_eq!(refs[0].kind, CommitRefKind::Head);
        assert!(refs[0].is_current);
        assert_eq!(refs[1].name, "origin/agent/ui-pass");
        assert_eq!(refs[1].kind, CommitRefKind::Remote);
        assert!(refs[1].is_agent_branch);
    }

    #[test]
    fn parses_numstat_and_name_status_including_renames_and_binary() {
        let name_status = "M\0src/app.ts\0R100\0old name.txt\0new name.txt\0A\0assets/logo.png\0";
        let numstat = "12\t3\tsrc/app.ts\04\t1\t\0old name.txt\0new name.txt\0-\t-\tassets/logo.png\0";
        let (files, truncated, adds, dels) = assemble_commit_files(name_status, numstat);
        assert!(!truncated);
        assert_eq!(adds, 16);
        assert_eq!(dels, 4);
        assert_eq!(files.len(), 3);

        assert_eq!(files[0].status, "M");
        assert_eq!(files[0].path, "src/app.ts");
        assert_eq!(files[0].additions, 12);
        assert_eq!(files[0].deletions, 3);
        assert!(!files[0].binary);

        assert_eq!(files[1].status, "R");
        assert_eq!(files[1].path, "new name.txt");
        assert_eq!(files[1].previous_path.as_deref(), Some("old name.txt"));
        assert_eq!(files[1].additions, 4);
        assert_eq!(files[1].deletions, 1);

        assert_eq!(files[2].status, "A");
        assert_eq!(files[2].path, "assets/logo.png");
        assert!(files[2].binary);
    }

    #[tokio::test]
    async fn reads_commit_graph_detail_and_file_diff_across_branches_merges_and_renames() {
        let temp = tempfile::tempdir().expect("tempdir");
        let repo = temp.path();

        git(repo, &["init", "-b", "main"]);
        fs::write(
            repo.join("README.md"),
            "line 1\nline 2\nline 3\nline 4\nline 5\n",
        )
        .unwrap();
        git(repo, &["add", "README.md"]);
        git(repo, &["commit", "-m", "Initial commit\n\nBody details"]);
        let root_hash = git(repo, &["rev-parse", "HEAD"]);
        git(repo, &["tag", "v0.1.0"]);

        // Create a feature branch with a new file.
        git(repo, &["checkout", "-b", "agent/graph-test"]);
        fs::write(repo.join("notes.txt"), "line 1\nline 2\n").unwrap();
        git(repo, &["add", "notes.txt"]);
        git(repo, &["commit", "-m", "Add notes on agent branch"]);
        let agent_hash = git(repo, &["rev-parse", "HEAD"]);

        // Advance main with a high-similarity rename and merge agent branch to exercise two-parent topology.
        git(repo, &["checkout", "main"]);
        git(repo, &["mv", "README.md", "DOCS.md"]);
        fs::write(
            repo.join("DOCS.md"),
            "line 1\nline 2\nline 3\nline 4\nline 5\nworld\n",
        )
        .unwrap();
        git(repo, &["add", "-A"]);
        git(repo, &["commit", "-m", "Rename README to DOCS"]);
        let rename_hash = git(repo, &["rev-parse", "HEAD"]);

        git(
            repo,
            &["merge", "--no-ff", "agent/graph-test", "-m", "Merge agent/graph-test"],
        );
        let merge_hash = git(repo, &["rev-parse", "HEAD"]);

        // Simulate a local remote-tracking ref without any network call.
        git(repo, &["update-ref", "refs/remotes/origin/main", &rename_hash]);

        let page = commit_graph(repo, None, CommitGraphScope::All, Some(20))
            .await
            .expect("graph should load");
        assert_eq!(page.head_hash.as_deref(), Some(merge_hash.as_str()));
        assert_eq!(page.commits.len(), 4);
        assert!(!page.has_more);
        assert!(!page.can_load_more);
        assert_eq!(page.commits[0].hash, merge_hash);
        assert_eq!(page.commits[0].parents, vec![rename_hash.clone(), agent_hash.clone()]);
        assert!(page.commits[0]
            .refs
            .iter()
            .any(|r| r.name == "main" && r.is_current));

        let remote_node = page
            .commits
            .iter()
            .find(|c| c.hash == rename_hash)
            .expect("rename commit present");
        assert!(remote_node
            .refs
            .iter()
            .any(|r| r.name == "origin/main" && r.kind == CommitRefKind::Remote));

        let root_node = page
            .commits
            .iter()
            .find(|c| c.hash == root_hash)
            .expect("root commit present");
        assert!(root_node.parents.is_empty());
        assert!(root_node
            .refs
            .iter()
            .any(|r| r.name == "v0.1.0" && r.kind == CommitRefKind::Tag));

        // Pagination bound check
        let bounded = commit_graph(repo, None, CommitGraphScope::All, Some(2))
            .await
            .expect("bounded graph");
        assert_eq!(bounded.commits.len(), 2);
        assert!(bounded.has_more);
        assert!(bounded.can_load_more);

        // Root commit detail & diff
        let root_detail = commit_detail(repo, None, &root_hash)
            .await
            .expect("root detail");
        assert_eq!(root_detail.subject, "Initial commit");
        assert_eq!(root_detail.body, "Body details");
        assert_eq!(root_detail.files.len(), 1);
        assert_eq!(root_detail.files[0].status, "A");
        assert_eq!(root_detail.files[0].path, "README.md");

        // Rename commit detail & diff
        let rename_detail = commit_detail(repo, None, &rename_hash)
            .await
            .expect("rename detail");
        assert_eq!(rename_detail.files.len(), 1);
        assert_eq!(rename_detail.files[0].status, "R");
        assert_eq!(rename_detail.files[0].path, "DOCS.md");
        assert_eq!(
            rename_detail.files[0].previous_path.as_deref(),
            Some("README.md")
        );

        let rename_diff = commit_file_diff(repo, None, &rename_hash, "DOCS.md", Some("README.md"))
            .await
            .expect("rename diff");
        assert!(rename_diff.patch.contains("+world"));

        // Merge commit shows first-parent delta (notes.txt introduced by branch)
        let merge_detail = commit_detail(repo, None, &merge_hash)
            .await
            .expect("merge detail");
        assert_eq!(merge_detail.files.len(), 1);
        assert_eq!(merge_detail.files[0].path, "notes.txt");

        // Input validation
        assert!(commit_detail(repo, None, "--help").await.is_err());
        assert!(commit_file_diff(repo, None, &rename_hash, "../etc/passwd", None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn empty_repository_returns_empty_graph_cleanly() {
        let temp = tempfile::tempdir().expect("tempdir");
        git(temp.path(), &["init", "-b", "main"]);

        let all = commit_graph(temp.path(), None, CommitGraphScope::All, None)
            .await
            .expect("empty all graph");
        assert!(all.commits.is_empty());
        assert!(all.head_hash.is_none());

        let current = commit_graph(temp.path(), None, CommitGraphScope::Current, None)
            .await
            .expect("empty current graph");
        assert!(current.commits.is_empty());
        assert!(current.head_hash.is_none());
    }
}
