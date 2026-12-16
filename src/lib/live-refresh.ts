import type {
  DiffMode,
  DiffResult,
  DirectoryListing,
  FilePreview,
  LocalBranchInfo,
  RepositoryDetail,
  RepositorySummary,
} from "@/lib/contracts";
import {
  defaultModeFor,
  filesForMode,
  firstPathForMode,
} from "@/lib/format";

export function defaultCompareRefFor(
  refs: readonly string[],
  branch: string,
  upstream: string | null,
): string | null {
  if (upstream !== null && refs.includes(upstream)) {
    return upstream;
  }
  const base = refs.find(
    (ref) => (ref === "main" || ref === "origin/main") && ref !== branch,
  );
  if (base) {
    return base;
  }
  return refs.find((ref) => ref !== branch) ?? refs[0] ?? null;
}

export function isSameDiffResult(
  left: DiffResult | null,
  right: DiffResult | null,
): boolean {
  if (left === right) {
    return true;
  }
  if (left === null || right === null) {
    return false;
  }
  return (
    left.binary === right.binary &&
    left.truncated === right.truncated &&
    left.patch === right.patch
  );
}

export function isSameFilePreview(
  left: FilePreview | null,
  right: FilePreview | null,
): boolean {
  if (left === right) {
    return true;
  }
  if (left === null || right === null) {
    return false;
  }
  return (
    left.path === right.path &&
    left.sizeBytes === right.sizeBytes &&
    left.binary === right.binary &&
    left.truncated === right.truncated &&
    left.sensitive === right.sensitive &&
    left.content === right.content
  );
}

export function isSameDirectoryListing(
  left: DirectoryListing | undefined,
  right: DirectoryListing,
): boolean {
  if (left === undefined) {
    return false;
  }
  if (
    left.path !== right.path ||
    left.truncated !== right.truncated ||
    left.entries.length !== right.entries.length
  ) {
    return false;
  }
  for (let index = 0; index < left.entries.length; index += 1) {
    const a = left.entries[index];
    const b = right.entries[index];
    if (
      !a ||
      !b ||
      a.name !== b.name ||
      a.path !== b.path ||
      a.kind !== b.kind ||
      a.sizeBytes !== b.sizeBytes ||
      a.dimmed !== b.dimmed ||
      a.sensitive !== b.sensitive
    ) {
      return false;
    }
  }
  return true;
}

export function branchesHeadSignature(
  branches: readonly LocalBranchInfo[] | undefined,
): string {
  if (!branches || branches.length === 0) {
    return "";
  }
  return branches
    .map((branch) => `${branch.name}:${branch.shortHash}`)
    .join("\0");
}

/**
 * Fingerprint of every local repository input that can change a `ref...HEAD`
 * Compare diff. Pure working-tree edits leave this fingerprint untouched.
 */
export function compareContextFingerprint(detail: RepositoryDetail): string {
  return [
    detail.repository.branch,
    detail.repository.upstream ?? "",
    String(detail.repository.ahead),
    String(detail.repository.behind),
    detail.repository.lastFetch ?? "",
    detail.commits.recent[0]?.hash ?? "",
    detail.refs.join("\0"),
    branchesHeadSignature(detail.branches),
  ].join("\x1f");
}

/**
 * Detects whether a repository's summary changed across a workspace snapshot so
 * a background full rescan triggered by another repository does not churn the
 * currently inspected repository.
 */
export function repositorySummaryChanged(
  previous: RepositorySummary | undefined,
  next: RepositorySummary | undefined,
): boolean {
  if (previous === next) {
    return false;
  }
  if (previous === undefined || next === undefined) {
    return true;
  }
  return (
    previous.branch !== next.branch ||
    previous.upstream !== next.upstream ||
    previous.ahead !== next.ahead ||
    previous.behind !== next.behind ||
    previous.staged !== next.staged ||
    previous.unstaged !== next.unstaged ||
    previous.untracked !== next.untracked ||
    previous.conflicts !== next.conflicts ||
    previous.additions !== next.additions ||
    previous.deletions !== next.deletions ||
    previous.lastFetch !== next.lastFetch ||
    previous.error !== next.error ||
    previous.isAgentBranch !== next.isAgentBranch ||
    previous.isWorktree !== next.isWorktree ||
    previous.submoduleCount !== next.submoduleCount ||
    (previous.stashCount ?? 0) !== (next.stashCount ?? 0) ||
    previous.activity?.firstObservedAt !== next.activity?.firstObservedAt ||
    previous.activity?.lastChangedAt !== next.activity?.lastChangedAt ||
    previous.localModificationEstimate?.at !==
      next.localModificationEstimate?.at ||
    previous.localModificationEstimate?.partial !==
      next.localModificationEstimate?.partial ||
    previous.branches?.localCount !== next.branches?.localCount ||
    previous.branches?.mergedCount !== next.branches?.mergedCount ||
    previous.branches?.goneCount !== next.branches?.goneCount ||
    previous.submodules?.dirty !== next.submodules?.dirty ||
    previous.submodules?.drifted !== next.submodules?.drifted ||
    previous.submodules?.uninitialized !== next.submodules?.uninitialized ||
    previous.hygiene.usesLegacyMaster !== next.hygiene.usesLegacyMaster ||
    previous.hygiene.behindUpstream !== next.hygiene.behindUpstream ||
    previous.hygiene.hasDetachedHead !== next.hygiene.hasDetachedHead ||
    previous.hygiene.canFastForward !== next.hygiene.canFastForward ||
    previous.hygiene.hasAgentsDoc !== next.hygiene.hasAgentsDoc ||
    previous.worktrees.length !== next.worktrees.length ||
    worktreeOverlapSignature(previous.worktreeOverlaps) !==
      worktreeOverlapSignature(next.worktreeOverlaps) ||
    (previous.warnings?.join("\0") ?? "") !== (next.warnings?.join("\0") ?? "")
  );
}

