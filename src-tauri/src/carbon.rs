use std::collections::HashMap;
use std::path::Path;

use crate::contracts::{CarbonDiffResult, DiffResult};
use crate::error::AppError;
use crate::git;
use crate::metadata::GitMetadata;

#[derive(Default)]
struct PatchLineProfile<'a> {
    added: HashMap<&'a str, usize>,
    removed: HashMap<&'a str, usize>,
    added_count: usize,
    removed_count: usize,
}

fn parse_patch_profile(patch: &str) -> PatchLineProfile<'_> {
    let mut profile = PatchLineProfile::default();
    let mut in_hunk = false;
    for raw in patch.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.starts_with("@@ ") {
            in_hunk = true;
            continue;
        }
        if line.starts_with("diff --git ")
            || line.starts_with("+++ ")
            || line.starts_with("--- ")
        {
            in_hunk = false;
            continue;
        }
        if !in_hunk {
            continue;
        }
        if let Some(body) = line.strip_prefix('+') {
            *profile.added.entry(body).or_insert(0) += 1;
            profile.added_count += 1;
        } else if let Some(body) = line.strip_prefix('-') {
            *profile.removed.entry(body).or_insert(0) += 1;
            profile.removed_count += 1;
        }
    }
    profile
}

/// Computes an exact, strictly conservative "carbon paper" projection comparing
/// `HEAD -> index` (staged), `index -> worktree` (unstaged), and `HEAD -> worktree` (net).
///
/// Only exact matching inverse text lines confirmed by the net diff reduction are counted as
/// cancelled; binary files, truncated patches, and conflicts remain explicitly indeterminate.
pub fn analyze_carbon_patches(
    staged: &DiffResult,
    unstaged: &DiffResult,
    net: &DiffResult,
) -> CarbonDiffResult {
    if staged.binary
        || unstaged.binary
        || net.binary
        || staged.truncated
        || unstaged.truncated
        || net.truncated
    {
        return CarbonDiffResult {
            net_diff: net.clone(),
            staged_added: 0,
            staged_removed: 0,
            unstaged_added: 0,
            unstaged_removed: 0,
            net_added: 0,
            net_removed: 0,
            cancelled_lines: 0,
            fully_cancelled: false,
            indeterminate: true,
        };
    }

    let staged_profile = parse_patch_profile(&staged.patch);
    let unstaged_profile = parse_patch_profile(&unstaged.patch);
    let net_profile = parse_patch_profile(&net.patch);

    let mut inverse_matches = 0_usize;
    for (line, staged_count) in &staged_profile.added {
        if let Some(unstaged_del) = unstaged_profile.removed.get(line) {
            inverse_matches += (*staged_count).min(*unstaged_del);
        }
    }
    for (line, staged_count) in &staged_profile.removed {
        if let Some(unstaged_add) = unstaged_profile.added.get(line) {
            inverse_matches += (*staged_count).min(*unstaged_add);
        }
    }

    let staged_total = staged_profile.added_count + staged_profile.removed_count;
    let unstaged_total = unstaged_profile.added_count + unstaged_profile.removed_count;
    let net_total = net_profile.added_count + net_profile.removed_count;
    // Each truly cancelled edit contributes +1 in staged and +1 in unstaged, and 0 in net.
    let net_confirmed_bound = (staged_total + unstaged_total).saturating_sub(net_total) / 2;
    let cancelled_lines = inverse_matches.min(net_confirmed_bound);

    let fully_cancelled = net.patch.trim().is_empty()
        && !staged.patch.trim().is_empty()
        && !unstaged.patch.trim().is_empty();

    CarbonDiffResult {
        net_diff: net.clone(),
        staged_added: staged_profile.added_count,
        staged_removed: staged_profile.removed_count,
        unstaged_added: unstaged_profile.added_count,
        unstaged_removed: unstaged_profile.removed_count,
        net_added: net_profile.added_count,
        net_removed: net_profile.removed_count,
        cancelled_lines,
        fully_cancelled,
        indeterminate: false,
    }
}

