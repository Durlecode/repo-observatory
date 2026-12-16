use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use crate::contracts::{FileChange, RepositorySummary, WorktreeOverlap};

pub const MAX_TRACKED_CHANGED_PATHS: usize = 512;
pub const MAX_OVERLAP_PATHS_PER_SIBLING: usize = 12;

/// Extracts a bounded, deduplicated, sorted list of relative file paths currently modified in a
/// repository (including `previous_path` for renames so a rename colliding with a sibling worktree
/// edit on the original path is still surfaced).
pub fn extract_changed_paths(files: &[FileChange]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for file in files {
        if !(file.staged || file.unstaged || file.untracked || file.conflicted) {
            continue;
        }
        set.insert(file.path.clone());
        if let Some(previous) = &file.previous_path {
            set.insert(previous.clone());
        }
        if set.len() >= MAX_TRACKED_CHANGED_PATHS {
            break;
        }
    }
    set.into_iter().take(MAX_TRACKED_CHANGED_PATHS).collect()
}

/// Computes symmetric cross-worktree modified-path overlaps for repositories sharing the exact
/// same canonical Git `common_dir`. Single-checkout repositories incur zero intersection work.
pub fn attach_worktree_overlaps(
    summaries: &mut [RepositorySummary],
    common_dirs: &HashMap<String, PathBuf>,
    changed_paths: &HashMap<String, Vec<String>>,
) {
    let mut families: HashMap<&PathBuf, Vec<usize>> = HashMap::new();
    for (index, summary) in summaries.iter_mut().enumerate() {
        summary.worktree_overlaps.clear();
        if summary.error.is_some() {
            continue;
        }
        if let Some(common_dir) = common_dirs.get(&summary.id) {
            families.entry(common_dir).or_default().push(index);
        }
    }

    for indices in families.values() {
        if indices.len() < 2 {
            continue;
        }
        for left_pos in 0..indices.len() {
            let left_idx = indices[left_pos];
            let left_id = summaries[left_idx].id.clone();
            let Some(left_paths) = changed_paths.get(&left_id) else {
                continue;
            };
            if left_paths.is_empty() {
                continue;
            }
            for right_pos in (left_pos + 1)..indices.len() {
                let right_idx = indices[right_pos];
                let right_id = summaries[right_idx].id.clone();
                let Some(right_paths) = changed_paths.get(&right_id) else {
                    continue;
                };
                if right_paths.is_empty() {
                    continue;
                }

                let shared = intersect_sorted(left_paths, right_paths);
                if shared.is_empty() {
                    continue;
                }
                let total_paths = shared.len();
                let capped: Vec<String> = shared
                    .into_iter()
                    .take(MAX_OVERLAP_PATHS_PER_SIBLING)
                    .collect();

                let left_overlap = WorktreeOverlap {
                    sibling_id: summaries[right_idx].id.clone(),
                    sibling_name: summaries[right_idx].name.clone(),
                    sibling_branch: summaries[right_idx].branch.clone(),
                    paths: capped.clone(),
                    total_paths,
                };
                let right_overlap = WorktreeOverlap {
                    sibling_id: summaries[left_idx].id.clone(),
                    sibling_name: summaries[left_idx].name.clone(),
                    sibling_branch: summaries[left_idx].branch.clone(),
                    paths: capped,
                    total_paths,
                };
                summaries[left_idx].worktree_overlaps.push(left_overlap);
                summaries[right_idx].worktree_overlaps.push(right_overlap);
            }
        }

        for &idx in indices {
            summaries[idx].worktree_overlaps.sort_by(|left, right| {
                right
                    .total_paths
                    .cmp(&left.total_paths)
                    .then_with(|| left.sibling_name.cmp(&right.sibling_name))
                    .then_with(|| left.sibling_id.cmp(&right.sibling_id))
            });
        }
    }
}

