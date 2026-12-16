import assert from "node:assert/strict";
import { test } from "node:test";

import {
  activityBucket,
  countRadarFilters,
  filterAndSortRepositories,
  filterAndSortRadarRepositories,
  hasConflictOrError,
  isAgentTracked,
  LIVE_OBSERVED_WINDOW_MS,
  needsAlignment,
  repositoryDotStatus,
  selectedActivity,
  togglePinnedRepo,
} from "../src/lib/activity";
import {
  agentSessionKey,
  contextualRepositoryPlaybooks,
  contextualWorkspacePlaybooks,
  effectivePlaybookTarget,
  groupAgentSessions,
  groupAlignCustomPrompt,
  groupUnversionedAgentSessions,
  PLAYBOOKS,
  playbookPromptMarkdown,
  preferredAgentSession,
  preferredPlaybookOrder,
  WORKSPACE_PLAYBOOKS,
  workspacePlaybookPromptMarkdown,
} from "../src/lib/agents";
import { classifyFileIcon } from "../src/lib/file-icons";
import {
  formatActivityAge,
  nestedRepositoryParent,
  pluralize,
  repositoryRelativePath,
  staleBranchBadge,
  submoduleBadge,
  visibleLineDelta,
} from "../src/lib/format";
import {
  deleteRepoGroup,
  groupContainsRepo,
  groupsForRoot,
  reorderGroupRepos,
  resolveGroupMembers,
  slugifyGroupId,
  toggleRepoInGroup,
  upsertRepoGroup,
} from "../src/lib/groups";
import {
  branchesHeadSignature,
  compareContextFingerprint,
  isSameDiffResult,
  isSameDirectoryListing,
  isSameFilePreview,
  reconcileSameRepoDetail,
  repositorySummaryChanged,
} from "../src/lib/live-refresh";
import {
  captureTombaughBaseline,
  compareWithTombaughBaseline,
} from "../src/lib/tombaugh";
import { abbreviateRoot } from "../src/lib/platform";
import {
  activeRemoteEventsSummary,
  ciFailureShiftFromEvents,
  ciStateMeta,
  detectCiFailureShift,
  fetchStatusMeta,
  filterRemoteEvents,
  findRemoteSubmodule,
  hostStatusMeta,
  isHostDegraded,
  isRemoteDataCached,
  isRemoteEventResolved,
  isRequestAgentBranch,
  isRequestCurrentBranch,
  probeBadgeMeta,
  providerLabel,
  remoteEventKindMeta,
  remoteFailureContext,
  remoteRadarSignals,
  remoteSourceLabel,
  remoteTabBadge,
  reviewStateMeta,
  sortOpenRequests,
  submoduleProbeStatusMeta,
} from "../src/lib/remote";
import {
  formatProjectStackSummary,
  repositoryMarkdownContext,
} from "../src/lib/repository-context";
import {
  detectSyntaxLanguage,
  highlightCodeLines,
  MAX_HIGHLIGHT_CHARS,
} from "../src/lib/syntax";
import {
  buildChangedStatusIndex,
  canOpenSelectedTreeFile,
  filterTreeEntries,
  findLoadedTreeEntry,
  formatByteSize,
  joinNativeRepoPath,
  splitPreviewLines,
} from "../src/lib/tree";
import type {
  ActiveAgentSession,
  DirectoryListing,
  HostHealth,
  FileChange,
  OpenMergeRequest,
  RemoteEvent,
  RemoteSnapshot,
  RepoRemoteSnapshot,
  RepositoryActivity,
  RepositoryHygiene,
  RepositorySummary,
  SubmoduleProbeInfo,
  TreeEntry,
  UnversionedAgentSession,
  WorktreeInfo,
} from "../src/lib/contracts";

const HOUR_MS = 60 * 60 * 1_000;
const NOW_MS = Date.UTC(2026, 0, 1, 12);

function activityAt(lastChangedAt: string | null): RepositoryActivity {
  return {
    firstObservedAt: new Date(NOW_MS - 10 * HOUR_MS).toISOString(),
    lastObservedAt: new Date(NOW_MS).toISOString(),
    lastChangedAt,
  };
}

function hygiene(overrides: Partial<RepositoryHygiene> = {}): RepositoryHygiene {
  return {
    usesLegacyMaster: false,
    behindUpstream: false,
    hasDetachedHead: false,
    canFastForward: false,
    hasAgentsDoc: false,
    ...overrides,
  };
}

function summary(
  name: string,
  activity: RepositoryActivity | null,
  localModificationEstimate: RepositorySummary["localModificationEstimate"] = null,
  error?: string,
): RepositorySummary {
  return {
    id: name,
    name,
    path: `/fixture/${name}`,
    branch: "main",
    isAgentBranch: false,
    isWorktree: false,
    worktrees: [],
    upstream: null,
    ahead: 0,
    behind: 0,
    staged: 0,
    unstaged: 0,
    untracked: 0,
    conflicts: 0,
    additions: 0,
    deletions: 0,
    lastFetch: null,
    activity,
    localModificationEstimate,
    hygiene: hygiene(),
    ...(error === undefined ? {} : { error }),
  };
}

function session(
  repositoryId: string,
  blockId: number,
  state: ActiveAgentSession["state"],
): ActiveAgentSession {
  return {
    repositoryId,
    harness: "omp",
    source: "tern",
    blockId,
    tabName: `tab-${blockId}`,
    title: `Session ${blockId}`,
    state,
  };
}

function repo(
  name: string,
  overrides: Partial<RepositorySummary> = {},
): RepositorySummary {
  return { ...summary(name, activityAt(null)), ...overrides };
}

function worktree(path: string, branch: string | null): WorktreeInfo {
  return {
    path,
    branch,
    head: "0123456789abcdef",
    isMain: false,
    isBare: false,
    isDetached: branch === null,
  };
}

test("the activity threshold boundary is stale exactly at the threshold", () => {
  const threshold = 24 * HOUR_MS;
  assert.equal(
    activityBucket(
      summary("at-threshold", activityAt(new Date(NOW_MS - threshold).toISOString())),
      threshold,
      NOW_MS,
    ),
    "stale",
  );
  assert.equal(
    activityBucket(
      summary("inside-threshold", activityAt(new Date(NOW_MS - threshold + 1).toISOString())),
      threshold,
      NOW_MS,
    ),
    "recent",
  );
  assert.equal(activityBucket(summary("baseline", activityAt(null)), threshold, NOW_MS), "unknown");
  assert.equal(activityBucket(summary("missing", null), threshold, NOW_MS), "unknown");
});

test("activity filters exclude unknown activity from recent and stale", () => {
  const recent = summary("recent", activityAt(new Date(NOW_MS - HOUR_MS).toISOString()));
  const stale = summary("stale", activityAt(new Date(NOW_MS - 48 * HOUR_MS).toISOString()));
  const baseline = summary("baseline", activityAt(null));
  const missing = summary("missing", null);
  const repositories = [baseline, recent, missing, stale];
  const threshold = 24 * HOUR_MS;

  assert.deepEqual(
    filterAndSortRepositories(repositories, "recent", threshold, NOW_MS).map(
      (repository) => repository.name,
    ),
    ["recent"],
  );
  assert.deepEqual(
    filterAndSortRepositories(repositories, "stale", threshold, NOW_MS).map(
      (repository) => repository.name,
    ),
    ["stale"],
  );
  assert.deepEqual(
    filterAndSortRepositories(repositories, "unknown", threshold, NOW_MS).map(
      (repository) => repository.name,
    ),
    ["baseline", "missing"],
  );
});

test("known observed changes sort before unknown activity", () => {
  const older = summary("older", activityAt(new Date(NOW_MS - 10 * HOUR_MS).toISOString()));
  const newer = summary("newer", activityAt(new Date(NOW_MS - 2 * HOUR_MS).toISOString()));
  const baseline = summary("baseline", activityAt(null));
  const missing = summary("missing", null);

  const sorted = filterAndSortRepositories(
    [baseline, missing, older, newer],
    "all",
    24 * HOUR_MS,
    NOW_MS,
  );
  assert.deepEqual(
    sorted.map((repository) => repository.name),
    ["newer", "older", "baseline", "missing"],
  );
});

test("baseline activity ranks before missing activity regardless of name", () => {
  const baseline = summary("z-baseline", activityAt(null));
  const missing = summary("a-missing", null);

  const sorted = filterAndSortRepositories([missing, baseline], "all", 24 * HOUR_MS, NOW_MS);
  assert.deepEqual(
    sorted.map((repository) => repository.name),
    ["z-baseline", "a-missing"],
  );
});

test("an observed change is selected over a newer local estimate", () => {
  const observedAt = new Date(NOW_MS - 10 * HOUR_MS).toISOString();
  const estimatedAt = new Date(NOW_MS - HOUR_MS).toISOString();
  const repository = summary("mixed", activityAt(observedAt), {
    at: estimatedAt,
    partial: true,
  });

  assert.deepEqual(selectedActivity(repository), {
    at: observedAt,
    source: "observed",
    partial: false,
  });
  assert.equal(activityBucket(repository, 24 * HOUR_MS, NOW_MS), "recent");
});

test("the local estimate is a fallback only for a summary without a read error", () => {
  const estimate = { at: new Date(NOW_MS - 2 * HOUR_MS).toISOString(), partial: true };

  const estimated = summary("estimated", activityAt(null), estimate);
  assert.deepEqual(selectedActivity(estimated), {
    at: estimate.at,
    source: "estimated",
    partial: true,
  });
  assert.equal(activityBucket(estimated, 24 * HOUR_MS, NOW_MS), "recent");

  const errored = summary("errored", activityAt(null), estimate, "Could not inspect repository");
  assert.equal(selectedActivity(errored), null);
  assert.equal(activityBucket(errored, 24 * HOUR_MS, NOW_MS), "unknown");

  const invalidEstimate = summary("invalid", activityAt(null), {
    at: "not-a-date",
    partial: false,
  });
  assert.equal(selectedActivity(invalidEstimate), null);

  // A repository that was observed before failing keeps its observed date.
  const observedErrored = summary(
    "observed-errored",
    activityAt(new Date(NOW_MS - HOUR_MS).toISOString()),
    estimate,
    "Could not inspect repository",
  );
  assert.equal(selectedActivity(observedErrored)?.source, "observed");
});

test("observed and estimated dates sort together by recency", () => {
  const estimatedNewest = summary("estimated-newest", activityAt(null), {
    at: new Date(NOW_MS - HOUR_MS).toISOString(),
    partial: false,
  });
  const observedRecent = summary(
    "observed-recent",
    activityAt(new Date(NOW_MS - 2 * HOUR_MS).toISOString()),
  );
  const observedOld = summary(
    "observed-old",
    activityAt(new Date(NOW_MS - 20 * HOUR_MS).toISOString()),
  );
  const baseline = summary("baseline", activityAt(null));
  const missing = summary("missing", null);

  const sorted = filterAndSortRepositories(
    [missing, observedOld, baseline, estimatedNewest, observedRecent],
    "all",
    24 * HOUR_MS,
    NOW_MS,
  );
  assert.deepEqual(
    sorted.map((repository) => repository.name),
    ["estimated-newest", "observed-recent", "observed-old", "baseline", "missing"],
  );
});