/// Strictly read-only on-demand carbon diff for a single file path inside `repo`.
pub async fn file_carbon_diff(
    repo: &Path,
    metadata: Option<&GitMetadata>,
    file_path: &str,
) -> Result<CarbonDiffResult, AppError> {
    let relative = git::resolve_repository_path(repo, metadata, file_path).await?;
    if git::has_unmerged_entries(repo, metadata, Some(&relative)).await? {
        return Ok(CarbonDiffResult {
            net_diff: DiffResult {
                patch: String::new(),
                binary: false,
                truncated: false,
            },
            staged_added: 0,
            staged_removed: 0,
            unstaged_added: 0,
            unstaged_removed: 0,
            net_added: 0,
            net_removed: 0,
            cancelled_lines: 0,
            fully_cancelled: false,
            indeterminate: true,
        });
    }
    if git::ensure_head_commit(repo, metadata).await.is_err() {
        return Ok(CarbonDiffResult {
            net_diff: DiffResult {
                patch: String::new(),
                binary: false,
                truncated: false,
            },
            staged_added: 0,
            staged_removed: 0,
            unstaged_added: 0,
            unstaged_removed: 0,
            net_added: 0,
            net_removed: 0,
            cancelled_lines: 0,
            fully_cancelled: false,
            indeterminate: true,
        });
    }

    let staged_args = [
        "diff",
        "--cached",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--patch",
        "--ignore-submodules=all",
        "--",
        relative.as_str(),
    ];
    let unstaged_args = [
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--patch",
        "--ignore-submodules=all",
        "--",
        relative.as_str(),
    ];
    let net_args = [
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--patch",
        "--ignore-submodules=all",
        "HEAD",
        "--",
        relative.as_str(),
    ];

    let (staged, unstaged, net) = tokio::join!(
        git::diff_result_from(repo, metadata, &staged_args, false),
        git::diff_result_from(repo, metadata, &unstaged_args, false),
        git::diff_result_from(repo, metadata, &net_args, false),
    );
    Ok(analyze_carbon_patches(&staged?, &unstaged?, &net?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_diff(patch: &str) -> DiffResult {
        DiffResult {
            patch: patch.to_string(),
            binary: false,
            truncated: false,
        }
    }

    #[test]
    fn detects_fully_cancelled_staged_changes_reverted_on_disk() {
        let staged = text_diff(
            "diff --git a/auth.ts b/auth.ts\n--- a/auth.ts\n+++ b/auth.ts\n@@ -1,2 +1,2 @@\n-const strict = true;\n+const strict = false;\n export { strict };\n",
        );
        let unstaged = text_diff(
            "diff --git a/auth.ts b/auth.ts\n--- a/auth.ts\n+++ b/auth.ts\n@@ -1,2 +1,2 @@\n-const strict = false;\n+const strict = true;\n export { strict };\n",
        );
        let net = text_diff("");

        let result = analyze_carbon_patches(&staged, &unstaged, &net);
        assert!(!result.indeterminate);
        assert!(result.fully_cancelled);
        assert_eq!(result.cancelled_lines, 2);
        assert_eq!(result.staged_added, 1);
        assert_eq!(result.staged_removed, 1);
        assert_eq!(result.net_added, 0);
        assert_eq!(result.net_removed, 0);
    }

    #[test]
    fn detects_partial_cancellation_leaving_remaining_net_change() {
        let staged = text_diff(
            "diff --git a/auth.ts b/auth.ts\n--- a/auth.ts\n+++ b/auth.ts\n@@ -1,2 +1,4 @@\n const a = 1;\n+const b = 2;\n+const c = 3;\n",
        );
        let unstaged = text_diff(
            "diff --git a/auth.ts b/auth.ts\n--- a/auth.ts\n+++ b/auth.ts\n@@ -1,4 +1,3 @@\n const a = 1;\n-const b = 2;\n const c = 3;\n",
        );
        let net = text_diff(
            "diff --git a/auth.ts b/auth.ts\n--- a/auth.ts\n+++ b/auth.ts\n@@ -1,2 +1,3 @@\n const a = 1;\n+const c = 3;\n",
        );

        let result = analyze_carbon_patches(&staged, &unstaged, &net);
        assert!(!result.indeterminate);
        assert!(!result.fully_cancelled);
        assert_eq!(result.cancelled_lines, 1);
        assert_eq!(result.net_added, 1);
        assert_eq!(result.net_removed, 0);
    }

    #[test]
    fn marks_binary_or_truncated_diffs_as_indeterminate() {
        let staged = DiffResult {
            patch: "Binary files a/img.png and b/img.png differ\n".to_string(),
            binary: true,
            truncated: false,
        };
        let unstaged = text_diff("");
        let net = text_diff("");
        let result = analyze_carbon_patches(&staged, &unstaged, &net);
        assert!(result.indeterminate);
        assert_eq!(result.cancelled_lines, 0);
        assert!(!result.fully_cancelled);
    }
}