fn intersect_sorted(left: &[String], right: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    let (mut i, mut j) = (0_usize, 0_usize);
    while i < left.len() && j < right.len() {
        match left[i].cmp(&right[j]) {
            std::cmp::Ordering::Equal => {
                result.push(left[i].clone());
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{BranchHygieneSummary, RepositoryHygiene, SubmoduleHygieneSummary};

    fn stub_summary(id: &str, name: &str, branch: &str) -> RepositorySummary {
        RepositorySummary {
            id: id.to_string(),
            name: name.to_string(),
            path: format!("/tmp/{name}"),
            branch: branch.to_string(),
            upstream: None,
            ahead: 0,
            behind: 0,
            staged: 0,
            unstaged: 1,
            untracked: 0,
            conflicts: 0,
            additions: 1,
            deletions: 0,
            last_fetch: None,
            error: None,
            activity: None,
            local_modification_estimate: None,
            warnings: Vec::new(),
            is_agent_branch: branch.starts_with("agent/"),
            is_worktree: false,
            worktrees: Vec::new(),
            hygiene: RepositoryHygiene::default(),
            branches: BranchHygieneSummary::default(),
            submodule_count: 0,
            submodules: SubmoduleHygieneSummary::default(),
            stash_count: 0,
            worktree_overlaps: Vec::new(),
        }
    }

    fn stub_file(path: &str, previous_path: Option<&str>) -> FileChange {
        FileChange {
            path: path.to_string(),
            previous_path: previous_path.map(ToString::to_string),
            status: "M".to_string(),
            staged: false,
            unstaged: true,
            untracked: false,
            conflicted: false,
            additions: 1,
            deletions: 0,
        }
    }

    #[test]
    fn overlaps_require_shared_common_dir_and_surface_symmetrically() {
        let mut summaries = vec![
            stub_summary("a", "ledger-core", "agent/billing"),
            stub_summary("b", "ledger-core-wt-rounding", "agent/rounding"),
            stub_summary("c", "other-repo", "main"),
        ];
        let shared = PathBuf::from("/tmp/ledger-core/.git");
        let other = PathBuf::from("/tmp/other-repo/.git");
        let common_dirs = HashMap::from([
            ("a".to_string(), shared.clone()),
            ("b".to_string(), shared),
            ("c".to_string(), other),
        ]);
        let changed_paths = HashMap::from([
            (
                "a".to_string(),
                extract_changed_paths(&[
                    stub_file("src/billing/rounding.rs", None),
                    stub_file("src/billing/invoice.rs", None),
                ]),
            ),
            (
                "b".to_string(),
                extract_changed_paths(&[
                    stub_file("src/billing/rounding_v2.rs", Some("src/billing/rounding.rs")),
                    stub_file("README.md", None),
                ]),
            ),
            (
                "c".to_string(),
                extract_changed_paths(&[
                    stub_file("src/billing/rounding.rs", None),
                    stub_file("README.md", None),
                ]),
            ),
        ]);

        attach_worktree_overlaps(&mut summaries, &common_dirs, &changed_paths);

        assert_eq!(summaries[0].worktree_overlaps.len(), 1);
        assert_eq!(summaries[0].worktree_overlaps[0].sibling_id, "b");
        assert_eq!(
            summaries[0].worktree_overlaps[0].paths,
            vec!["src/billing/rounding.rs"]
        );
        assert_eq!(summaries[0].worktree_overlaps[0].total_paths, 1);

        assert_eq!(summaries[1].worktree_overlaps.len(), 1);
        assert_eq!(summaries[1].worktree_overlaps[0].sibling_id, "a");
        assert_eq!(
            summaries[1].worktree_overlaps[0].paths,
            vec!["src/billing/rounding.rs"]
        );

        // Unrelated repository editing the same relative path never collides.
        assert!(summaries[2].worktree_overlaps.is_empty());
    }

    #[test]
    fn overlaps_cap_paths_while_preserving_exact_total_count() {
        let mut summaries = vec![
            stub_summary("a", "core", "main"),
            stub_summary("b", "core-wt", "agent/refactor"),
        ];
        let shared = PathBuf::from("/tmp/core/.git");
        let common_dirs = HashMap::from([
            ("a".to_string(), shared.clone()),
            ("b".to_string(), shared),
        ]);
        let many: Vec<FileChange> = (0..18)
            .map(|i| stub_file(&format!("src/file_{i:02}.rs"), None))
            .collect();
        let extracted = extract_changed_paths(&many);
        let changed_paths = HashMap::from([
            ("a".to_string(), extracted.clone()),
            ("b".to_string(), extracted),
        ]);

        attach_worktree_overlaps(&mut summaries, &common_dirs, &changed_paths);

        assert_eq!(
            summaries[0].worktree_overlaps[0].paths.len(),
            MAX_OVERLAP_PATHS_PER_SIBLING
        );
        assert_eq!(summaries[0].worktree_overlaps[0].total_paths, 18);
    }
}
