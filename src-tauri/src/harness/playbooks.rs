use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::contracts::{NonGitFolder, RepositorySummary};
use crate::error::AppError;
use crate::process::{base_environment, run_command, CommandSpec};

use super::tern::{
    action_error, inspect_raw, is_valid_block_id, is_zsh_program, open_tern, pane_is_remote,
    run_tern, InspectOutput, InspectPane,
};
use super::{
    ActiveAgents, PlaybookId, ACTION_MAX_STDERR, ACTION_MAX_STDOUT, ACTION_TIMEOUT, AGENT_SCRIPT,
    AGENT_SHELL, AGENT_TRIGGER,
};

pub(super) const MAX_PROMPT_CHARS: usize = 4_000;
const MAX_BRIEF_LIST_ITEMS: usize = 12;
const BRIEF_RECOVERY_DELAY: Duration = Duration::from_secs(15 * 60);

pub fn validate_custom_prompt(prompt: Option<&str>) -> Result<(), AppError> {
    let Some(prompt) = prompt else {
        return Ok(());
    };
    if prompt.contains('\0') {
        return Err(AppError::new(
            "The custom request contains an invalid character.",
        ));
    }
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(AppError::new(format!(
            "The custom request exceeds {MAX_PROMPT_CHARS} characters."
        )));
    }
    Ok(())
}

/// Creates the brief, opens a Tern tab running omp on it, then renames the tab and brings Tern
/// forward. The shell command is fixed; every variable value stays a positional argument.
pub async fn launch_playbook(
    tern: &Path,
    repository_path: &Path,
    repository_name: &str,
    playbook: PlaybookId,
    custom_prompt: Option<&str>,
) -> Result<(), AppError> {
    launch_playbook_with_context(
        tern,
        repository_path,
        repository_name,
        playbook,
        custom_prompt,
        None,
    )
    .await
}

pub async fn launch_playbook_with_context(
    tern: &Path,
    target_path: &Path,
    target_name: &str,
    playbook: PlaybookId,
    custom_prompt: Option<&str>,
    workspace_context: Option<&str>,
) -> Result<(), AppError> {
    validate_custom_prompt(custom_prompt)?;
    let brief_path = write_brief(
        playbook,
        target_name,
        target_path,
        custom_prompt,
        workspace_context,
    )?;
    let mut guard = BriefGuard::new(brief_path.clone());
    let spec = new_tab_spec(tern, target_path, &brief_path)?;
    let output = run_command(spec).await.map_err(action_error)?;

    // The `new tab` JSON shape is not a contract: stdout is never trusted as proof. Only a fresh
    // inspect that binds the exact brief, cwd, shell and argv to one block authorizes a rename.
    let block_id = wait_for_brief_block(tern, target_path, &brief_path).await;
    let Some(block_id) = block_id else {
        // A nonzero exit or a timeout can still mean the daemon accepted the tab. Keep the brief
        // for a late shell, but bound its lifetime with an exact-path recovery.
        guard.keep();
        schedule_brief_cleanup(brief_path.clone());
        let reason = if output.timed_out {
            "Tern did not respond within the time limit"
        } else if output.overflow {
            "the Tern response exceeded the limit"
        } else if output.code != Some(0) {
            "Tern returned an error"
        } else {
            "Tern did not confirm block creation"
        };
        return Err(AppError::new(format!(
            "{reason}; no rename was performed. Check Tern before retrying; the temporary brief will be deleted automatically."
        )));
    };
    guard.keep();
    // The shell trap is the primary cleanup, but a confirmed block proves only that Tern
    // accepted the tab: if the shell never starts, the private brief would otherwise survive.
    // Reuse the same exact-path recovery as an indeterminate launch.
    schedule_brief_cleanup(brief_path.clone());

    let tab_name = format!("{} // {}", target_name, playbook.title());
    let rename = run_tern(
        tern,
        target_path,
        vec![
            "rename".to_string(),
            block_id.to_string(),
            tab_name,
        ],
        ACTION_TIMEOUT,
        ACTION_MAX_STDOUT,
    )
    .await;
    match rename {
        Ok(output) if output.code == Some(0) && !output.timed_out && !output.overflow => {}
        _ => {
            return Err(AppError::new(format!(
                "Tern tab created (block {block_id}) but the rename failed; check Tern before retrying."
            )));
        }
    }

    open_tern().await.map_err(|_| {
        AppError::new(format!(
            "Tern tab created (block {block_id}) but the Tern application could not be opened; check Tern before retrying."
        ))
    })
}

