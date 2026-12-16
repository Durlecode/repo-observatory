import type {
  ActiveAgentSession,
  RepoRemoteSnapshot,
  RepositorySummary,
} from "@/lib/contracts";

export type TombaughEntry = {
  id: string;
  branch: string;
  headHash: string | null;
  ahead: number;
  behind: number;
  staged: number;
  unstaged: number;
  untracked: number;
  conflicts: number;
  worktreesCount: number;
  stashCount: number;
  overlapCount: number;
  ciStatus: string | null;
  openRequestsCount: number;
  activeAgents: number;
  summary: RepositorySummary;
};

/**
 * In-memory voluntary reference snapshot for the Tombaugh blink comparator.
 * Holds structured observations (never screenshots) so the Radar can flip
 * cleanly back to the pinned fleet geometry without layout shift.
 */
export type TombaughBaseline = {
  capturedAt: string;
  root: string | null;
  /** Spatially locked repository order at capture time. */
  order: string[];
  entries: Record<string, TombaughEntry>;
};

export type TombaughDeltaKind = "unchanged" | "changed" | "added";

export type TombaughDelta = {
  kind: TombaughDeltaKind;
  chips: string[];
};

export type TombaughComparison = {
  deltas: Map<string, TombaughDelta>;
  changedCount: number;
  addedCount: number;
  removedIds: string[];
};

function mainHeadHash(repository: RepositorySummary): string | null {
  const mainWorktree =
    repository.worktrees.find((wt) => wt.path === repository.path) ??
    repository.worktrees[0];
  return mainWorktree?.head ? mainWorktree.head.slice(0, 12) : null;
}

function dirtyFileCount(repository: RepositorySummary): number {
  return (
    repository.staged +
    repository.unstaged +
    repository.untracked +
    repository.conflicts
  );
}

function overlapPathCount(repository: RepositorySummary): number {
  return (repository.worktreeOverlaps ?? []).reduce(
    (sum, overlap) => sum + overlap.totalPaths,
    0,
  );
}

export function captureTombaughBaseline(
  repositories: readonly RepositorySummary[],
  remoteById: ReadonlyMap<string, RepoRemoteSnapshot>,
  sessionsByRepo: ReadonlyMap<string, ActiveAgentSession[]>,
  root: string | null,
  capturedAt: string = new Date().toISOString(),
): TombaughBaseline {
  const order: string[] = [];
  const entries: Record<string, TombaughEntry> = {};

  for (const repository of repositories) {
    order.push(repository.id);
    const remote = remoteById.get(repository.id);
    entries[repository.id] = {
      id: repository.id,
      branch: repository.branch,
      headHash: mainHeadHash(repository),
      ahead: repository.ahead,
      behind: repository.behind,
      staged: repository.staged,
      unstaged: repository.unstaged,
      untracked: repository.untracked,
      conflicts: repository.conflicts,
      worktreesCount: repository.worktrees.length,
      stashCount: repository.stashCount ?? 0,
      overlapCount: overlapPathCount(repository),
      ciStatus: remote?.forge?.defaultBranchCi?.status ?? null,
      openRequestsCount: remote?.forge?.openRequests.length ?? 0,
      activeAgents: sessionsByRepo.get(repository.id)?.length ?? 0,
      summary: repository,
    };
  }

  return { capturedAt, root, order, entries };
}

export function compareWithTombaughBaseline(
  baseline: TombaughBaseline,
  repositories: readonly RepositorySummary[],
  remoteById: ReadonlyMap<string, RepoRemoteSnapshot>,
  sessionsByRepo: ReadonlyMap<string, ActiveAgentSession[]>,
): TombaughComparison {
  const deltas = new Map<string, TombaughDelta>();
  const currentIds = new Set<string>();
  let changedCount = 0;
  let addedCount = 0;

  for (const repository of repositories) {
    currentIds.add(repository.id);
    const previous = baseline.entries[repository.id];
    if (!previous) {
      addedCount += 1;
      deltas.set(repository.id, { kind: "added", chips: ["new"] });
      continue;
    }

    const chips: string[] = [];
    if (previous.branch !== repository.branch) {
      chips.push("branch");
    }

    const nextHead = mainHeadHash(repository);
    if (
      previous.headHash !== null &&
      nextHead !== null &&
      previous.headHash !== nextHead
    ) {
      chips.push("HEAD");
    } else if (
      previous.ahead !== repository.ahead ||
      previous.behind !== repository.behind
    ) {
      chips.push("sync");
    }

    const prevDirty =
      previous.staged +
      previous.unstaged +
      previous.untracked +
      previous.conflicts;
    const nextDirty = dirtyFileCount(repository);
    if (prevDirty !== nextDirty) {
      if (nextDirty === 0) {
        chips.push("clean");
      } else {
        const diff = nextDirty - prevDirty;
        chips.push(diff > 0 ? `+${diff}f` : `${diff}f`);
      }
    } else if (
      previous.staged !== repository.staged ||
      previous.conflicts !== repository.conflicts
    ) {
      chips.push(previous.conflicts !== repository.conflicts ? "conflict" : "idx");
    }

    if (previous.worktreesCount !== repository.worktrees.length) {
      const wtDiff = repository.worktrees.length - previous.worktreesCount;
      chips.push(wtDiff > 0 ? `+${wtDiff} wt` : `${wtDiff} wt`);
    }

    const nextOverlaps = overlapPathCount(repository);
    if (previous.overlapCount !== nextOverlaps) {
      chips.push(nextOverlaps > 0 ? "overlap" : "overlap cleared");
    }

    const nextStash = repository.stashCount ?? 0;
    if (previous.stashCount !== nextStash) {
      const stashDiff = nextStash - previous.stashCount;
      chips.push(stashDiff > 0 ? `+${stashDiff} stash` : `${stashDiff} stash`);
    }

    const remote = remoteById.get(repository.id);
    const nextCi = remote?.forge?.defaultBranchCi?.status ?? null;
    if (previous.ciStatus !== nextCi && nextCi !== null) {
      chips.push(`CI ${nextCi}`);
    }

    const nextRequests = remote?.forge?.openRequests.length ?? 0;
    if (previous.openRequestsCount !== nextRequests) {
      const mrDiff = nextRequests - previous.openRequestsCount;
      chips.push(mrDiff > 0 ? `+${mrDiff} MR` : `${mrDiff} MR`);
    }

    const nextAgents = sessionsByRepo.get(repository.id)?.length ?? 0;
    if (previous.activeAgents !== nextAgents) {
      chips.push(nextAgents > previous.activeAgents ? "agent+" : "agent−");
    }

    if (chips.length > 0) {
      changedCount += 1;
      deltas.set(repository.id, { kind: "changed", chips: chips.slice(0, 3) });
    } else {
      deltas.set(repository.id, { kind: "unchanged", chips: [] });
    }
  }

  const removedIds = baseline.order.filter((id) => !currentIds.has(id));
  return { deltas, changedCount, addedCount, removedIds };
}
