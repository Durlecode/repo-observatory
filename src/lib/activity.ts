import type { RadarSort, RepositorySummary } from "@/lib/contracts";

/**
 * Activity combines two clearly distinct sources, never persisted together:
 * observed Git state changes (query timestamps of this instance) and a local
 * modification estimate derived from the mtimes of files currently in diff.
 * The estimate is never written into `RepositoryActivity`, so it cannot
 * masquerade as an observed change.
 */
export type ActivityFilter = "all" | "recent" | "stale" | "unknown";

export type ActivityThreshold = "1h" | "24h" | "7d";

export type ActivityBucket = "recent" | "stale" | "unknown";

export type SelectedActivity = {
  at: string;
  source: "observed" | "estimated";
  partial: boolean;
};

export const ACTIVITY_THRESHOLD_OPTIONS: readonly {
  value: ActivityThreshold;
  label: string;
  ms: number;
}[] = [
  { value: "1h", label: "1h", ms: 60 * 60 * 1_000 },
  { value: "24h", label: "24h", ms: 24 * 60 * 60 * 1_000 },
  { value: "7d", label: "7d", ms: 7 * 24 * 60 * 60 * 1_000 },
];

/** Shared wording: an estimate is a file mtime, not a Git or observed date. */
export const LOCAL_ESTIMATE_SOURCE_NOTE =
  "Estimated from the newest mtime among files currently in the diff (index, work in progress, conflicts, untracked), not from a Git date. A copy, checkout, or tool can skew this mtime.";

export const LOCAL_ESTIMATE_PARTIAL_NOTE =
  "Partial estimate: at least one path was excluded (symlink, directory or submodule, unreadable, rejected path, invalid date), the 1000-entry inspection cap was exceeded, or a future date was ignored; repository warnings state the limit. A missing deleted file is not a partial exclusion.";

export function activityThresholdMs(threshold: ActivityThreshold): number {
  return (
    ACTIVITY_THRESHOLD_OPTIONS.find((option) => option.value === threshold)
      ?.ms ?? 24 * 60 * 60 * 1_000
  );
}

function timestampMs(value: string | null | undefined): number | null {
  if (!value) {
    return null;
  }
  const parsed = Date.parse(value);
  return Number.isNaN(parsed) ? null : parsed;
}

/**
 * Single date used by filters, sorting and the overview column.
 *
 * A parseable observed change always wins. Otherwise the mtime estimate is a
 * fallback only for a summary without a read error: an errored repository has
 * no reliable estimate to show.
 */
export function selectedActivity(
  repository: RepositorySummary,
): SelectedActivity | null {
  const observedAt = repository.activity?.lastChangedAt ?? null;
  if (observedAt && timestampMs(observedAt) !== null) {
    return { at: observedAt, source: "observed", partial: false };
  }
  const estimate = repository.localModificationEstimate;
  if (repository.error || !estimate || timestampMs(estimate.at) === null) {
    return null;
  }
  return { at: estimate.at, source: "estimated", partial: estimate.partial };
}

function selectedActivityMs(repository: RepositorySummary): number | null {
  const observed = timestampMs(repository.activity?.lastChangedAt);
  if (observed !== null) {
    return observed;
  }
  return repository.error
    ? null
    : timestampMs(repository.localModificationEstimate?.at);
}

export function activityBucket(
  repository: RepositorySummary,
  thresholdMs: number,
  now: number,
): ActivityBucket {
  const changedAt = selectedActivityMs(repository);
  if (changedAt === null) {
    return "unknown";
  }
  return now - changedAt < thresholdMs ? "recent" : "stale";
}

/** Dated (observed or estimated) > inspected without a usable date > missing activity. */
function activityRank(repository: RepositorySummary): number {
  if (selectedActivityMs(repository) !== null) return 0;
  return repository.activity || repository.localModificationEstimate ? 1 : 2;
}

function compareByActivity(
  left: RepositorySummary,
  right: RepositorySummary,
): number {
  const leftChanged = selectedActivityMs(left);
  const rightChanged = selectedActivityMs(right);
  if (leftChanged !== null && rightChanged !== null) {
    const recency = rightChanged - leftChanged;
    if (recency !== 0) return recency;
  } else if (leftChanged !== null) {
    return -1;
  } else if (rightChanged !== null) {
    return 1;
  }

  const rank = activityRank(left) - activityRank(right);
  if (rank !== 0) return rank;
  return left.name.localeCompare(right.name);
}