pub(super) fn new_tab_spec(
    tern: &Path,
    repository_path: &Path,
    brief_path: &Path,
) -> Result<CommandSpec, AppError> {
    let program = tern
        .to_str()
        .ok_or_else(|| AppError::new("Tern was not found; check PATH."))?;
    let cwd = repository_path
        .to_str()
        .ok_or_else(|| AppError::new("The repository path is not valid."))?;
    let brief = brief_path
        .to_str()
        .ok_or_else(|| AppError::new("The brief path is not valid."))?;
    let mut spec = CommandSpec::new(program, repository_path.to_path_buf());
    spec.args = vec![
        "new".to_string(),
        "tab".to_string(),
        "--cwd".to_string(),
        cwd.to_string(),
        "--keep-open".to_string(),
        "--json".to_string(),
        "--".to_string(),
        AGENT_SHELL.to_string(),
        "-lc".to_string(),
        AGENT_SCRIPT.to_string(),
        "_".to_string(),
        brief.to_string(),
        AGENT_TRIGGER.to_string(),
    ];
    spec.env = base_environment();
    spec.timeout = ACTION_TIMEOUT;
    spec.max_stdout = ACTION_MAX_STDOUT;
    spec.max_stderr = ACTION_MAX_STDERR;
    Ok(spec)
}

/// Proves which block belongs to this launch. The block must be live with its matching local,
/// non-exited pane, use the same canonical directory (pane cwd first), run zsh, and carry the
/// exact fixed argv with the brief at the expected position. Several different matching ids are
/// ambiguous and prove nothing.
pub(super) fn find_block_id_for_brief(
    json: &str,
    repository_path: &Path,
    brief: &str,
) -> Option<u64> {
    let inspect: InspectOutput = serde_json::from_str(json).ok()?;
    let expected_cwd = crate::platform::canonicalize_path(repository_path).ok()?;
    let panes: HashMap<u64, &InspectPane> = inspect
        .panes
        .iter()
        .filter_map(|pane| pane.pane.map(|id| (id, pane)))
        .collect();
    let expected_args = ["-lc", AGENT_SCRIPT, "_", brief, AGENT_TRIGGER];
    let mut found: Option<u64> = None;
    for session in &inspect.sessions {
        for tab in &session.tabs {
            for block in &tab.blocks {
                if !block.live || !block.exited.is_null() {
                    continue;
                }
                let Some(id) = block.id.filter(|id| is_valid_block_id(*id)) else {
                    continue;
                };
                // A launch proof needs the matching live local pane, exactly like telemetry.
                let Some(pane) = panes.get(&id) else {
                    continue;
                };
                if !pane.exited.is_null() || pane_is_remote(pane) {
                    continue;
                }
                if !block.program.as_deref().is_some_and(is_zsh_program) {
                    continue;
                }
                if block.args.len() != expected_args.len()
                    || block
                        .args
                        .iter()
                        .zip(expected_args)
                        .any(|(actual, expected)| actual != expected)
                {
                    continue;
                }
                // The pane's cwd is the process truth when Tern reports it; the block cwd is
                // only a fallback for older payloads.
                let cwd = pane
                    .cwd
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .or_else(|| {
                        block
                            .cwd
                            .as_deref()
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                    });
                let Some(cwd) = cwd else {
                    continue;
                };
                let Ok(canonical) = crate::platform::canonicalize_path(cwd) else {
                    continue;
                };
                if canonical != expected_cwd {
                    continue;
                }
                match found {
                    None => found = Some(id),
                    Some(existing) if existing == id => {}
                    Some(_) => return None,
                }
            }
        }
    }
    found
}

async fn wait_for_brief_block(
    tern: &Path,
    repository_path: &Path,
    brief_path: &Path,
) -> Option<u64> {
    let brief = brief_path.to_str()?;
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        if let Ok(stdout) = inspect_raw(tern, repository_path).await {
            if let Some(id) = find_block_id_for_brief(&stdout, repository_path, brief) {
                return Some(id);
            }
        }
    }
    None
}