function worktreeOverlapSignature(
  overlaps: RepositorySummary["worktreeOverlaps"],
): string {
  if (!overlaps || overlaps.length === 0) {
    return "";
  }
  return overlaps
    .map(
      (item) =>
        `${item.siblingId}:${item.siblingBranch}:${item.totalPaths}:${item.paths.join(",")}`,
    )
    .join("\0");
}

export type ReconciledDetailSelection = {
  nextMode: DiffMode;
  nextPath: string | null;
  nextCompareRef: string | null;
  resetDiff: boolean;
  resetBranchDiff: boolean;
  reloadDiff: boolean;
  reloadBranchDiff: boolean;
};

/**
 * Reconciles active Files-tab mode, selected path, and diff reload intent when
 * a newer `RepositoryDetail` arrives for the same repository.
 */
export function reconcileSameRepoDetail({
  previousDetail,
  nextDetail,
  mode,
  diffPath,
  compareRef,
}: {
  previousDetail: RepositoryDetail | null;
  nextDetail: RepositoryDetail;
  mode: DiffMode;
  diffPath: string | null;
  compareRef: string | null;
}): ReconciledDetailSelection {
  if (mode === "compare") {
    if (compareRef === null || !nextDetail.refs.includes(compareRef)) {
      const nextCompareRef = defaultCompareRefFor(
        nextDetail.refs,
        nextDetail.repository.branch,
        nextDetail.repository.upstream,
      );
      return {
        nextMode: mode,
        nextPath: null,
        nextCompareRef,
        resetDiff: true,
        resetBranchDiff: true,
        reloadDiff: false,
        reloadBranchDiff: nextCompareRef !== null,
      };
    }

    const compareChanged =
      previousDetail === null ||
      compareContextFingerprint(previousDetail) !==
        compareContextFingerprint(nextDetail);
    return {
      nextMode: mode,
      nextPath: diffPath,
      nextCompareRef: compareRef,
      resetDiff: false,
      resetBranchDiff: false,
      reloadDiff: compareChanged && diffPath !== null,
      reloadBranchDiff: compareChanged,
    };
  }

  const available = filesForMode(nextDetail.files, mode);

  if (diffPath === null) {
    if (available.length > 0) {
      return {
        nextMode: mode,
        nextPath: available[0]?.path ?? null,
        nextCompareRef: compareRef,
        resetDiff: true,
        resetBranchDiff: false,
        reloadDiff: true,
        reloadBranchDiff: false,
      };
    }

    // Transition from completely clean to dirty in another mode (for example
    // new untracked files created by an agent while viewing empty Unstaged).
    if (
      previousDetail !== null &&
      previousDetail.files.length === 0 &&
      nextDetail.files.length > 0
    ) {
      const nextMode = defaultModeFor(nextDetail.repository);
      const nextPath = firstPathForMode(nextDetail.files, nextMode);
      return {
        nextMode,
        nextPath,
        nextCompareRef: compareRef,
        resetDiff: true,
        resetBranchDiff: false,
        reloadDiff: nextPath !== null,
        reloadBranchDiff: false,
      };
    }

    return {
      nextMode: mode,
      nextPath: null,
      nextCompareRef: compareRef,
      resetDiff: false,
      resetBranchDiff: false,
      reloadDiff: false,
      reloadBranchDiff: false,
    };
  }

  if (!available.some((file) => file.path === diffPath)) {
    const nextPath = available[0]?.path ?? null;
    return {
      nextMode: mode,
      nextPath,
      nextCompareRef: compareRef,
      resetDiff: true,
      resetBranchDiff: false,
      reloadDiff: nextPath !== null,
      reloadBranchDiff: false,
    };
  }

  // Same file still exists in the current mode: refresh silently in place
  // (stale-while-revalidate) so scroll position and selection survive.
  return {
    nextMode: mode,
    nextPath: diffPath,
    nextCompareRef: compareRef,
    resetDiff: false,
    resetBranchDiff: false,
    reloadDiff: true,
    reloadBranchDiff: false,
  };
}