test("filters apply to the selected date, including estimated dates", () => {
  const recentEstimate = summary("recent-estimate", activityAt(null), {
    at: new Date(NOW_MS - 2 * HOUR_MS).toISOString(),
    partial: false,
  });
  const staleEstimate = summary("stale-estimate", activityAt(null), {
    at: new Date(NOW_MS - 48 * HOUR_MS).toISOString(),
    partial: false,
  });
  const unknown = summary("unknown", activityAt(null), { at: "not-a-date", partial: false });
  const repositories = [recentEstimate, staleEstimate, unknown];

  assert.deepEqual(
    filterAndSortRepositories(repositories, "recent", 24 * HOUR_MS, NOW_MS).map(
      (repository) => repository.name,
    ),
    ["recent-estimate"],
  );
  assert.deepEqual(
    filterAndSortRepositories(repositories, "stale", 24 * HOUR_MS, NOW_MS).map(
      (repository) => repository.name,
    ),
    ["stale-estimate"],
  );
  assert.deepEqual(
    filterAndSortRepositories(repositories, "unknown", 24 * HOUR_MS, NOW_MS).map(
      (repository) => repository.name,
    ),
    ["unknown"],
  );
});

test("repository dot status follows conflict, live, dirty, ahead/behind, clean precedence", () => {
  const live = repo("live", {
    activity: activityAt(new Date(NOW_MS - 30_000).toISOString()),
    unstaged: 2,
  });
  assert.equal(repositoryDotStatus(live, NOW_MS), "live");

  const conflictedLive = repo("conflicted-live", {
    conflicts: 1,
    unstaged: 1,
    activity: activityAt(new Date(NOW_MS - 10_000).toISOString()),
  });
  assert.equal(repositoryDotStatus(conflictedLive, NOW_MS), "conflict");

  const errored = repo("errored", { error: "inspection failed" });
  assert.equal(repositoryDotStatus(errored, NOW_MS), "conflict");

  const dirty = repo("dirty", { staged: 1, untracked: 2 });
  assert.equal(repositoryDotStatus(dirty, NOW_MS), "dirty");

  const ahead = repo("ahead", { ahead: 2, behind: 1 });
  assert.equal(repositoryDotStatus(ahead, NOW_MS), "ahead_behind");

  const clean = repo("clean");
  assert.equal(repositoryDotStatus(clean, NOW_MS), "clean");
});

test("live requires an observed change strictly inside the two minute window", () => {
  const atEdge = repo("at-edge", {
    activity: activityAt(new Date(NOW_MS - LIVE_OBSERVED_WINDOW_MS).toISOString()),
  });
  assert.equal(repositoryDotStatus(atEdge, NOW_MS), "clean");

  const inside = repo("inside", {
    activity: activityAt(
      new Date(NOW_MS - LIVE_OBSERVED_WINDOW_MS + 1).toISOString(),
    ),
  });
  assert.equal(repositoryDotStatus(inside, NOW_MS), "live");

  const future = repo("future", {
    activity: activityAt(new Date(NOW_MS + 5_000).toISOString()),
  });
  assert.equal(repositoryDotStatus(future, NOW_MS), "clean");

  const estimated = repo("estimated", {
    localModificationEstimate: {
      at: new Date(NOW_MS - 1_000).toISOString(),
      partial: false,
    },
  });
  assert.equal(repositoryDotStatus(estimated, NOW_MS), "clean");
});

test("agent tracking and conflict/error predicates classify repositories", () => {
  assert.equal(isAgentTracked(repo("branch", { isAgentBranch: true })), true);
  assert.equal(isAgentTracked(repo("worktree", { isWorktree: true })), true);
  assert.equal(
    isAgentTracked(
      repo("multi", {
        worktrees: [worktree("/a", "a"), worktree("/b", "b")],
      }),
    ),
    true,
  );
  assert.equal(
    isAgentTracked(repo("single", { worktrees: [worktree("/a", "a")] })),
    false,
  );
  assert.equal(isAgentTracked(repo("plain")), false);

  assert.equal(hasConflictOrError(repo("conflict", { conflicts: 1 })), true);
  assert.equal(hasConflictOrError(repo("error", { error: "boom" })), true);
  assert.equal(hasConflictOrError(repo("clean")), false);
});

test("radar filters count and select agents, modified work, conflicts and active dates", () => {
  const agent = repo("agent", { isAgentBranch: true });
  const modified = repo("modified", { staged: 1, untracked: 2 });
  const conflict = repo("conflict", { conflicts: 1, unstaged: 1 });
  const activeEstimate = repo("active", {
    localModificationEstimate: {
      at: new Date(NOW_MS - HOUR_MS).toISOString(),
      partial: false,
    },
  });
  const idle = repo("idle");
  const repositories = [agent, modified, conflict, activeEstimate, idle];
  const threshold = 24 * HOUR_MS;

  assert.deepEqual(countRadarFilters(repositories, threshold, NOW_MS), {
    all: 5,
    active: 1,
    modified: 2,
    agents: 1,
    needsAlignment: 0,
    conflicts: 1,
  });

  const names = (filter: Parameters<typeof filterAndSortRadarRepositories>[1]) =>
    filterAndSortRadarRepositories(
      repositories,
      filter,
      threshold,
      NOW_MS,
    ).map((repository) => repository.name);

  assert.deepEqual(names("agents"), ["agent"]);
  assert.deepEqual(names("modified"), ["conflict", "modified"]);
  assert.deepEqual(names("conflicts"), ["conflict"]);
  assert.deepEqual(names("active"), ["active"]);
  assert.deepEqual(names("all").length, repositories.length);
});

test("radar ordering is live, conflict, dirty, ahead/behind, then clean and idle", () => {
  const liveOlder = repo("zeta", {
    activity: activityAt(new Date(NOW_MS - 90_000).toISOString()),
  });
  const liveNewer = repo("alpha", {
    activity: activityAt(new Date(NOW_MS - 20_000).toISOString()),
    untracked: 1,
  });
  const conflict = repo("conflict", {
    conflicts: 1,
    activity: activityAt(new Date(NOW_MS - 5_000).toISOString()),
  });
  const dirtyNewer = repo("dirty-newer", {
    staged: 1,
    activity: activityAt(new Date(NOW_MS - HOUR_MS).toISOString()),
  });
  const dirtyOlder = repo("dirty-older", {
    unstaged: 1,
    activity: activityAt(new Date(NOW_MS - 3 * HOUR_MS).toISOString()),
  });
  const ahead = repo("ahead", { ahead: 1 });
  const cleanObserved = repo("clean-observed", {
    activity: activityAt(new Date(NOW_MS - 5 * HOUR_MS).toISOString()),
  });
  const idle = repo("idle");

  const sorted = filterAndSortRadarRepositories(
    [idle, ahead, dirtyOlder, conflict, cleanObserved, liveOlder, liveNewer, dirtyNewer],
    "all",
    24 * HOUR_MS,
    NOW_MS,
  );

  assert.deepEqual(
    sorted.map((repository) => repository.name),
    [
      "alpha",
      "zeta",
      "conflict",
      "dirty-newer",
      "dirty-older",
      "ahead",
      "clean-observed",
      "idle",
    ],
  );
});

test("radar ordering breaks same-tier ties by baseline then name", () => {
  const beta = repo("beta", { unstaged: 1 });
  const alpha = repo("alpha", { staged: 1 });
  const baseline = repo("baseline", {
    activity: activityAt(null),
    unstaged: 1,
  });
  const missing = repo("no-activity", { activity: null, unstaged: 1 });

  const sorted = filterAndSortRadarRepositories(
    [missing, beta, alpha, baseline],
    "modified",
    24 * HOUR_MS,
    NOW_MS,
  );

  assert.deepEqual(
    sorted.map((repository) => repository.name),
    ["alpha", "baseline", "beta", "no-activity"],
  );
});

test("hygiene alignment counts only legacy master, behind upstream and detached HEAD", () => {
  const legacy = repo("legacy", { hygiene: hygiene({ usesLegacyMaster: true }) });
  const behind = repo("behind", { hygiene: hygiene({ behindUpstream: true }) });
  const detached = repo("detached", { hygiene: hygiene({ hasDetachedHead: true }) });
  const fastForwardOnly = repo("fast-forward", {
    hygiene: hygiene({ canFastForward: true }),
  });
  const agentsDocOnly = repo("agents-doc", {
    hygiene: hygiene({ hasAgentsDoc: true }),
  });
  const clean = repo("clean");
  const repositories = [
    clean,
    fastForwardOnly,
    legacy,
    behind,
    agentsDocOnly,
    detached,
  ];
  const threshold = 24 * HOUR_MS;

  assert.equal(needsAlignment(legacy), true);
  assert.equal(needsAlignment(behind), true);
  assert.equal(needsAlignment(detached), true);
  assert.equal(needsAlignment(fastForwardOnly), false);
  assert.equal(needsAlignment(agentsDocOnly), false);
  assert.equal(needsAlignment(clean), false);

  assert.deepEqual(countRadarFilters(repositories, threshold, NOW_MS), {
    all: 6,
    active: 0,
    modified: 0,
    agents: 0,
    needsAlignment: 3,
    conflicts: 0,
  });
  assert.deepEqual(
    filterAndSortRadarRepositories(
      repositories,
      "needsAlignment",
      threshold,
      NOW_MS,
    ).map((repository) => repository.name),
    ["behind", "detached", "legacy"],
  );
});

test("live omp sessions extend the Agents filter and working wins in the radar", () => {
  const plain = repo("plain");
  const repositories = [plain];
  const sessions = [
    session("plain", 10, "unknown"),
    session("plain", 11, "idle"),
    session("plain", 12, "working"),
    session("absent", 13, "working"),
  ];
  const liveIds = new Set(["plain", "absent"]);
  const threshold = 24 * HOUR_MS;

  assert.equal(preferredAgentSession(sessions, "plain")?.blockId, 12);
  assert.equal(preferredAgentSession(sessions, "absent")?.blockId, 13);
  assert.equal(preferredAgentSession(sessions, "missing"), null);

  const grouped = groupAgentSessions(sessions, new Set(["plain"]));
  assert.deepEqual([...grouped.keys()], ["plain"]);
  assert.equal(grouped.get("absent"), undefined);
  assert.equal(isAgentTracked(plain, true), true);
  assert.deepEqual(countRadarFilters(repositories, threshold, NOW_MS, liveIds), {
    all: 1,
    active: 0,
    modified: 0,
    agents: 1,
    needsAlignment: 0,
    conflicts: 0,
  });
  assert.deepEqual(
    filterAndSortRadarRepositories(
      repositories,
      "agents",
      threshold,
      NOW_MS,
      [],
      liveIds,
    ).map((repository) => repository.name),
    ["plain"],
  );
});

test("pins respect every filter and keep their priority order among matches", () => {
  const beta = repo("beta");
  const alpha = repo("alpha", { staged: 1 });
  const gamma = repo("gamma", { unstaged: 1 });
  const pinned = ["beta", "alpha"];

  assert.deepEqual(
    filterAndSortRadarRepositories(
      [gamma, alpha, beta],
      "modified",
      24 * HOUR_MS,
      NOW_MS,
      pinned,
    ).map((repository) => repository.name),
    // beta is clean and pinned but does not match "Modified"; alpha stays first by pin order.
    ["alpha", "gamma"],
  );
  assert.deepEqual(
    filterAndSortRadarRepositories(
      [gamma, alpha, beta],
      "conflicts",
      24 * HOUR_MS,
      NOW_MS,
      pinned,
    ).map((repository) => repository.name),
    [],
  );
});