fn sanitize_brief_inline(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "\\u{:04x}", c as u32);
            }
            '\\' | '`' | '*' | '_' | '{' | '}' | '[' | ']' | '(' | ')' | '#' | '+' | '.' | '!'
            | '|' | '>' | '~' | '-' => {
                out.push('\\');
                out.push(ch);
            }
            c => out.push(c),
        }
    }
    out
}

fn display_relative_repo(root: &Path, repository: &RepositorySummary) -> String {
    let path = Path::new(&repository.path);
    path.strip_prefix(root)
        .ok()
        .map(|relative| relative.to_string_lossy().into_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| repository.name.clone())
}

fn push_capped_list(lines: &mut Vec<String>, label: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    let shown: Vec<String> = items
        .iter()
        .take(MAX_BRIEF_LIST_ITEMS)
        .map(|item| sanitize_brief_inline(item))
        .collect();
    let suffix = if items.len() > MAX_BRIEF_LIST_ITEMS {
        format!(" (+{} more)", items.len() - MAX_BRIEF_LIST_ITEMS)
    } else {
        String::new()
    };
    lines.push(format!("- {label} ({}): {}{suffix}", items.len(), shown.join(", ")));
}

/// Builds a bounded, local, diff-free workspace summary injected into workspace-scoped briefs.
pub fn format_workspace_playbook_context(
    playbook: PlaybookId,
    root: &Path,
    repositories: &[RepositorySummary],
    non_git_folders: &[NonGitFolder],
    agents: &ActiveAgents,
) -> Option<String> {
    if !playbook.is_workspace_scoped() {
        return None;
    }
    let mut lines = Vec::new();
    match playbook {
        PlaybookId::AlignWorkspace => {
            let mut conflicts = Vec::new();
            let mut legacy_master = Vec::new();
            let mut behind = Vec::new();
            let mut detached = Vec::new();
            let mut dirty = Vec::new();
            let mut stale_branches = Vec::new();
            let mut missing_agents_doc = Vec::new();
            let mut agent_branches = 0usize;
            let mut linked_worktrees = 0usize;

            for repository in repositories {
                let rel = display_relative_repo(root, repository);
                if repository.conflicts > 0 || repository.error.is_some() {
                    conflicts.push(rel.clone());
                }
                if repository.hygiene.uses_legacy_master {
                    legacy_master.push(rel.clone());
                }
                if repository.hygiene.behind_upstream {
                    behind.push(format!("{rel} (-{})", repository.behind));
                }
                if repository.hygiene.has_detached_head {
                    detached.push(rel.clone());
                }
                if repository.staged > 0
                    || repository.unstaged > 0
                    || repository.untracked > 0
                    || repository.conflicts > 0
                {
                    dirty.push(rel.clone());
                }
                if repository.branches.merged_count > 0 || repository.branches.gone_count > 0 {
                    stale_branches.push(format!(
                        "{rel} (merged {}, gone {})",
                        repository.branches.merged_count, repository.branches.gone_count
                    ));
                }
                if !repository.hygiene.has_agents_doc {
                    missing_agents_doc.push(rel);
                }
                if repository.is_agent_branch {
                    agent_branches += 1;
                }
                if repository.is_worktree {
                    linked_worktrees += 1;
                }
            }

            let unversioned_agent_folders: Vec<String> = agents
                .unversioned_sessions
                .iter()
                .map(|session| format!("{} ({})", session.folder_name, session.harness.label()))
                .collect();

            lines.push(format!(
                "- Repositories: {} (modified {}, agent branches {}, linked worktrees {}, active agent sessions {})",
                repositories.len(),
                dirty.len(),
                agent_branches,
                linked_worktrees,
                agents.sessions.len()
            ));
            lines.push(format!(
                "- Unversioned top-level folders: {} (with live agents: {})",
                non_git_folders.len(),
                agents.unversioned_sessions.len()
            ));
            push_capped_list(&mut lines, "Conflicts or errors", &conflicts);
            push_capped_list(&mut lines, "Legacy master", &legacy_master);
            push_capped_list(&mut lines, "Behind upstream", &behind);
            push_capped_list(&mut lines, "Detached HEAD", &detached);
            push_capped_list(
                &mut lines,
                "Unversioned folders with live agents",
                &unversioned_agent_folders,
            );
            push_capped_list(&mut lines, "Modified", &dirty);
            push_capped_list(&mut lines, "Stale branches", &stale_branches);
            push_capped_list(&mut lines, "Missing AGENTS.md", &missing_agents_doc);
        }
        PlaybookId::InitStandardizedRepo => {
            lines.push(format!("- Tracked Git repositories: {}", repositories.len()));
            let live_paths: HashSet<&str> = agents
                .unversioned_sessions
                .iter()
                .map(|session| session.folder_path.as_str())
                .collect();
            let folders: Vec<String> = non_git_folders
                .iter()
                .map(|folder| {
                    if live_paths.contains(folder.path.as_str()) {
                        format!("{} (live agent)", folder.name)
                    } else {
                        folder.name.clone()
                    }
                })
                .collect();
            if folders.is_empty() {
                lines.push("- Unversioned top-level folders: none".to_string());
            } else {
                push_capped_list(&mut lines, "Unversioned top-level folders", &folders);
            }
        }
        _ => return None,
    }
    Some(lines.join("\n"))
}