/**
 * Filter by the selected date (observed change, else local estimate), then sort
 * newest selected date first regardless of source; dates are the only key
 * across sources, so an estimate never outranks a newer observation by type.
 */
export function filterAndSortRepositories(
  repositories: readonly RepositorySummary[],
  filter: ActivityFilter,
  thresholdMs: number,
  now: number,
): RepositorySummary[] {
  const visible =
    filter === "all"
      ? [...repositories]
      : repositories.filter(
          (repository) =>
            activityBucket(repository, thresholdMs, now) === filter,
        );
  return visible.sort(compareByActivity);
}

/** A change observed at least this recently is shown as a live signal. */
export const LIVE_OBSERVED_WINDOW_MS = 120_000;

export type RadarFilter =
  | "all"
  | "active"
  | "modified"
  | "agents"
  | "needsAlignment"
  | "conflicts";

export const RADAR_FILTER_OPTIONS: readonly {
  value: RadarFilter;
  label: string;
}[] = [
  { value: "all", label: "All" },
  { value: "active", label: "Active" },
  { value: "modified", label: "Modified" },
  { value: "agents", label: "Agents" },
  { value: "needsAlignment", label: "Align" },
  { value: "conflicts", label: "Conflicts" },
];

const EMPTY_REPOSITORY_IDS: ReadonlySet<string> = new Set();
const EMPTY_PINS: readonly string[] = [];

export type RepositoryDotStatus =
  | "live"
  | "conflict"
  | "dirty"
  | "ahead_behind"
  | "clean";

/**
 * Single dot classification, ordered by operational urgency. A live signal
 * requires an *observed* change: a local mtime estimate is never a heartbeat.
 */
export function repositoryDotStatus(
  repository: RepositorySummary,
  now: number,
): RepositoryDotStatus {
  if (repository.conflicts > 0 || repository.error) {
    return "conflict";
  }
  const observedAt = timestampMs(repository.activity?.lastChangedAt);
  if (observedAt !== null) {
    const age = now - observedAt;
    if (age >= 0 && age < LIVE_OBSERVED_WINDOW_MS) {
      return "live";
    }
  }
  if (
    repository.staged + repository.unstaged + repository.untracked >
    0
  ) {
    return "dirty";
  }
  if (repository.ahead > 0 || repository.behind > 0) {
    return "ahead_behind";
  }
  return "clean";
}

/** Agent-tracked means an agent branch, a linked worktree, several worktrees, or a live session. */
export function isAgentTracked(
  repository: RepositorySummary,
  hasLiveSession = false,
): boolean {
  return (
    hasLiveSession ||
    repository.isAgentBranch ||
    repository.isWorktree ||
    repository.worktrees.length > 1
  );
}

export function hasConflictOrError(repository: RepositorySummary): boolean {
  return repository.conflicts > 0 || Boolean(repository.error);
}

/**
 * Alignment candidates are the local hygiene signals that a branch, default
 * name, or detached worktree can make stale. `canFastForward` is deliberately
 * excluded: it is a local hint, never an authorization to merge.
 */
export function needsAlignment(repository: RepositorySummary): boolean {
  const hygiene = repository.hygiene;
  return (
    hygiene.usesLegacyMaster ||
    hygiene.behindUpstream ||
    hygiene.hasDetachedHead
  );
}

/** Immutable pin toggle preserving priority order; the limit leaves the list unchanged. */
export function togglePinnedRepo(
  pinnedRepos: readonly string[],
  repositoryId: string,
  limit = 100,
): string[] {
  if (pinnedRepos.includes(repositoryId)) {
    return pinnedRepos.filter((id) => id !== repositoryId);
  }
  if (pinnedRepos.length >= limit) {
    return [...pinnedRepos];
  }
  return [...pinnedRepos, repositoryId];
}

function isModifiedRepository(repository: RepositorySummary): boolean {
  return (
    repository.staged + repository.unstaged + repository.untracked > 0 ||
    repository.conflicts > 0
  );
}