test("pins do not bypass the alignment predicate", () => {
  const pinnedButClean = repo("pinned-clean");
  const pinnedLegacy = repo("pinned-legacy", {
    hygiene: hygiene({ usesLegacyMaster: true }),
  });
  const behind = repo("behind", { hygiene: hygiene({ behindUpstream: true }) });
  const pinnedDetached = repo("pinned-detached", {
    hygiene: hygiene({ hasDetachedHead: true }),
  });

  assert.deepEqual(
    filterAndSortRadarRepositories(
      [behind, pinnedButClean, pinnedDetached, pinnedLegacy],
      "needsAlignment",
      24 * HOUR_MS,
      NOW_MS,
      ["pinned-legacy", "pinned-clean", "pinned-detached"],
    ).map((repository) => repository.name),
    ["pinned-legacy", "pinned-detached", "behind"],
  );
});

test("pin toggles are immutable, ordered and bounded", () => {
  const base = ["one"];
  const added = togglePinnedRepo(base, "two");
  assert.deepEqual(base, ["one"]);
  assert.deepEqual(added, ["one", "two"]);
  assert.deepEqual(togglePinnedRepo(added, "one"), ["two"]);

  const full = ["a", "b"];
  assert.deepEqual(togglePinnedRepo(full, "c", 2), ["a", "b"]);
  assert.deepEqual(togglePinnedRepo(full, "a", 2), ["b"]);
});

test("compact activity dates have fixed labels, bounds and old-date fallback", () => {
  const now = new Date(2026, 11, 5, 12, 0, 0).getTime();
  const at = (elapsedMs: number) => new Date(now - elapsedMs).toISOString();

  assert.equal(formatActivityAge(at(0), now), "now");
  assert.equal(formatActivityAge(at(30_000), now), "now");
  assert.equal(formatActivityAge(at(-10_000), now), "now");
  assert.equal(formatActivityAge(at(60_000), now), "1m");
  assert.equal(formatActivityAge(at(3 * 60_000 + 59_000), now), "3m");
  assert.equal(formatActivityAge(at(59 * 60_000 + 59_000), now), "59m");
  assert.equal(formatActivityAge(at(HOUR_MS), now), "1h");
  assert.equal(formatActivityAge(at(21 * HOUR_MS), now), "21h");
  assert.equal(formatActivityAge(at(24 * HOUR_MS), now), "1d");
  assert.equal(formatActivityAge(at(3 * 24 * HOUR_MS), now), "3d");
  assert.equal(formatActivityAge(at(6 * 24 * HOUR_MS), now), "6d");
  assert.equal(formatActivityAge(at(7 * 24 * HOUR_MS), now), "Nov 28");
  assert.equal(
    formatActivityAge(new Date(2026, 9, 29, 12).toISOString(), now),
    "Oct 29",
  );
  assert.equal(formatActivityAge("not-a-date", now), "not-a-date");
  assert.equal(formatActivityAge(null, now), "—");
});

test("pluralize uses the singular only for exactly one", () => {
  assert.equal(pluralize(0, "file"), "0 files");
  assert.equal(pluralize(1, "file"), "1 file");
  assert.equal(pluralize(2, "file"), "2 files");
  assert.equal(pluralize(-1, "file"), "-1 files");
  assert.equal(
    pluralize(0, "commit behind", "commits behind"),
    "0 commits behind",
  );
  assert.equal(
    pluralize(1, "commit behind", "commits behind"),
    "1 commit behind",
  );
  assert.equal(
    pluralize(2, "commit behind", "commits behind"),
    "2 commits behind",
  );
  assert.equal(pluralize(0, "exclusion", "exclusions"), "0 exclusions");
  assert.equal(pluralize(1, "exclusion", "exclusions"), "1 exclusion");
});

test("line deltas hide each zero independently and never render +0 or −0", () => {
  assert.deepEqual(visibleLineDelta(0, 0), {
    additions: null,
    deletions: null,
  });
  assert.deepEqual(visibleLineDelta(0, 4), {
    additions: null,
    deletions: 4,
  });
  assert.deepEqual(visibleLineDelta(3, 0), {
    additions: 3,
    deletions: null,
  });
  assert.deepEqual(visibleLineDelta(2, 2), {
    additions: 2,
    deletions: 2,
  });
  assert.deepEqual(visibleLineDelta(-1, -2), {
    additions: null,
    deletions: null,
  });
  for (const [additions, deletions] of [
    [0, 0],
    [0, 5],
    [5, 0],
  ] as const) {
    const delta = visibleLineDelta(additions, deletions);
    assert.notEqual(delta.additions, 0);
    assert.notEqual(delta.deletions, 0);
  }
});

test("playbook order keeps all seven repository entries and migrates first on master", () => {
  assert.deepEqual(preferredPlaybookOrder(false), PLAYBOOKS);
  const legacyOrder = preferredPlaybookOrder(true);
  assert.equal(legacyOrder.length, 7);
  assert.equal(legacyOrder[0]?.id, "migrate_master_to_main");
  assert.deepEqual(
    new Set(legacyOrder.map((playbook) => playbook.id)),
    new Set(PLAYBOOKS.map((playbook) => playbook.id)),
  );
});

test("contextual playbooks surface only core + triggered items by default and fall back to clipboard without Tern", () => {
  const cleanRepo = repo("clean-app");
  assert.deepEqual(
    contextualRepositoryPlaybooks(cleanRepo, false).map((item) => item.id),
    ["free_session", "audit_changes", "prepare_commit_mr"],
  );
  assert.equal(contextualRepositoryPlaybooks(cleanRepo, true).length, 7);
  assert.ok(
    contextualRepositoryPlaybooks(cleanRepo, true).some(
      (item) => item.id === "create_worktree",
    ),
  );

  const attentionRepo = repo("legacy-stale", {
    branch: "master",
    hygiene: hygiene({ usesLegacyMaster: true, behindUpstream: true }),
    branches: { localCount: 4, mergedCount: 1, goneCount: 1 },
  });
  assert.deepEqual(
    contextualRepositoryPlaybooks(attentionRepo, false).map((item) => item.id),
    [
      "migrate_master_to_main",
      "realign_branches",
      "clean_stale_branches",
      "free_session",
      "audit_changes",
      "prepare_commit_mr",
    ],
  );
  assert.deepEqual(contextualRepositoryPlaybooks(null, false), []);

  assert.deepEqual(
    contextualWorkspacePlaybooks(0, false).map((item) => item.id),
    ["align_workspace"],
  );
  assert.deepEqual(
    contextualWorkspacePlaybooks(2, false).map((item) => item.id),
    ["align_workspace", "init_standardized_repo"],
  );
  assert.deepEqual(
    contextualWorkspacePlaybooks(0, true).map((item) => item.id),
    ["align_workspace", "init_standardized_repo"],
  );

  assert.deepEqual(effectivePlaybookTarget("tern", false), {
    target: "clipboard",
    fellBackToClipboard: true,
  });
  assert.deepEqual(effectivePlaybookTarget("tern", true), {
    target: "tern",
    fellBackToClipboard: false,
  });
  assert.deepEqual(effectivePlaybookTarget("tern", undefined), {
    target: "tern",
    fellBackToClipboard: false,
  });
  assert.deepEqual(effectivePlaybookTarget("terminal", false), {
    target: "terminal",
    fellBackToClipboard: false,
  });
});