pub(super) fn brief_markdown(
    playbook: PlaybookId,
    target_name: &str,
    target_path: &Path,
    custom_prompt: Option<&str>,
    workspace_context: Option<&str>,
) -> String {
    let prompt = custom_prompt
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("No additional request.");
    let target_label = if playbook.is_workspace_scoped() {
        "Workspace root"
    } else {
        "Repository"
    };
    let context_block = workspace_context
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| format!("\n## Workspace summary\n{value}\n"))
        .unwrap_or_default();
    format!(
        "# Playbook brief — {title}\n\
         \n\
         ## Objective\n\
         {objective}\n\
         \n\
         ## Context\n\
         - {target_label}: {target_name}\n\
         - Path: `{path}`\n\
         - Playbook: `{playbook}`\n\
         - Harness: `omp`\n\
         \n\
         ## Constraints\n\
         - Start with inspection and planning only: do not modify any file, branch, or remote state.\n\
         - Any local or remote change requires separate and explicit authorization from the Operator.\n\
         - Do not propose or run any `git push`, reset, rebase, or deletion without explicit instruction.\n\
         - Do not disclose or copy any secret, token, key, or environment file.\n\
         \n\
         ## Validation\n\
         {validation}\n\
         {context_block}\
         \n\
         ## Custom request\n\
         {prompt}\n",
        title = playbook.title(),
        objective = playbook.objective(),
        target_name = sanitize_brief_inline(target_name),
        path = target_path.display(),
        playbook = playbook.id(),
        validation = playbook.validation(),
    )
}

fn write_brief(
    playbook: PlaybookId,
    target_name: &str,
    target_path: &Path,
    custom_prompt: Option<&str>,
    workspace_context: Option<&str>,
) -> Result<PathBuf, AppError> {
    let directory = crate::platform::temp_dir();
    let content = brief_markdown(
        playbook,
        target_name,
        target_path,
        custom_prompt,
        workspace_context,
    );
    write_brief_in(&directory, &content)
}

pub(super) fn write_brief_in(directory: &Path, content: &str) -> Result<PathBuf, AppError> {
    let mut file = tempfile::Builder::new()
        .prefix("ro-playbook-")
        .suffix(".md")
        .tempfile_in(directory)
        .map_err(|_| AppError::new("Could not create the playbook brief."))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|_| AppError::new("Could not secure the playbook brief."))?;
    }
    file.write_all(content.as_bytes())
        .map_err(|_| AppError::new("Could not write the playbook brief."))?;
    file.flush()
        .map_err(|_| AppError::new("Could not write the playbook brief."))?;
    let (_file, path) = file
        .keep()
        .map_err(|_| AppError::new("Could not persist the playbook brief."))?;
    Ok(path)
}

pub(super) struct BriefGuard {
    path: PathBuf,
    keep: bool,
}

impl BriefGuard {
    pub(super) fn new(path: PathBuf) -> Self {
        Self { path, keep: false }
    }

    fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for BriefGuard {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// A confirmed launch leaves cleanup to the shell trap. When the outcome is indeterminate the
/// brief must survive long enough for a late shell to read it, but never forever: remove this
/// exact path only, never scan the directory for other sessions or users.
fn schedule_brief_cleanup(path: PathBuf) {
    schedule_brief_cleanup_after(path, BRIEF_RECOVERY_DELAY);
}

pub(super) fn schedule_brief_cleanup_after(path: PathBuf, delay: Duration) {
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        let _ = fs::remove_file(&path);
    });
}