export function countRadarFilters(
  repositories: readonly RepositorySummary[],
  thresholdMs: number,
  now: number,
  liveAgentRepositoryIds: ReadonlySet<string> = EMPTY_REPOSITORY_IDS,
): Record<RadarFilter, number> {
  const counts: Record<RadarFilter, number> = {
    all: repositories.length,
    active: 0,
    modified: 0,
    agents: 0,
    needsAlignment: 0,
    conflicts: 0,
  };

  for (const repository of repositories) {
    if (activityBucket(repository, thresholdMs, now) === "recent") {
      counts.active += 1;
    }
    if (isModifiedRepository(repository)) {
      counts.modified += 1;
    }
    if (isAgentTracked(repository, liveAgentRepositoryIds.has(repository.id))) {
      counts.agents += 1;
    }
    if (needsAlignment(repository)) {
      counts.needsAlignment += 1;
    }
    if (hasConflictOrError(repository)) {
      counts.conflicts += 1;
    }
  }

  return counts;
}

export function matchesRadarFilter(
  repository: RepositorySummary,
  filter: RadarFilter,
  thresholdMs: number,
  now: number,
  liveAgentRepositoryIds: ReadonlySet<string>,
): boolean {
  switch (filter) {
    case "all":
      return true;
    case "active":
      return activityBucket(repository, thresholdMs, now) === "recent";
    case "modified":
      return isModifiedRepository(repository);
    case "agents":
      return isAgentTracked(
        repository,
        liveAgentRepositoryIds.has(repository.id),
      );
    case "needsAlignment":
      return needsAlignment(repository);
    case "conflicts":
      return hasConflictOrError(repository);
  }
}

const PINNED_RANK_UNPINNED = Number.POSITIVE_INFINITY;

const DOT_STATUS_RANK: Record<RepositoryDotStatus, number> = {
  live: 0,
  conflict: 1,
  dirty: 2,
  ahead_behind: 3,
  clean: 4,
};

export const RADAR_SORT_OPTIONS: readonly {
  value: RadarSort;
  label: string;
}[] = [
  { value: "priority", label: "Priority" },
  { value: "recent", label: "Recent" },
  { value: "name", label: "Name" },
];

export type { RadarSort };

function compareByName(
  left: RepositorySummary,
  right: RepositorySummary,
): number {
  const insensitive = left.name.localeCompare(right.name, undefined, {
    sensitivity: "base",
  });
  if (insensitive !== 0) return insensitive;
  const exact = left.name.localeCompare(right.name);
  if (exact !== 0) return exact;
  return left.path.localeCompare(right.path);
}

/**
 * Radar ordering with pinned repositories always kept first in operator order:
 * - `priority`: live (< 2 min) → conflicts/errors → dirty → ahead/behind → clean, then recency.
 * - `recent`: newest observed or estimated activity first regardless of severity.
 * - `name`: alphabetical by repository name, then path.
 */
export function filterAndSortRadarRepositories(
  repositories: readonly RepositorySummary[],
  filter: RadarFilter,
  thresholdMs: number,
  now: number,
  pinnedRepos: readonly string[] = EMPTY_PINS,
  liveAgentRepositoryIds: ReadonlySet<string> = EMPTY_REPOSITORY_IDS,
  sort: RadarSort = "priority",
): RepositorySummary[] {
  const pinnedRank = new Map<string, number>();
  for (const [index, id] of pinnedRepos.entries()) {
    if (!pinnedRank.has(id)) {
      pinnedRank.set(id, index);
    }
  }

  // Pins never bypass a filter: a pinned repository appears only when it
  // matches the selected predicate (including "Align"). Among the matches
  // they keep the operator's priority order ahead of unpinned rows.
  const visible = repositories.filter((repository) =>
    matchesRadarFilter(
      repository,
      filter,
      thresholdMs,
      now,
      liveAgentRepositoryIds,
    ),
  );

  return visible.sort((left, right) => {
    const leftPin = pinnedRank.get(left.id) ?? PINNED_RANK_UNPINNED;
    const rightPin = pinnedRank.get(right.id) ?? PINNED_RANK_UNPINNED;
    if (leftPin !== rightPin) {
      return leftPin - rightPin;
    }
    if (sort === "name") {
      return compareByName(left, right);
    }
    if (sort === "recent") {
      return compareByActivity(left, right);
    }
    const rank =
      DOT_STATUS_RANK[repositoryDotStatus(left, now)] -
      DOT_STATUS_RANK[repositoryDotStatus(right, now)];
    if (rank !== 0) return rank;
    return compareByActivity(left, right);
  });
}