test("markdown context is local, escaped and free of diff or secrets", () => {
  const repository = repo("dépot*_test", {
    branch: "agent/topic",
    staged: 1,
    hygiene: hygiene({ usesLegacyMaster: true, hasAgentsDoc: true }),
  });
  const markdown = repositoryMarkdownContext(repository);

  assert.match(markdown, /^# dépot\\\*\\_test/m);
  assert.match(markdown, /agent\/topic/);
  assert.match(markdown, /master/);
  assert.match(markdown, /AGENTS\\\.md or CLAUDE\\\.md/);
  assert.doesNotMatch(markdown, /diff --git/);
  assert.doesNotMatch(markdown, /GITLAB_TOKEN|BEGIN [A-Z ]*PRIVATE KEY/);

  const enriched = repositoryMarkdownContext(
    repo("observatory", { stashCount: 2 }),
    {
      packageManager: "pnpm",
      frameworks: ["TypeScript", "React", "Tauri"],
      scripts: [
        { name: "typecheck", command: "pnpm run typecheck", source: "package.json" },
        { name: "lint", command: "pnpm run lint", source: "package.json" },
      ],
    },
  );
  assert.equal(
    formatProjectStackSummary({
      packageManager: "cargo",
      frameworks: ["Rust", "Cargo"],
    }),
    "cargo · Rust",
  );
  assert.match(enriched, /- Stashes: 2/);
  assert.match(enriched, /- Stack: pnpm · TypeScript · React · Tauri/);
  assert.match(
    enriched,
    /- Declared commands: `pnpm run typecheck`, `pnpm run lint`/,
  );
});

test("markdown context escapes newlines and controls instead of injecting entries", () => {
  const repository = repo("ligne\n# injectée", {
    path: "/fixture/\r\u0007path\n- item injecté",
    branch: "agent/tab\there",
  });
  const markdown = repositoryMarkdownContext(repository);

  assert.match(markdown, /^# ligne\\n\\# injectée$/m);
  assert.match(markdown, /Path: \/fixture\/\\r\\u0007path\\n\\- item injecté/);
  assert.match(markdown, /Branch: agent\/tab\\there/);
  assert.doesNotMatch(markdown, /^# injectée/m);
  assert.doesNotMatch(markdown, /^- item injecté/m);
  assert.equal(markdown.match(/^- Path: /gm)?.length, 1);
  assert.equal(markdown.match(/^- Branch: /gm)?.length, 1);
});

test("radar sorting switches between priority, recent, and name while keeping pins first", () => {
  const conflictOlder = repo("zeta-conflict", {
    conflicts: 1,
    activity: activityAt(new Date(NOW_MS - 4 * HOUR_MS).toISOString()),
  });
  const cleanNewest = repo("beta-clean", {
    activity: activityAt(new Date(NOW_MS - 10 * 60 * 1_000).toISOString()),
  });
  const dirtyMedium = repo("Alpha-dirty", {
    unstaged: 1,
    activity: activityAt(new Date(NOW_MS - 2 * HOUR_MS).toISOString()),
  });
  const pinnedLast = repo("omega-pinned", {
    activity: activityAt(null),
  });
  const repos = [conflictOlder, cleanNewest, dirtyMedium, pinnedLast];
  const threshold = 24 * HOUR_MS;

  assert.deepEqual(
    filterAndSortRadarRepositories(
      repos,
      "all",
      threshold,
      NOW_MS,
      [pinnedLast.id],
      undefined,
      "priority",
    ).map((entry) => entry.name),
    ["omega-pinned", "zeta-conflict", "Alpha-dirty", "beta-clean"],
  );

  assert.deepEqual(
    filterAndSortRadarRepositories(
      repos,
      "all",
      threshold,
      NOW_MS,
      [pinnedLast.id],
      undefined,
      "recent",
    ).map((entry) => entry.name),
    ["omega-pinned", "beta-clean", "Alpha-dirty", "zeta-conflict"],
  );

  assert.deepEqual(
    filterAndSortRadarRepositories(
      repos,
      "all",
      threshold,
      NOW_MS,
      [pinnedLast.id],
      undefined,
      "name",
    ).map((entry) => entry.name),
    ["omega-pinned", "Alpha-dirty", "beta-clean", "zeta-conflict"],
  );

  // Pins still respect the active filter in every sort mode.
  assert.deepEqual(
    filterAndSortRadarRepositories(
      repos,
      "modified",
      threshold,
      NOW_MS,
      [pinnedLast.id],
      undefined,
      "name",
    ).map((entry) => entry.name),
    ["Alpha-dirty", "zeta-conflict"],
  );
});

test("multi-agent selection prefers Tern on state ties and groups unversioned sessions", () => {
  const procClaude: ActiveAgentSession = {
    repositoryId: "repo-a",
    harness: "claude",
    source: "process",
    pid: 4242,
    tabName: "local",
    title: "Claude Code",
    state: "unknown",
  };
  const ternUnknown: ActiveAgentSession = {
    repositoryId: "repo-a",
    harness: "omp",
    source: "tern",
    blockId: 9,
    tabName: "repo // omp",
    title: "omp",
    state: "unknown",
  };
  assert.equal(
    preferredAgentSession([procClaude, ternUnknown], "repo-a")?.blockId,
    9,
  );
  assert.equal(
    preferredAgentSession([procClaude], "repo-a")?.harness,
    "claude",
  );
  assert.equal(agentSessionKey(procClaude), "proc:claude:4242");
  assert.equal(agentSessionKey(ternUnknown), "tern:9");

  const unversioned: UnversionedAgentSession[] = [
    {
      folderName: "franc-banc",
      folderPath: "/workspace/franc-banc",
      harness: "codex",
      source: "process",
      pid: 777,
      tabName: "local",
      title: "Codex",
      state: "unknown",
    },
    {
      folderName: "ignored",
      folderPath: "/workspace/ignored",
      harness: "aider",
      source: "process",
      pid: 888,
      tabName: "local",
      title: "Aider",
      state: "unknown",
    },
  ];
  const grouped = groupUnversionedAgentSessions(
    unversioned,
    new Set(["/workspace/franc-banc"]),
  );
  assert.equal(grouped.size, 1);
  assert.equal(grouped.get("/workspace/franc-banc")?.[0]?.harness, "codex");
});

test("playbook prompt markdown includes constraints and escaped repository context", () => {
  const repository = repo("demo\n# injected", {
    branch: "agent/pr-b",
    unstaged: 2,
    hygiene: hygiene({ hasAgentsDoc: true }),
  });
  const playbook = PLAYBOOKS.find((item) => item.id === "audit_changes")!;
  const prompt = playbookPromptMarkdown(playbook, repository);

  assert.match(prompt, /^# Playbook brief — Audit changes/m);
  assert.match(prompt, /## Objective/);
  assert.match(prompt, /## Constraints/);
  assert.match(prompt, /separate and explicit authorization/);
  assert.match(prompt, /## Validation/);
  assert.match(prompt, /## Repository context/);
  assert.match(prompt, /# demo\\n\\# injected/);
  assert.doesNotMatch(prompt, /^# injected/m);
  assert.doesNotMatch(prompt, /diff --git/);
});

test("workspace playbooks include alignment signals, unversioned folders, and escaping", () => {
  assert.ok(PLAYBOOKS.some((item) => item.id === "create_worktree"));
  assert.deepEqual(
    WORKSPACE_PLAYBOOKS.map((item) => item.id),
    ["align_workspace", "init_standardized_repo"],
  );

  const align = WORKSPACE_PLAYBOOKS.find((item) => item.id === "align_workspace")!;
  const init = WORKSPACE_PLAYBOOKS.find(
    (item) => item.id === "init_standardized_repo",
  )!;
  const legacy = repo("legacy-app", {
    path: "/workspace/archive/legacy-app",
    branch: "master",
    behind: 2,
    unstaged: 1,
    hygiene: hygiene({ usesLegacyMaster: true, behindUpstream: true }),
  });
  const evil = repo("evil\n# heading", {
    path: "/workspace/evil\n# heading",
    conflicts: 1,
    hygiene: hygiene({ hasDetachedHead: true, hasAgentsDoc: true }),
  });
  const agents = {
    ternAvailable: false,
    sessions: [],
    unversionedSessions: [
      {
        folderName: "sandbox",
        folderPath: "/workspace/sandbox",
        harness: "claude" as const,
        source: "process" as const,
        pid: 42,
        tabName: "local",
        title: "Claude Code",
        state: "unknown" as const,
      },
    ],
  };

  const alignPrompt = workspacePlaybookPromptMarkdown(align, {
    root: "/workspace",
    repositories: [legacy, evil],
    nonGitFolders: [{ name: "sandbox", path: "/workspace/sandbox" }],
    agents,
  });
  assert.match(alignPrompt, /^# Playbook brief — Align workspace/m);
  assert.match(alignPrompt, /Legacy master \(1\): archive\/legacy\\-app/);
  assert.match(alignPrompt, /Behind upstream \(1\): archive\/legacy\\-app \\\(\\-2\\\)/);
  assert.match(
    alignPrompt,
    /Unversioned folders with live agents \(1\): sandbox \\\(claude\\\)/,
  );
  assert.doesNotMatch(alignPrompt, /^# heading/m);
  assert.match(alignPrompt, /evil\\n\\# heading/);

  const initPrompt = workspacePlaybookPromptMarkdown(init, {
    root: "/workspace",
    repositories: [legacy],
    nonGitFolders: [{ name: "sandbox", path: "/workspace/sandbox" }],
    agents,
  });
  assert.match(initPrompt, /^# Playbook brief — Initialize standardized repo/m);
  assert.match(
    initPrompt,
    /Unversioned top-level folders \(1\): sandbox \\\(live agent\\\)/,
  );
});

test("nestedRepositoryParent disambiguates nested repos while keeping top-level rows clean", () => {
  assert.equal(nestedRepositoryParent(null, "/workspace/app"), null);
  assert.equal(nestedRepositoryParent("/workspace", "/workspace/app"), null);
  assert.equal(nestedRepositoryParent("/workspace/", "/workspace/app"), null);
  assert.equal(nestedRepositoryParent("/workspace", "/other/archive/app"), null);

  assert.deepEqual(
    nestedRepositoryParent("/workspace", "/workspace/archive/app"),
    {
      full: "archive",
      compact: "archive/",
      relativePath: "archive/app",
    },
  );
  assert.deepEqual(
    nestedRepositoryParent(
      "/workspace",
      "/workspace/vps-backup/home/ubuntu/projects/deploy-webhook-system",
    ),
    {
      full: "vps-backup/home/ubuntu/projects",
      compact: "vps-backup/…",
      relativePath: "vps-backup/home/ubuntu/projects/deploy-webhook-system",
    },
  );
  assert.equal(
    repositoryRelativePath(
      "/workspace/",
      "/workspace/vps-backup/home/ubuntu/projects/deploy-webhook-system",
    ),
    "vps-backup/home/ubuntu/projects/deploy-webhook-system",
  );
});

test("staleBranchBadge formats factual branch counts and clean_stale_branches playbook escapes context", () => {
  assert.equal(staleBranchBadge(undefined), null);
  assert.equal(
    staleBranchBadge({ localCount: 3, mergedCount: 0, goneCount: 0 }),
    null,
  );
  assert.deepEqual(
    staleBranchBadge({ localCount: 4, mergedCount: 2, goneCount: 0 }),
    {
      label: "2 merged",
      hint: "2 merged branches (4 local branches) · local view only, no fetch",
      hasGone: false,
    },
  );
  assert.deepEqual(
    staleBranchBadge({ localCount: 2, mergedCount: 0, goneCount: 1 }),
    {
      label: "1 gone",
      hint: "1 upstream gone (2 local branches) · local view only, no fetch",
      hasGone: true,
    },
  );
  assert.deepEqual(
    staleBranchBadge({ localCount: 5, mergedCount: 1, goneCount: 2 }),
    {
      label: "1m · 2g",
      hint: "1 merged branch · 2 upstream gone (5 local branches) · local view only, no fetch",
      hasGone: true,
    },
  );

  const cleanup = PLAYBOOKS.find((item) => item.id === "clean_stale_branches");
  assert.ok(cleanup);
  const repository = repo("app\n# injected", {
    branches: { localCount: 5, mergedCount: 2, goneCount: 1 },
  });
  const prompt = playbookPromptMarkdown(cleanup, repository);
  assert.match(prompt, /^# Playbook brief — Clean up stale branches/m);
  assert.match(prompt, /git branch -d/);
  assert.match(
    prompt,
    /Local branches: 5 total \(merged 2, upstream gone 1\)/,
  );
  assert.doesNotMatch(prompt, /^# injected/m);

  const align = WORKSPACE_PLAYBOOKS.find((item) => item.id === "align_workspace")!;
  const alignPrompt = workspacePlaybookPromptMarkdown(align, {
    root: "/workspace",
    repositories: [
      repo("branchy-app", {
        path: "/workspace/branchy-app",
        branches: { localCount: 4, mergedCount: 2, goneCount: 1 },
      }),
    ],
    nonGitFolders: [],
    agents: null,
  });
  assert.match(
    alignPrompt,
    /Stale branches \(1\): branchy\\-app \\\(merged 2, gone 1\\\)/,
  );
});

test("Windows paths work for root abbreviation and nested repository display", () => {
  assert.equal(abbreviateRoot("/Users/example/Projects"), "~/Projects");
  assert.equal(abbreviateRoot("C:\\Users\\Example\\Projects"), "~\\Projects");
  assert.equal(abbreviateRoot("D:\\Work\\Repos"), "D:\\Work\\Repos");

  assert.equal(
    repositoryRelativePath(
      "C:\\Users\\Example\\Projects",
      "C:\\Users\\Example\\Projects\\archive\\api",
      "api",
    ),
    "archive/api",
  );
  assert.deepEqual(
    nestedRepositoryParent(
      "C:\\Users\\Example\\Projects",
      "c:\\users\\example\\projects\\archive\\team\\api",
    ),
    {
      full: "archive/team",
      compact: "archive/…",
      relativePath: "archive/team/api",
    },
  );
  assert.equal(
    nestedRepositoryParent(
      "C:\\Users\\Example\\Projects",
      "C:\\Users\\Example\\Projects\\top-level",
    ),
    null,
  );
});

test("align_workspace brief surfaces outside-root and prunable worktrees", () => {
  const align = WORKSPACE_PLAYBOOKS.find((item) => item.id === "align_workspace")!;
  const prompt = workspacePlaybookPromptMarkdown(align, {
    root: "C:\\Data\\Projects",
    repositories: [
      repo("example", {
        path: "C:\\Data\\Projects\\example",
        worktrees: [
          {
            path: "C:\\Data\\Projects\\example",
            branch: "main",
            head: "a".repeat(40),
            isMain: true,
            isBare: false,
            isDetached: false,
            outsideRoot: false,
            prunable: false,
          },
          {
            path: "C:\\Users\\dev\\Temp\\OpenCode\\example",
            branch: "agent/fix",
            head: "b".repeat(40),
            isMain: false,
            isBare: false,
            isDetached: false,
            outsideRoot: true,
            prunable: false,
          },
          {
            path: "C:\\Data\\Projects\\hotfix\\example",
            branch: "hotfix",
            head: "c".repeat(40),
            isMain: false,
            isBare: false,
            isDetached: false,
            outsideRoot: false,
            prunable: true,
          },
        ],
      }),
    ],
    nonGitFolders: [],
    agents: null,
  });
  assert.match(prompt, /Outside-root worktrees \(1\): example \\\(1\\\)/);
  assert.match(prompt, /Prunable worktrees \(1\): example \\\(1\\\)/);
});

test("submoduleBadge formats clean/dirty/drifted/uninit pills and align_workspace surfaces submodule issues", () => {
  assert.equal(submoduleBadge(undefined, 0), null);
  assert.equal(
    submoduleBadge({ total: 0, dirty: 0, drifted: 0, uninitialized: 0 }),
    null,
  );

  const clean = submoduleBadge({
    total: 1,
    dirty: 0,
    drifted: 0,
    uninitialized: 0,
  });
  assert.equal(clean?.label, "1 sub");
  assert.equal(clean?.severity, "neutral");

  const dirty = submoduleBadge({
    total: 2,
    dirty: 1,
    drifted: 1,
    uninitialized: 0,
  });
  assert.equal(dirty?.label, "2 sub · dirty");
  assert.equal(dirty?.severity, "warning");

  const drifted = submoduleBadge({
    total: 1,
    dirty: 0,
    drifted: 1,
    uninitialized: 0,
  });
  assert.equal(drifted?.label, "1 sub · drifted");
  assert.equal(drifted?.severity, "info");

  const uninit = submoduleBadge({
    total: 1,
    dirty: 0,
    drifted: 0,
    uninitialized: 1,
  });
  assert.equal(uninit?.label, "1 sub · uninit");
  assert.equal(uninit?.severity, "neutral");

  const align = WORKSPACE_PLAYBOOKS.find((item) => item.id === "align_workspace")!;
  const prompt = workspacePlaybookPromptMarkdown(align, {
    root: "/tmp/ws",
    repositories: [
      repo("client-portal", {
        path: "/tmp/ws/client-portal",
        submoduleCount: 2,
        submodules: { total: 2, dirty: 1, drifted: 1, uninitialized: 0 },
      }),
    ],
    nonGitFolders: [],
    agents: null,
  });
  assert.match(
    prompt,
    /Submodule issues \(1\): client\\-portal \\\(dirty 1, drifted 1\\\)/,
  );
});

test("group helpers scope by root, preserve release order, detect drift, and update immutably", () => {
  assert.equal(slugifyGroupId("Produit Éléphant", new Set()), "produit-elephant");
  assert.equal(
    slugifyGroupId("Release Alpha", new Set(["release-alpha"])),
    "release-alpha-2",
  );
  assert.equal(slugifyGroupId("---", new Set()), "group");

  const winGroups = [
    {
      id: "train-a",
      name: "Train A",
      root: "C:\\Work\\Projects",
      repos: ["shared-core", "clients/app-a", "clients/missing"],
      note: "Update shared-core first",
    },
    {
      id: "other",
      name: "Other",
      root: "C:\\Personal\\Code",
      repos: ["solo"],
    },
  ];
  assert.deepEqual(
    groupsForRoot(winGroups, "c:/work/projects/", true).map((g) => g.id),
    ["train-a"],
  );
  assert.deepEqual(
    groupsForRoot(winGroups, "/tmp/ws", false).map((g) => g.id),
    [],
  );

  const shared = repo("shared-core", {
    path: "C:\\Work\\Projects\\shared-core",
    branch: "release/2.4",
  });
  const appA = repo("app-a", {
    path: "C:\\Work\\Projects\\clients\\app-a",
    branch: "main",
  });
  const unrelated = repo("unrelated", {
    path: "C:\\Work\\Projects\\unrelated",
    branch: "main",
  });

  const resolved = resolveGroupMembers(
    winGroups[0]!,
    "C:\\Work\\Projects",
    [unrelated, appA, shared],
    true,
  );
  assert.deepEqual(
    resolved.matched.map((item) => item.name),
    ["shared-core", "app-a"],
  );
  assert.deepEqual(resolved.missingRepos, ["clients/missing"]);
  assert.equal(resolved.branchesAligned, false);
  assert.deepEqual(resolved.distinctBranches, ["main", "release/2.4"]);

  const reordered = reorderGroupRepos(["a", "b", "c"], 2, 0);
  assert.deepEqual(reordered, ["c", "a", "b"]);

  const toggled = toggleRepoInGroup(
    winGroups,
    "c:\\work\\projects",
    "train-a",
    "clients\\app-b",
    true,
  );
  assert.equal(groupContainsRepo(toggled[0]!, "CLIENTS/APP-B", true), true);
  const removed = toggleRepoInGroup(
    toggled,
    "C:\\Work\\Projects",
    "train-a",
    "clients/app-b",
    true,
  );
  assert.equal(groupContainsRepo(removed[0]!, "clients/app-b", true), false);

  const upserted = upsertRepoGroup(
    winGroups,
    { ...winGroups[0]!, name: "Train Alpha" },
    true,
  );
  assert.equal(upserted.length, 2);
  assert.equal(upserted[0]?.name, "Train Alpha");

  const deleted = deleteRepoGroup(upserted, "c:/work/projects", "train-a", true);
  assert.deepEqual(
    deleted.map((g) => g.id),
    ["other"],
  );
});

test("group-scoped align playbook brief includes order, note, missing repos, and omits unversioned folders", () => {
  const align = WORKSPACE_PLAYBOOKS.find((item) => item.id === "align_workspace")!;
  const groupCtx = {
    id: "train-a",
    name: "Train A*1",
    note: "Update shared-core first\nthen consumers",
    configuredRepos: ["shared-core", "clients/app-a", "clients/missing"],
    missingRepos: ["clients/missing"],
    distinctBranches: ["main", "release/2.4"],
    branchesAligned: false,
  };
  const prompt = workspacePlaybookPromptMarkdown(align, {
    root: "/tmp/ws",
    repositories: [
      repo("shared-core", { path: "/tmp/ws/shared-core", branch: "release/2.4" }),
      repo("app-a", { path: "/tmp/ws/clients/app-a", branch: "main", unstaged: 1 }),
    ],
    nonGitFolders: [{ name: "scratch", path: "/tmp/ws/scratch" }],
    agents: null,
    group: groupCtx,
  });

  assert.match(prompt, /# Playbook brief — Align group: Train A\\\*1/);
  assert.match(prompt, /observatory_alignment_report\(group: "train\\-a"\)/);
  assert.match(prompt, /## Group summary/);
  assert.match(prompt, /Group note: Update shared\\-core first\\nthen consumers/);
  assert.match(prompt, /Configured order \(3\): shared\\-core, clients\/app\\-a, clients\/missing/);
  assert.match(prompt, /Missing configured repositories \(1\): clients\/missing/);
  assert.match(prompt, /Branches \(diverged\): main, release\/2\\\.4/);
  assert.doesNotMatch(prompt, /Unversioned top-level folders/);

  const custom = groupAlignCustomPrompt(groupCtx);
  assert.match(custom, /observatory_alignment_report\(group: "train\\-a"\)/);
  assert.match(custom, /Missing configured members \(1\): clients\/missing/);
});

test("remoteRadarSignals emits discrete factual signals with provenance and stays empty when absent or clean", () => {
  const generatedAt = new Date(NOW_MS - 12 * 60 * 1_000).toISOString();
  assert.deepEqual(remoteRadarSignals(undefined, generatedAt, NOW_MS), []);

  const cleanRepo: RepoRemoteSnapshot = {
    repositoryId: "0123456789abcdef0123",
    name: "alpha",
    relativePath: "alpha",
    provider: "github",
    remoteHost: "github.com",
    probe: {
      checkedAt: new Date(NOW_MS - 5 * 60 * 1_000).toISOString(),
      upstreamGone: false,
      drifted: false,
      remoteBranchCount: 3,
    },
    forge: {
      syncedAt: new Date(NOW_MS - 5 * 60 * 1_000).toISOString(),
      openRequests: [],
      defaultBranchCi: { status: "success" },
      latestRemoteCommits: [],
    },
  };
  assert.deepEqual(remoteRadarSignals(cleanRepo, generatedAt, NOW_MS), []);
  assert.equal(remoteTabBadge(cleanRepo), null);

  const activeRepo: RepoRemoteSnapshot = {
    repositoryId: "abcdef0123456789abcd",
    name: "beta",
    relativePath: "beta",
    provider: "gitlab",
    remoteHost: "gitlab.example.com",
    probe: {
      checkedAt: new Date(NOW_MS - 4 * 60 * 1_000).toISOString(),
      defaultBranch: "main",
      upstreamGone: true,
      drifted: true,
      remoteBranchCount: 8,
    },
    forge: {
      syncedAt: new Date(NOW_MS - 2 * 60 * 1_000).toISOString(),
      defaultBranch: "main",
      openRequests: [
        {
          number: 11,
          title: "Fix pipeline",
          sourceBranch: "fix/ci",
          targetBranch: "main",
          draft: false,
          reviewState: "pending",
          hasConflicts: false,
          ciStatus: "running",
        },
        {
          number: 12,
          title: "Draft WIP",
          sourceBranch: "wip",
          targetBranch: "main",
          draft: true,
          reviewState: "unknown",
          hasConflicts: true,
          ciStatus: "failed",
        },
      ],
      defaultBranchCi: {
        status: "failed",
        updatedAt: new Date(NOW_MS - 3 * 60 * 1_000).toISOString(),
        failedJobs: ["test", "lint"],
      },
      latestRemoteCommits: [],
    },
  };

  const signals = remoteRadarSignals(activeRepo, generatedAt, NOW_MS);
  assert.deepEqual(
    signals.map((item) => ({
      kind: item.kind,
      label: item.label,
      tone: item.tone,
    })),
    [
      { kind: "drift", label: "drift", tone: "warning" },
      { kind: "requests", label: "2 MR", tone: "warning" },
      { kind: "ci_failed", label: "CI ✕", tone: "danger" },
    ],
  );
  assert.match(signals[0]!.hint, /via repo-observatory-remote · 4m/);
  assert.match(signals[1]!.hint, /2 open merge requests \(1 with conflicts\) on gitlab\.example\.com/);
  assert.match(signals[1]!.hint, /via repo-observatory-remote · 2m/);
  assert.match(signals[2]!.hint, /CI failed on main \(2 failed jobs\)/);
  assert.match(signals[2]!.hint, /via repo-observatory-remote · 3m/);
  assert.equal(remoteTabBadge(activeRepo)?.label, "CI ✕");

  assert.equal(
    remoteSourceLabel(generatedAt, NOW_MS),
    "via repo-observatory-remote · 12m",
  );
  assert.equal(providerLabel("gitlab"), "GitLab");
  assert.equal(providerLabel("github"), "GitHub");
  assert.equal(providerLabel("git"), "Git");
  assert.equal(ciStateMeta("failed").label, "CI failed");
  assert.equal(reviewStateMeta("changesRequested")?.label, "changes requested");
  assert.equal(reviewStateMeta("unknown"), null);
  assert.equal(fetchStatusMeta("skippedLocked").label, "skipped (locked)");
  assert.equal(hostStatusMeta("authMissing").label, "auth missing");
});

test("remoteFailureContext and probeBadgeMeta mark preserved probe/forge data as cached on 401 or degraded host", () => {
  const fourMinAgo = new Date(NOW_MS - 4 * 60 * 1_000).toISOString();
  const twoMinAgo = new Date(NOW_MS - 2 * 60 * 1_000).toISOString();
  const twentyMinAgo = new Date(NOW_MS - 20 * 60 * 1_000).toISOString();
  const eighteenHoursAgo = new Date(NOW_MS - 18 * 60 * 60 * 1_000).toISOString();

  const okHost: HostHealth = {
    provider: "gitlab",
    status: "ok",
    checkedAt: fourMinAgo,
    consecutiveFailures: 0,
  };
  const skippedHost: HostHealth = {
    provider: "gitlab",
    status: "skipped",
    checkedAt: fourMinAgo,
    consecutiveFailures: 0,
  };
  const authMissingHost: HostHealth = {
    provider: "gitlab",
    status: "authMissing",
    checkedAt: fourMinAgo,
    consecutiveFailures: 2,
    message: "gitlab returned 401 Unauthorized",
  };

  assert.equal(isHostDegraded(undefined), false);
  assert.equal(isHostDegraded(okHost), false);
  assert.equal(isHostDegraded(skippedHost), false);
  assert.equal(isHostDegraded(authMissingHost), true);

  const baseRepo: RepoRemoteSnapshot = {
    repositoryId: "0123456789abcdef0123",
    name: "portfolio",
    relativePath: "portfolio",
    provider: "gitlab",
    remoteHost: "gitlab.example.com",
    probe: {
      checkedAt: eighteenHoursAgo,
      upstreamGone: false,
      drifted: false,
      remoteBranchCount: 13,
    },
    forge: {
      syncedAt: twentyMinAgo,
      openRequests: [],
      latestRemoteCommits: [],
    },
  };

  // Healthy or skipped host with no repo error: never cached.
  assert.equal(remoteFailureContext(baseRepo, okHost, fourMinAgo), null);
  assert.equal(remoteFailureContext(baseRepo, skippedHost, fourMinAgo), null);
  assert.equal(isRemoteDataCached(eighteenHoursAgo, null), false);
  const freshProbe = probeBadgeMeta(baseRepo.probe!, false);
  assert.equal(freshProbe.label, "in sync");
  assert.match(freshProbe.toneClass, /text-success/);

  // 401 Unauthorized + repo error: older probe (18h) and forge (20m) are cached.
  const failingRepo: RepoRemoteSnapshot = {
    ...baseRepo,
    error: "No forge response received for repository",
  };
  const authFailure = remoteFailureContext(
    failingRepo,
    authMissingHost,
    fourMinAgo,
  );
  assert.ok(authFailure);
  assert.equal(authFailure.failedAt, fourMinAgo);
  assert.equal(authFailure.reason, "gitlab returned 401 Unauthorized");
  assert.equal(isRemoteDataCached(eighteenHoursAgo, authFailure), true);
  assert.equal(isRemoteDataCached(twentyMinAgo, authFailure), true);
  assert.equal(isRemoteDataCached(undefined, authFailure), true);
  assert.equal(isRemoteDataCached("not-a-date", authFailure), true);

  const cachedProbe = probeBadgeMeta(failingRepo.probe!, true);
  assert.equal(cachedProbe.label, "in sync (cached)");
  assert.match(cachedProbe.toneClass, /text-muted-foreground/);
  const cachedDrifted = probeBadgeMeta(
    { ...failingRepo.probe!, drifted: true },
    true,
  );
  assert.equal(cachedDrifted.label, "drifted (cached)");
  assert.match(cachedDrifted.toneClass, /text-muted-foreground/);

  // A probe refreshed AFTER the host 401 failure (e.g. via SSH) is not cached, while older forge is.
  const hostOnlyFailure = remoteFailureContext(
    baseRepo,
    authMissingHost,
    twoMinAgo,
  );
  assert.ok(hostOnlyFailure);
  assert.equal(hostOnlyFailure.failedAt, fourMinAgo);
  assert.equal(isRemoteDataCached(twoMinAgo, hostOnlyFailure), false);
  assert.equal(isRemoteDataCached(twentyMinAgo, hostOnlyFailure), true);

  // Single-repo error on an otherwise healthy host falls back to snapshotGeneratedAt.
  const repoOnlyFailure = remoteFailureContext(
    failingRepo,
    okHost,
    fourMinAgo,
  );
  assert.ok(repoOnlyFailure);
  assert.equal(repoOnlyFailure.failedAt, fourMinAgo);
  assert.equal(
    repoOnlyFailure.reason,
    "No forge response received for repository",
  );
  assert.equal(isRemoteDataCached(twentyMinAgo, repoOnlyFailure), true);
});

test("tree helpers format sizes, join native paths, index changed files, split lines, and filter loaded nodes", () => {
  assert.equal(formatByteSize(undefined), "—");
  assert.equal(formatByteSize(0), "0 B");
  assert.equal(formatByteSize(512), "512 B");
  assert.equal(formatByteSize(1536), "1.5 KB");
  assert.equal(formatByteSize(12 * 1024), "12 KB");
  assert.equal(formatByteSize(2.5 * 1024 * 1024), "2.5 MB");

  assert.equal(
    joinNativeRepoPath("/workspace/app/", "src/main.ts"),
    "/workspace/app/src/main.ts",
  );
  assert.equal(
    joinNativeRepoPath("C:\\Work\\App\\", "src/components/view.tsx"),
    "C:\\Work\\App\\src\\components\\view.tsx",
  );

  assert.deepEqual(splitPreviewLines(""), []);
  assert.deepEqual(splitPreviewLines("one\ntwo\n"), ["one", "two"]);
  assert.deepEqual(splitPreviewLines("one\r\ntwo"), ["one", "two"]);

  const changes: FileChange[] = [
    {
      path: "src/components/tree-viewer.tsx",
      status: "M",
      staged: false,
      unstaged: true,
      untracked: false,
      conflicted: false,
      additions: 10,
      deletions: 2,
    },
  ];
  const index = buildChangedStatusIndex(changes);
  assert.equal(index.byPath.get("src/components/tree-viewer.tsx")?.status, "M");
  assert.equal(index.dirtyDirs.has("src"), true);
  assert.equal(index.dirtyDirs.has("src/components"), true);
  assert.equal(index.dirtyDirs.has("docs"), false);

  const rootEntries: TreeEntry[] = [
    { name: "docs", path: "docs", kind: "dir" },
    { name: "src", path: "src", kind: "dir" },
    { name: "README.md", path: "README.md", kind: "file", sizeBytes: 120 },
  ];
  const listings: Record<string, DirectoryListing> = {
    src: {
      path: "src",
      truncated: false,
      entries: [
        { name: "tree.ts", path: "src/tree.ts", kind: "file", sizeBytes: 400 },
      ],
    },
  };
  assert.deepEqual(
    filterTreeEntries(rootEntries, "tree", listings).map((entry) => entry.path),
    ["src"],
  );
  assert.deepEqual(
    filterTreeEntries(rootEntries, "", listings).map((entry) => entry.path),
    ["docs", "src", "README.md"],
  );

  // Sensitive file action gating fails closed while loading or veiled and unlocks only after reveal.
  const sensitiveListing: Record<string, DirectoryListing> = {
    "": {
      path: "",
      truncated: false,
      entries: [
        { name: ".env", path: ".env", kind: "file", sizeBytes: 42, sensitive: true },
        { name: "README.md", path: "README.md", kind: "file", sizeBytes: 120 },
      ],
    },
  };
  const envEntry = findLoadedTreeEntry(".env", sensitiveListing);
  const readmeEntry = findLoadedTreeEntry("README.md", sensitiveListing);
  assert.equal(envEntry?.sensitive, true);
  assert.equal(readmeEntry?.name, "README.md");

  assert.equal(
    canOpenSelectedTreeFile({
      selectedPath: ".env",
      preview: null,
      previewLoading: true,
      selectedEntry: envEntry,
      revealedPaths: new Set(),
    }),
    false,
  );
  assert.equal(
    canOpenSelectedTreeFile({
      selectedPath: ".env",
      preview: { path: ".env", sensitive: true },
      previewLoading: false,
      selectedEntry: envEntry,
      revealedPaths: new Set(),
    }),
    false,
  );
  assert.equal(
    canOpenSelectedTreeFile({
      selectedPath: ".env",
      preview: null,
      previewLoading: false,
      selectedEntry: envEntry,
      revealedPaths: new Set(),
    }),
    false,
  );
  assert.equal(
    canOpenSelectedTreeFile({
      selectedPath: ".env",
      preview: { path: ".env", sensitive: true },
      previewLoading: false,
      selectedEntry: envEntry,
      revealedPaths: new Set([".env"]),
    }),
    true,
  );
  assert.equal(
    canOpenSelectedTreeFile({
      selectedPath: "README.md",
      preview: { path: "README.md", sensitive: false },
      previewLoading: false,
      selectedEntry: readmeEntry,
      revealedPaths: new Set(),
    }),
    true,
  );
});

test("syntax highlighting and file icon classification handle languages, multi-line tokens, and bounds", () => {
  assert.equal(detectSyntaxLanguage("src/App.tsx")?.label, "TSX");
  assert.equal(detectSyntaxLanguage("Dockerfile.prod")?.label, "Dockerfile");
  assert.equal(detectSyntaxLanguage("src-tauri/src/git.rs")?.label, "Rust");
  assert.equal(detectSyntaxLanguage("pom/Service.java")?.label, "Java");
  assert.equal(detectSyntaxLanguage("README.unknown"), null);

  const sample = [
    "/* multi-line",
    "   comment */",
    'const label: string = "<tag> & \'ok\'";',
  ].join("\n");
  const result = highlightCodeLines("src/example.ts", sample);
  assert.ok(result);
  assert.equal(result.language.id, "typescript");
  assert.equal(result.lines.length, 3);
  const [line0, line1, line2] = result.lines;
  assert.ok(line0 && line1 && line2);
  assert.equal(line0[0]?.className, "syn-comment");
  assert.equal(line1[0]?.className, "syn-comment");
  assert.equal(
    line2.map((token) => token.text).join(""),
    'const label: string = "<tag> & \'ok\'";',
  );
  assert.ok(line2.some((token) => token.className === "syn-keyword"));
  assert.ok(line2.some((token) => token.className === "syn-string"));

  // Oversized text falls back to null (plain text) instead of blocking the UI.
  assert.equal(
    highlightCodeLines("src/big.ts", "a".repeat(MAX_HIGHLIGHT_CHARS + 1)),
    null,
  );

  assert.equal(classifyFileIcon("package.json"), "package");
  assert.equal(classifyFileIcon("pnpm-lock.yaml"), "lockfile");
  assert.equal(classifyFileIcon("App.vue"), "vue");
  assert.equal(classifyFileIcon("activity.test.ts"), "test");
  assert.equal(classifyFileIcon("Service.java"), "java");
  assert.equal(classifyFileIcon("Cargo.toml"), "rust");
  assert.equal(classifyFileIcon("Dockerfile"), "docker");
  assert.equal(classifyFileIcon(".gitignore"), "git");
  assert.equal(classifyFileIcon("notes.txt"), "default");
});

test("v0.3 remote MR branch reconciliation, sorting, submodule badges, and transition events filtering", () => {
  const mrs: OpenMergeRequest[] = [
    {
      number: 1,
      title: "chore: deps",
      sourceBranch: "chore/deps",
      targetBranch: "main",
      draft: false,
      reviewState: "pending",
      hasConflicts: false,
      ciStatus: "success",
      isCurrentBranch: true,
      isAgentBranch: false,
    },
    {
      number: 2,
      title: "feat: agent refactor",
      sourceBranch: "agent/refactor",
      targetBranch: "main",
      draft: false,
      reviewState: "pending",
      hasConflicts: false,
      ciStatus: "running",
      unresolvedDiscussions: 2,
      isCurrentBranch: false,
      isAgentBranch: true,
    },
    {
      number: 3,
      title: "fix: live checked out branch",
      sourceBranch: "fix/live",
      targetBranch: "main",
      draft: false,
      reviewState: "approved",
      hasConflicts: false,
      ciStatus: "success",
      isCurrentBranch: false,
      isAgentBranch: false,
    },
  ];

  // Live localBranch overrides stale snapshot isCurrentBranch=true on MR #1.
  assert.equal(isRequestCurrentBranch(mrs[0]!, "fix/live"), false);
  assert.equal(isRequestCurrentBranch(mrs[2]!, "fix/live"), true);
  assert.equal(isRequestCurrentBranch(mrs[0]!, "HEAD"), true);
  assert.equal(isRequestAgentBranch(mrs[1]!), true);
  assert.deepEqual(
    sortOpenRequests(mrs, "fix/live").map((mr) => mr.number),
    [3, 2, 1],
  );

  // Submodule remote drift blends into the single Radar pill without adding a 2nd pill.
  const remoteSubs: SubmoduleProbeInfo[] = [
    {
      name: "shared-core",
      path: "libs/shared-core",
      url: "https://gitlab.example.com/org/shared-core.git",
      remoteHost: "gitlab.example.com",
      targetBranch: "main",
      pinnedSha: "1111111111111111111111111111111111111111",
      localHeadSha: "1111111111111111111111111111111111111111",
      remoteSha: "2222222222222222222222222222222222222222",
      drifted: true,
      localMismatch: false,
    },
  ];
  const fiveMinAgo = new Date(NOW_MS - 5 * 60 * 1_000).toISOString();
  const cleanLocalWithRemoteDrift = submoduleBadge(
    { total: 1, dirty: 0, drifted: 0, uninitialized: 0 },
    1,
    remoteSubs,
    fiveMinAgo,
    NOW_MS,
  );
  assert.ok(cleanLocalWithRemoteDrift);
  assert.equal(cleanLocalWithRemoteDrift.label, "1 sub · remote");
  assert.equal(cleanLocalWithRemoteDrift.severity, "info");
  assert.match(
    cleanLocalWithRemoteDrift.hint,
    /1 remote drifted \(libs\/shared-core\) via repo-observatory-remote · 5m/,
  );

  assert.equal(
    findRemoteSubmodule(remoteSubs, "libs/shared-core")?.drifted,
    true,
  );
  assert.equal(
    submoduleProbeStatusMeta(remoteSubs[0]!, false).label,
    "remote drifted",
  );
  assert.equal(
    submoduleProbeStatusMeta(remoteSubs[0]!, true).label,
    "remote drifted (cached)",
  );

  const subDriftRepo: RepoRemoteSnapshot = {
    repositoryId: "aaaaaaaaaaaaaaaaaaaa",
    name: "aurora-api",
    relativePath: "aurora-api",
    provider: "gitlab",
    probe: {
      checkedAt: fiveMinAgo,
      upstreamGone: false,
      drifted: false,
      remoteBranchCount: 3,
      submodules: remoteSubs,
    },
  };
  assert.equal(remoteTabBadge(subDriftRepo)?.label, "sub drift");

  // Transition events: scope, window, severity, and resolved-event suppression.
  const twoMinAgo = new Date(NOW_MS - 2 * 60 * 1_000).toISOString();
  const tenMinAgo = new Date(NOW_MS - 10 * 60 * 1_000).toISOString();
  const twoDaysAgo = new Date(NOW_MS - 48 * 60 * 60 * 1_000).toISOString();

  const events: RemoteEvent[] = [
    {
      id: "ev-recovered",
      detectedAt: twoMinAgo,
      kind: "ciRecovered",
      severity: "info",
      repositoryId: "aaaaaaaaaaaaaaaaaaaa",
      repositoryName: "aurora-api",
      relativePath: "aurora-api",
      summary: "Default-branch CI recovered on main",
    },
    {
      id: "ev-ci-failed",
      detectedAt: tenMinAgo,
      kind: "ciFailed",
      severity: "critical",
      repositoryId: "aaaaaaaaaaaaaaaaaaaa",
      repositoryName: "aurora-api",
      relativePath: "aurora-api",
      summary: "Default-branch CI failed on main (unit-tests)",
    },
    {
      id: "ev-sub-drift",
      detectedAt: tenMinAgo,
      kind: "submoduleDrifted",
      severity: "warning",
      repositoryId: "aaaaaaaaaaaaaaaaaaaa",
      repositoryName: "aurora-api",
      relativePath: "aurora-api",
      summary: "Submodule 'libs/shared-core' remote moved ahead",
      details: { submodulePath: "libs/shared-core" },
    },
    {
      id: "ev-old-other",
      detectedAt: twoDaysAgo,
      kind: "driftDetected",
      severity: "warning",
      repositoryId: "bbbbbbbbbbbbbbbbbbbb",
      repositoryName: "other-repo",
      relativePath: "other-repo",
      summary: "Origin moved ahead on main",
    },
  ];

  const scopedIds = new Set(["aaaaaaaaaaaaaaaaaaaa"]);
  assert.equal(
    filterRemoteEvents(events, { repositoryIds: scopedIds, now: NOW_MS }).length,
    3,
  );
  assert.equal(
    filterRemoteEvents(events, {
      repositoryIds: scopedIds,
      window: "1h",
      minSeverity: "warning",
      now: NOW_MS,
    }).length,
    2,
  );

  // ev-ci-failed is superseded by ev-recovered, while ev-sub-drift remains active.
  assert.equal(
    isRemoteEventResolved(events[1]!, [events[0]!], subDriftRepo),
    true,
  );
  assert.equal(
    isRemoteEventResolved(events[2]!, [events[0]!, events[1]!], subDriftRepo),
    false,
  );

  const snapshot: RemoteSnapshot = {
    schemaVersion: 1,
    generatedAt: twoMinAgo,
    root: "/tmp/ws",
    hosts: {},
    repositories: { aaaaaaaaaaaaaaaaaaaa: subDriftRepo },
  };
  const summary = activeRemoteEventsSummary(events, {
    repositoryIds: scopedIds,
    window: "24h",
    snapshot,
    now: NOW_MS,
  });
  assert.equal(summary.totalScoped, 3);
  assert.equal(summary.recentCount, 3);
  assert.equal(summary.activeCritical, 0);
  assert.equal(summary.activeWarning, 1);
  assert.equal(summary.highestActiveSeverity, "warning");
  assert.equal(remoteEventKindMeta("submoduleDrifted").label, "sub drift");
  assert.equal(remoteEventKindMeta("unknown").label, "transition");
});

test("live-refresh structural equality preserves references for unchanged diffs, previews, and listings", () => {
  assert.equal(
    isSameDiffResult(
      { patch: "+a\n", binary: false, truncated: false },
      { patch: "+a\n", binary: false, truncated: false },
    ),
    true,
  );
  assert.equal(
    isSameDiffResult(
      { patch: "+a\n", binary: false, truncated: false },
      { patch: "+b\n", binary: false, truncated: false },
    ),
    false,
  );
  assert.equal(
    isSameFilePreview(
      {
        path: "src/app.ts",
        sizeBytes: 12,
        binary: false,
        truncated: false,
        sensitive: false,
        content: "const x = 1;",
      },
      {
        path: "src/app.ts",
        sizeBytes: 12,
        binary: false,
        truncated: false,
        sensitive: false,
        content: "const x = 1;",
      },
    ),
    true,
  );
  assert.equal(
    isSameFilePreview(
      {
        path: "src/app.ts",
        sizeBytes: 12,
        binary: false,
        truncated: false,
        sensitive: false,
        content: "const x = 1;",
      },
      {
        path: "src/app.ts",
        sizeBytes: 12,
        binary: false,
        truncated: false,
        sensitive: false,
        content: "const x = 2;",
      },
    ),
    false,
  );
  assert.equal(
    isSameDirectoryListing(
      {
        path: "src",
        truncated: false,
        entries: [{ name: "a.ts", path: "src/a.ts", kind: "file", sizeBytes: 10 }],
      },
      {
        path: "src",
        truncated: false,
        entries: [{ name: "a.ts", path: "src/a.ts", kind: "file", sizeBytes: 10 }],
      },
    ),
    true,
  );
  assert.equal(
    isSameDirectoryListing(
      {
        path: "src",
        truncated: false,
        entries: [{ name: "a.ts", path: "src/a.ts", kind: "file", sizeBytes: 10 }],
      },
      {
        path: "src",
        truncated: false,
        entries: [
          { name: "a.ts", path: "src/a.ts", kind: "file", sizeBytes: 10 },
          { name: "b.ts", path: "src/b.ts", kind: "file", sizeBytes: 20 },
        ],
      },
    ),
    false,
  );
});

test("reconcileSameRepoDetail avoids destructive reloads in Compare mode, auto-selects on clean-to-dirty, and preserves mounted diffs", () => {
  const makeDetail = (
    overrides: Partial<{
      summary: Partial<ReturnType<typeof repo>>;
      files: Array<{
        path: string;
        status: string;
        staged: boolean;
        unstaged: boolean;
        untracked: boolean;
        conflicted: boolean;
        additions: number;
        deletions: number;
        binary: boolean;
      }>;
      refs: string[];
      headHash: string;
      branches: Array<{
        name: string;
        shortHash: string;
        upstream: string | null;
        upstreamGone: boolean;
        ahead: number;
        behind: number;
        committedAt: string | null;
        isCurrent: boolean;
        isAgentBranch: boolean;
        mergedIntoBase: boolean;
        worktreePath: string | null;
      }>;
    }> = {},
  ) => ({
    repository: repo("alpha", overrides.summary),
    files: overrides.files ?? [],
    refs: overrides.refs ?? ["main", "origin/main"],
    commits: {
      recent: overrides.headHash
        ? [
            {
              hash: overrides.headHash,
              shortHash: overrides.headHash.slice(0, 7),
              subject: "feat",
              author: "Arthur",
              authoredAt: "2026-12-11T10:00:00.000Z",
            },
          ]
        : [],
      ahead: [],
      behind: [],
      aheadTruncated: false,
      behindTruncated: false,
    },
    branches: overrides.branches ?? [
      {
        name: "main",
        shortHash: "1111111",
        upstream: "origin/main",
        upstreamGone: false,
        ahead: 0,
        behind: 0,
        committedAt: null,
        isCurrent: true,
        isAgentBranch: false,
        mergedIntoBase: false,
        worktreePath: null,
      },
    ],
    branchesTruncated: false,
  });

  const clean = makeDetail({ headHash: "1111111111111111111111111111111111111111" });
  const dirtyUnstaged = makeDetail({
    headHash: "1111111111111111111111111111111111111111",
    summary: { unstaged: 1, additions: 3 },
    files: [
      {
        path: "src/a.ts",
        status: "M",
        staged: false,
        unstaged: true,
        untracked: false,
        conflicted: false,
        additions: 3,
        deletions: 0,
        binary: false,
      },
    ],
  });
  const dirtyUntracked = makeDetail({
    headHash: "1111111111111111111111111111111111111111",
    summary: { untracked: 1, additions: 5 },
    files: [
      {
        path: "src/new.ts",
        status: "??",
        staged: false,
        unstaged: false,
        untracked: true,
        conflicted: false,
        additions: 5,
        deletions: 0,
        binary: false,
      },
    ],
  });
  const afterCommit = makeDetail({
    headHash: "2222222222222222222222222222222222222222",
    summary: { ahead: 1 },
  });

  // 1. Working-tree edits do NOT reload Compare mode (ref...HEAD unchanged).
  assert.equal(compareContextFingerprint(clean), compareContextFingerprint(dirtyUnstaged));
  assert.deepEqual(
    reconcileSameRepoDetail({
      previousDetail: clean,
      nextDetail: dirtyUnstaged,
      mode: "compare",
      diffPath: "src/a.ts",
      compareRef: "origin/main",
    }),
    {
      nextMode: "compare",
      nextPath: "src/a.ts",
      nextCompareRef: "origin/main",
      resetDiff: false,
      resetBranchDiff: false,
      reloadDiff: false,
      reloadBranchDiff: false,
    },
  );

  // 2. A real commit DOES reload Compare mode without destroying the mounted diff.
  assert.deepEqual(
    reconcileSameRepoDetail({
      previousDetail: dirtyUnstaged,
      nextDetail: afterCommit,
      mode: "compare",
      diffPath: "src/a.ts",
      compareRef: "origin/main",
    }),
    {
      nextMode: "compare",
      nextPath: "src/a.ts",
      nextCompareRef: "origin/main",
      resetDiff: false,
      resetBranchDiff: false,
      reloadDiff: true,
      reloadBranchDiff: true,
    },
  );

  // 3. Clean -> dirty in active Unstaged mode auto-selects the first file.
  assert.deepEqual(
    reconcileSameRepoDetail({
      previousDetail: clean,
      nextDetail: dirtyUnstaged,
      mode: "unstaged",
      diffPath: null,
      compareRef: "origin/main",
    }),
    {
      nextMode: "unstaged",
      nextPath: "src/a.ts",
      nextCompareRef: "origin/main",
      resetDiff: true,
      resetBranchDiff: false,
      reloadDiff: true,
      reloadBranchDiff: false,
    },
  );

  // 4. Clean -> untracked switches from empty Unstaged to Untracked and selects it.
  assert.deepEqual(
    reconcileSameRepoDetail({
      previousDetail: clean,
      nextDetail: dirtyUntracked,
      mode: "unstaged",
      diffPath: null,
      compareRef: "origin/main",
    }),
    {
      nextMode: "untracked",
      nextPath: "src/new.ts",
      nextCompareRef: "origin/main",
      resetDiff: true,
      resetBranchDiff: false,
      reloadDiff: true,
      reloadBranchDiff: false,
    },
  );

  // 5. Explicit empty Staged mode on an already-dirty repo is NOT hijacked.
  assert.deepEqual(
    reconcileSameRepoDetail({
      previousDetail: dirtyUnstaged,
      nextDetail: dirtyUnstaged,
      mode: "staged",
      diffPath: null,
      compareRef: "origin/main",
    }),
    {
      nextMode: "staged",
      nextPath: null,
      nextCompareRef: "origin/main",
      resetDiff: false,
      resetBranchDiff: false,
      reloadDiff: false,
      reloadBranchDiff: false,
    },
  );

  // 6. Staying on the same edited file keeps resetDiff=false (stale-while-revalidate).
  assert.deepEqual(
    reconcileSameRepoDetail({
      previousDetail: dirtyUnstaged,
      nextDetail: dirtyUnstaged,
      mode: "unstaged",
      diffPath: "src/a.ts",
      compareRef: "origin/main",
    }),
    {
      nextMode: "unstaged",
      nextPath: "src/a.ts",
      nextCompareRef: "origin/main",
      resetDiff: false,
      resetBranchDiff: false,
      reloadDiff: true,
      reloadBranchDiff: false,
    },
  );

  // 7. Secondary branch commit changes branchesHeadSignature even when HEAD is stable.
  const otherBranchMoved = [
    ...clean.branches,
    {
      name: "agent/fix",
      shortHash: "aaaaaaa",
      upstream: null,
      upstreamGone: false,
      ahead: 0,
      behind: 0,
      committedAt: null,
      isCurrent: false,
      isAgentBranch: true,
      mergedIntoBase: false,
      worktreePath: null,
    },
  ];
  const otherBranchMovedAgain = [
    ...clean.branches,
    { ...otherBranchMoved[1]!, shortHash: "bbbbbbb" },
  ];
  assert.notEqual(
    branchesHeadSignature(otherBranchMoved),
    branchesHeadSignature(otherBranchMovedAgain),
  );

  // 8. repositorySummaryChanged skips unchanged repos during unrelated full rescans.
  assert.equal(repositorySummaryChanged(clean.repository, repo("alpha")), false);
  assert.equal(
    repositorySummaryChanged(clean.repository, dirtyUnstaged.repository),
    true,
  );
  assert.equal(
    repositorySummaryChanged(clean.repository, {
      ...clean.repository,
      worktreeOverlaps: [
        {
          siblingId: "sibling-1",
          siblingName: "alpha-wt",
          siblingBranch: "agent/fix",
          paths: ["src/a.ts"],
          totalPaths: 1,
        },
      ],
    }),
    true,
  );
});

test("Tombaugh baseline comparator captures locked order and detects factual fleet deltas", () => {
  const alpha = repo("alpha", {
    branch: "main",
    staged: 0,
    unstaged: 1,
    worktrees: [
      {
        path: "/workspace/alpha",
        branch: "main",
        head: "1111111111111111",
        isMain: true,
        isBare: false,
        isDetached: false,
      },
    ],
  });
  const beta = repo("beta", {
    branch: "agent/work",
    staged: 2,
    unstaged: 0,
    worktrees: [
      {
        path: "/workspace/beta",
        branch: "agent/work",
        head: "2222222222222222",
        isMain: true,
        isBare: false,
        isDetached: false,
      },
    ],
  });
  const gamma = repo("gamma", { branch: "main" });

  const remoteBefore = new Map<string, RepoRemoteSnapshot>();
  const sessionsBefore = new Map<string, ActiveAgentSession[]>();
  const baseline = captureTombaughBaseline(
    [alpha, beta, gamma],
    remoteBefore,
    sessionsBefore,
    "/workspace",
    "2026-12-16T10:00:00.000Z",
  );
  assert.deepEqual(baseline.order, [alpha.id, beta.id, gamma.id]);

  // Simulate post-agent fleet state:
  // - alpha moved HEAD, added 2 files, and gained a worktree overlap
  // - beta returned clean on main
  // - gamma disappeared; delta appeared
  const alphaAfter = {
    ...alpha,
    unstaged: 3,
    worktrees: [
      { ...alpha.worktrees[0]!, head: "aaaaaaaaaaaa9999" },
      {
        path: "/workspace/alpha-wt",
        branch: "agent/rounding",
        head: "aaaaaaaaaaaa9999",
        isMain: false,
        isBare: false,
        isDetached: false,
      },
    ],
    worktreeOverlaps: [
      {
        siblingId: "wt-1",
        siblingName: "alpha-wt",
        siblingBranch: "agent/rounding",
        paths: ["src/rounding.rs"],
        totalPaths: 1,
      },
    ],
  };
  const betaAfter = { ...beta, branch: "main", staged: 0 };
  const deltaRepo = repo("delta", { branch: "main" });

  const comparison = compareWithTombaughBaseline(
    baseline,
    [alphaAfter, betaAfter, deltaRepo],
    remoteBefore,
    sessionsBefore,
  );
  assert.equal(comparison.changedCount, 2);
  assert.equal(comparison.addedCount, 1);
  assert.deepEqual(comparison.removedIds, [gamma.id]);
  assert.deepEqual(comparison.deltas.get(alpha.id), {
    kind: "changed",
    chips: ["HEAD", "+2f", "+1 wt"],
  });
  assert.deepEqual(comparison.deltas.get(beta.id), {
    kind: "changed",
    chips: ["branch", "clean"],
  });
  assert.deepEqual(comparison.deltas.get(deltaRepo.id), {
    kind: "added",
    chips: ["new"],
  });
});

test("detectCiFailureShift and ciFailureShiftFromEvents catch job-set changes behind steady-red CI", () => {
  const prevRepo: RepoRemoteSnapshot = {
    repositoryId: "r1",
    name: "payment-service",
    relativePath: "payment-service",
    provider: "gitlab",
    forge: {
      syncedAt: "2026-12-16T10:12:00.000Z",
      openRequests: [],
      latestRemoteCommits: [],
      defaultBranchCi: {
        status: "failed",
        failedJobs: ["integration-postgres"],
      },
    },
  };
  const sameFailure: RepoRemoteSnapshot = {
    ...prevRepo,
    forge: {
      ...prevRepo.forge!,
      syncedAt: "2026-12-16T11:00:00.000Z",
      defaultBranchCi: {
        status: "failed",
        failedJobs: ["integration-postgres"],
      },
    },
  };
  const shiftedFailure: RepoRemoteSnapshot = {
    ...prevRepo,
    forge: {
      ...prevRepo.forge!,
      syncedAt: "2026-12-16T12:41:00.000Z",
      defaultBranchCi: {
        status: "failed",
        failedJobs: ["typescript-check"],
      },
    },
  };
  const recovered: RepoRemoteSnapshot = {
    ...prevRepo,
    forge: {
      ...prevRepo.forge!,
      syncedAt: "2026-12-16T13:00:00.000Z",
      defaultBranchCi: {
        status: "success",
        failedJobs: [],
      },
    },
  };

  assert.equal(
    detectCiFailureShift(prevRepo, sameFailure, "2026-12-16T11:00:00.000Z"),
    null,
  );
  const shift = detectCiFailureShift(
    prevRepo,
    shiftedFailure,
    "2026-12-16T12:41:00.000Z",
  );
  assert.deepEqual(shift, {
    detectedAt: "2026-12-16T12:41:00.000Z",
    addedJobs: ["typescript-check"],
    removedJobs: ["integration-postgres"],
    previousJobs: ["integration-postgres"],
    currentJobs: ["typescript-check"],
  });
  assert.equal(
    detectCiFailureShift(shiftedFailure, recovered, "2026-12-16T13:00:00.000Z"),
    null,
  );

  // Persisted `ciFailureChanged` event surfaces while CI is still failed, clears once recovered.
  const persistedEvent: RemoteEvent = {
    id: "evt-1",
    detectedAt: "2026-12-16T12:41:00.000Z",
    kind: "ciFailureChanged",
    severity: "critical",
    repositoryId: "r1",
    repositoryName: "payment-service",
    relativePath: "payment-service",
    summary: "CI failure jobs changed",
    details: {
      previousFailedJobs: ["integration-postgres"],
      failedJobs: ["typescript-check"],
    },
  };
  const fromEvents = ciFailureShiftFromEvents([persistedEvent], shiftedFailure);
  assert.deepEqual(fromEvents?.addedJobs, ["typescript-check"]);
  assert.deepEqual(fromEvents?.removedJobs, ["integration-postgres"]);
  assert.equal(ciFailureShiftFromEvents([persistedEvent], recovered), null);
});
