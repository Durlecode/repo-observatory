import type {
  CiState,
  EventSeverity,
  FetchStatus,
  ForgeProvider,
  HostHealth,
  HostStatus,
  OpenMergeRequest,
  ProbeInfo,
  RemoteEvent,
  RemoteEventKind,
  RemoteSnapshot,
  RepoRemoteSnapshot,
  ReviewState,
  SubmoduleProbeInfo,
} from "@/lib/contracts";
import {
  formatActivityAge,
  formatExactDateTime,
  pluralize,
} from "@/lib/format";

export const REMOTE_COMPANION_NAME = "repo-observatory-remote";

export type RemoteRadarSignalTone = "info" | "warning" | "danger" | "neutral";

export type RemoteRadarSignal = {
  kind: "drift" | "requests" | "ci_failed";
  label: string;
  hint: string;
  tone: RemoteRadarSignalTone;
};

export type RemoteStatusMeta = {
  label: string;
  toneClass: string;
};

export type RemoteFailureContext = {
  failedAt: string | null;
  failedAtMs: number | null;
  reason: string;
};

/**
 * Detected composition shift within a steady-red default-branch CI state
 * ("Le rouge dans le rouge"): overall status remained `failed`, while the set
 * of failing jobs changed.
 */
export type CiFailureShift = {
  detectedAt: string;
  addedJobs: string[];
  removedJobs: string[];
  previousJobs: string[];
  currentJobs: string[];
};

function normalizeJobSet(jobs: readonly string[] | undefined): string[] {
  if (!jobs || jobs.length === 0) {
    return [];
  }
  return Array.from(
    new Set(jobs.map((job) => job.trim()).filter((job) => job.length > 0)),
  ).sort((left, right) => left.localeCompare(right));
}

/**
 * Compares two consecutive `RepoRemoteSnapshot` observations for the same
 * repository and returns a `CiFailureShift` when both report `failed` CI on
 * the default branch with a genuinely different set of failing job names.
 */
export function detectCiFailureShift(
  previous: RepoRemoteSnapshot | undefined,
  next: RepoRemoteSnapshot | undefined,
  detectedAt: string,
): CiFailureShift | null {
  const prevCi = previous?.forge?.defaultBranchCi;
  const nextCi = next?.forge?.defaultBranchCi;
  if (!prevCi || !nextCi) {
    return null;
  }
  if (prevCi.status !== "failed" || nextCi.status !== "failed") {
    return null;
  }
  const previousJobs = normalizeJobSet(prevCi.failedJobs);
  const currentJobs = normalizeJobSet(nextCi.failedJobs);
  if (previousJobs.length === 0 || currentJobs.length === 0) {
    return null;
  }
  const prevSet = new Set(previousJobs);
  const nextSet = new Set(currentJobs);
  const addedJobs = currentJobs.filter((job) => !prevSet.has(job));
  const removedJobs = previousJobs.filter((job) => !nextSet.has(job));
  if (addedJobs.length === 0 && removedJobs.length === 0) {
    return null;
  }
  return {
    detectedAt,
    addedJobs,
    removedJobs,
    previousJobs,
    currentJobs,
  };
}

/**
 * Derives a `CiFailureShift` from persisted `ciFailureChanged` events in
 * `remote-events.json` when the repository's CI is still failing.
 */
export function ciFailureShiftFromEvents(
  events: readonly RemoteEvent[],
  repoSnapshot: RepoRemoteSnapshot | undefined,
): CiFailureShift | null {
  if (repoSnapshot?.forge?.defaultBranchCi?.status !== "failed") {
    return null;
  }
  for (let index = 0; index < events.length; index += 1) {
    const event = events[index];
    if (!event) {
      continue;
    }
    if (event.kind === "ciRecovered") {
      return null;
    }
    if (event.kind === "ciFailureChanged") {
      const previousJobs = normalizeJobSet(event.details?.previousFailedJobs);
      const currentJobs = normalizeJobSet(
        event.details?.failedJobs ?? repoSnapshot.forge.defaultBranchCi.failedJobs,
      );
      const prevSet = new Set(previousJobs);
      const nextSet = new Set(currentJobs);
      const addedJobs = currentJobs.filter((job) => !prevSet.has(job));
      const removedJobs = previousJobs.filter((job) => !nextSet.has(job));
      if (addedJobs.length > 0 || removedJobs.length > 0) {
        return {
          detectedAt: event.detectedAt,
          addedJobs,
          removedJobs,
          previousJobs,
          currentJobs,
        };
      }
    }
  }
  return null;
}

const CACHED_BADGE_TONE =
  "border-border/70 bg-muted/40 text-muted-foreground";

export function isHostDegraded(hostHealth: HostHealth | undefined): boolean {
  if (!hostHealth) {
    return false;
  }
  return (
    hostHealth.status === "authMissing" ||
    hostHealth.status === "unreachable" ||
    hostHealth.status === "degraded"
  );
}

/**
 * Returns the active failure context for a repository when either the repository recorded a sync
 * error or its host is degraded (`authMissing`, `unreachable`, `degraded`). Used to distinguish
 * preserved historical probe/fetch/forge payloads from fresh verified data.
 */
export function remoteFailureContext(
  remote: RepoRemoteSnapshot,
  hostHealth: HostHealth | undefined,
  snapshotGeneratedAt: string | undefined,
): RemoteFailureContext | null {
  const repoError = remote.error?.trim();
  const hasRepoError = Boolean(repoError);
  const hostDegraded = isHostDegraded(hostHealth);

  if (!hasRepoError && !hostDegraded) {
    return null;
  }

  let failedAt: string | null = null;
  let failedAtMs: number | null = null;

  const considerTimestamp = (timestamp: string | null | undefined) => {
    if (!timestamp) {
      return;
    }
    const parsed = Date.parse(timestamp);
    if (Number.isNaN(parsed)) {
      return;
    }
    if (failedAtMs === null || parsed > failedAtMs) {
      failedAtMs = parsed;
      failedAt = timestamp;
    }
  };

  if (hostDegraded) {
    considerTimestamp(hostHealth?.checkedAt);
  }
  if (hasRepoError) {
    considerTimestamp(snapshotGeneratedAt);
  }

  const hostReason =
    hostDegraded && hostHealth
      ? hostHealth.message?.trim() || hostStatusMeta(hostHealth.status).label
      : null;

  return {
    failedAt,
    failedAtMs,
    reason: hostReason || repoError || "remote sync error",
  };
}

/**
 * Returns true when a remote section's timestamp predates an active failure context, meaning the
 * rendered data was preserved from an earlier successful run rather than verified by the latest
 * check.
 */
export function isRemoteDataCached(
  sectionTimestamp: string | null | undefined,
  failure: RemoteFailureContext | null,
): boolean {
  if (!failure) {
    return false;
  }
  if (failure.failedAtMs === null) {
    return true;
  }
  if (!sectionTimestamp) {
    return true;
  }
  const sectionMs = Date.parse(sectionTimestamp);
  if (Number.isNaN(sectionMs)) {
    return true;
  }
  return sectionMs < failure.failedAtMs;
}

export function probeBadgeMeta(
  probe: ProbeInfo,
  cached: boolean,
): RemoteStatusMeta {
  if (cached) {
    return {
      label: probe.drifted ? "drifted (cached)" : "in sync (cached)",
      toneClass: CACHED_BADGE_TONE,
    };
  }
  if (probe.drifted) {
    return {
      label: "drifted",
      toneClass: probe.upstreamGone
        ? "border-warning/40 bg-warning/10 text-warning"
        : "border-info/35 bg-info/10 text-info",
    };
  }
  return {
    label: "in sync",
    toneClass: "border-success/35 bg-success/10 text-success",
  };
}

export function providerLabel(provider: ForgeProvider): string {
  switch (provider) {
    case "gitlab":
      return "GitLab";
    case "github":
      return "GitHub";
    default:
      return "Git";
  }
}

export function requestTerminology(provider: ForgeProvider): {
  singular: string;
  plural: string;
  short: string;
} {
  if (provider === "gitlab") {
    return {
      singular: "open merge request",
      plural: "open merge requests",
      short: "MR",
    };
  }
  return {
    singular: "open pull request",
    plural: "open pull requests",
    short: "PR",
  };
}

export function remoteSourceLabel(
  timestamp: string | null | undefined,
  now: number,
): string {
  if (!timestamp) {
    return `via ${REMOTE_COMPANION_NAME}`;
  }
  return `via ${REMOTE_COMPANION_NAME} · ${formatActivityAge(timestamp, now)}`;
}

export function remoteSourceExact(
  timestamp: string | null | undefined,
  now: number,
): string {
  if (!timestamp) {
    return `via ${REMOTE_COMPANION_NAME}`;
  }
  return `${remoteSourceLabel(timestamp, now)} (${formatExactDateTime(timestamp)})`;
}

/**
 * Reconciles whether an open MR/PR matches the repository's active local branch.
 * Live local branch state from FSEvents takes precedence over the snapshot boolean
 * so switching branches never leaves a stale `current` marker.
 */
export function isRequestCurrentBranch(
  request: OpenMergeRequest,
  localBranch?: string | null,
): boolean {
  const trimmed = localBranch?.trim();
  if (trimmed && trimmed !== "HEAD") {
    return request.sourceBranch === trimmed;
  }
  return Boolean(request.isCurrentBranch);
}

export function isRequestAgentBranch(request: OpenMergeRequest): boolean {
  return (
    Boolean(request.isAgentBranch) || request.sourceBranch.startsWith("agent/")
  );
}

/**
 * Stably surfaces the current branch's open request(s) first, then agent-branch
 * requests, while preserving the companion's original ordering within each tier.
 */
export function sortOpenRequests(
  requests: readonly OpenMergeRequest[],
  localBranch?: string | null,
): OpenMergeRequest[] {
  const rank = (request: OpenMergeRequest): number => {
    if (isRequestCurrentBranch(request, localBranch)) {
      return 0;
    }
    if (isRequestAgentBranch(request)) {
      return 1;
    }
    return 2;
  };
  return requests
    .map((request, index) => ({ request, index, tier: rank(request) }))
    .sort((left, right) => left.tier - right.tier || left.index - right.index)
    .map((entry) => entry.request);
}

/**
 * Computes discrete, strictly factual Radar micro-signals for one repository from the optional
 * offline `remote-snapshot.json` cache. Returns an empty array when the repository is absent or
 * has no notable remote signal.
 */
export function remoteRadarSignals(
  repo: RepoRemoteSnapshot | undefined,
  snapshotGeneratedAt: string | undefined,
  now: number,
  localBranch?: string | null,
): RemoteRadarSignal[] {
  if (!repo) {
    return [];
  }

  const signals: RemoteRadarSignal[] = [];

  if (repo.probe?.drifted) {
    const timestamp = repo.probe.checkedAt || snapshotGeneratedAt;
    const detail = repo.probe.upstreamGone
      ? "Remote branch drifted from local tracking ref (tracked upstream is gone on remote)."
      : "Remote branch drifted from local tracking ref.";
    signals.push({
      kind: "drift",
      label: "drift",
      hint: `${detail} ${remoteSourceLabel(timestamp, now)}.`,
      tone: repo.probe.upstreamGone ? "warning" : "info",
    });
  }

  const openRequests = repo.forge?.openRequests ?? [];
  if (openRequests.length > 0) {
    const terms = requestTerminology(repo.provider);
    const timestamp = repo.forge?.syncedAt || snapshotGeneratedAt;
    const hostSuffix = repo.remoteHost ? ` on ${repo.remoteHost}` : "";
    const conflictCount = openRequests.filter((req) => req.hasConflicts).length;
    const unresolvedCount = openRequests.reduce(
      (sum, req) => sum + Math.max(0, req.unresolvedDiscussions ?? 0),
      0,
    );
    const currentCount = openRequests.filter((req) =>
      isRequestCurrentBranch(req, localBranch),
    ).length;
    const details: string[] = [];
    if (currentCount > 0) {
      details.push("matches current branch");
    }
    if (conflictCount > 0) {
      details.push(`${conflictCount} with conflicts`);
    }
    if (unresolvedCount > 0) {
      details.push(pluralize(unresolvedCount, "unresolved discussion"));
    }
    const detailSuffix = details.length > 0 ? ` (${details.join(", ")})` : "";
    const needsAttention = conflictCount > 0 || unresolvedCount > 0;
    signals.push({
      kind: "requests",
      label: `${openRequests.length} ${terms.short}`,
      hint: `${pluralize(openRequests.length, terms.singular, terms.plural)}${detailSuffix}${hostSuffix}. ${remoteSourceLabel(timestamp, now)}.`,
      tone: needsAttention ? "warning" : "neutral",
    });
  }

  const defaultCi = repo.forge?.defaultBranchCi;
  if (defaultCi?.status === "failed") {
    const timestamp =
      defaultCi.updatedAt || repo.forge?.syncedAt || snapshotGeneratedAt;
    const branch =
      repo.forge?.defaultBranch ?? repo.probe?.defaultBranch ?? "default branch";
    const failedJobsCount = defaultCi.failedJobs?.length ?? 0;
    const jobsSuffix =
      failedJobsCount > 0
        ? ` (${pluralize(failedJobsCount, "failed job")})`
        : "";
    signals.push({
      kind: "ci_failed",
      label: "CI ✕",
      hint: `CI failed on ${branch}${jobsSuffix}. ${remoteSourceLabel(timestamp, now)}.`,
      tone: "danger",
    });
  }

  return signals;
}

export function remoteTabBadge(
  repo: RepoRemoteSnapshot,
): RemoteStatusMeta | null {
  if (repo.forge?.defaultBranchCi?.status === "failed") {
    return {
      label: "CI ✕",
      toneClass: "text-danger",
    };
  }
  const openRequests = repo.forge?.openRequests ?? [];
  if (openRequests.length > 0) {
    const terms = requestTerminology(repo.provider);
    const needsAttention = openRequests.some(
      (req) => req.hasConflicts || (req.unresolvedDiscussions ?? 0) > 0,
    );
    return {
      label: `${openRequests.length} ${terms.short}`,
      toneClass: needsAttention ? "text-warning" : "text-muted-foreground/80",
    };
  }
  if (repo.probe?.drifted) {
    return {
      label: "drift",
      toneClass: repo.probe.upstreamGone ? "text-warning" : "text-info",
    };
  }
  const driftedSubmodules = (repo.probe?.submodules ?? []).filter(
    (sub) => sub.drifted,
  ).length;
  if (driftedSubmodules > 0) {
    return {
      label: "sub drift",
      toneClass: "text-info",
    };
  }
  return null;
}

export function submoduleProbeStatusMeta(
  submodule: SubmoduleProbeInfo,
  cached: boolean,
): RemoteStatusMeta {
  if (submodule.error) {
    return {
      label: "probe error",
      toneClass: "border-danger/40 bg-danger/10 text-danger",
    };
  }
  if (cached) {
    return {
      label: submodule.drifted ? "remote drifted (cached)" : "in sync (cached)",
      toneClass: CACHED_BADGE_TONE,
    };
  }
  if (submodule.drifted) {
    return {
      label: "remote drifted",
      toneClass: "border-info/35 bg-info/10 text-info",
    };
  }
  return {
    label: "in sync",
    toneClass: "border-success/35 bg-success/10 text-success",
  };
}

export function findRemoteSubmodule(
  submodules: readonly SubmoduleProbeInfo[] | undefined,
  path: string,
): SubmoduleProbeInfo | undefined {
  if (!submodules || submodules.length === 0) {
    return undefined;
  }
  const normalized = path.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
  return submodules.find(
    (sub) =>
      sub.path.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "") === normalized,
  );
}

export function ciStateMeta(status: CiState): RemoteStatusMeta {
  switch (status) {
    case "success":
      return {
        label: "CI passed",
        toneClass: "border-success/35 bg-success/10 text-success",
      };
    case "failed":
      return {
        label: "CI failed",
        toneClass: "border-danger/40 bg-danger/10 text-danger",
      };
    case "running":
      return {
        label: "CI running",
        toneClass: "border-info/35 bg-info/10 text-info",
      };
    case "pending":
      return {
        label: "CI pending",
        toneClass: "border-warning/35 bg-warning/10 text-warning",
      };
    case "canceled":
      return {
        label: "CI canceled",
        toneClass: "border-border/70 bg-muted/40 text-muted-foreground",
      };
    case "none":
      return {
        label: "no CI",
        toneClass: "border-border/60 bg-muted/30 text-muted-foreground",
      };
    default:
      return {
        label: "CI unknown",
        toneClass: "border-border/60 bg-muted/30 text-muted-foreground",
      };
  }
}

export function reviewStateMeta(state: ReviewState): RemoteStatusMeta | null {
  switch (state) {
    case "approved":
      return {
        label: "approved",
        toneClass: "border-success/35 bg-success/10 text-success",
      };
    case "changesRequested":
      return {
        label: "changes requested",
        toneClass: "border-warning/40 bg-warning/10 text-warning",
      };
    case "pending":
      return {
        label: "review pending",
        toneClass: "border-border/70 bg-muted/35 text-muted-foreground",
      };
    default:
      return null;
  }
}

export function fetchStatusMeta(status: FetchStatus): RemoteStatusMeta {
  switch (status) {
    case "updated":
      return {
        label: "updated",
        toneClass: "border-info/35 bg-info/10 text-info",
      };
    case "upToDate":
      return {
        label: "up to date",
        toneClass: "border-success/35 bg-success/10 text-success",
      };
    case "skippedLocked":
      return {
        label: "skipped (locked)",
        toneClass: "border-warning/35 bg-warning/10 text-warning",
      };
    case "skippedNoRemote":
      return {
        label: "no remote",
        toneClass: "border-border/70 bg-muted/35 text-muted-foreground",
      };
    case "skippedUnreachable":
      return {
        label: "unreachable",
        toneClass: "border-warning/40 bg-warning/10 text-warning",
      };
    case "failed":
      return {
        label: "failed",
        toneClass: "border-danger/40 bg-danger/10 text-danger",
      };
    default:
      return {
        label: "unknown",
        toneClass: "border-border/70 bg-muted/35 text-muted-foreground",
      };
  }
}

export function hostStatusMeta(status: HostStatus): RemoteStatusMeta {
  switch (status) {
    case "ok":
      return {
        label: "ok",
        toneClass: "border-success/35 bg-success/10 text-success",
      };
    case "degraded":
      return {
        label: "degraded",
        toneClass: "border-warning/40 bg-warning/10 text-warning",
      };
    case "unreachable":
      return {
        label: "unreachable",
        toneClass: "border-danger/40 bg-danger/10 text-danger",
      };
    case "authMissing":
      return {
        label: "auth missing",
        toneClass: "border-warning/40 bg-warning/10 text-warning",
      };
    case "skipped":
      return {
        label: "skipped",
        toneClass: "border-border/70 bg-muted/35 text-muted-foreground",
      };
    default:
      return {
        label: "unknown",
        toneClass: "border-border/70 bg-muted/35 text-muted-foreground",
      };
  }
}

export type RemoteEventsWindow = "1h" | "24h" | "7d" | "all";
export type RemoteEventsSeverityFilter = "all" | "warning" | "critical";

export const REMOTE_EVENTS_WINDOW_OPTIONS: readonly {
  value: RemoteEventsWindow;
  label: string;
  ms: number | null;
}[] = [
  { value: "1h", label: "1h", ms: 60 * 60 * 1_000 },
  { value: "24h", label: "24h", ms: 24 * 60 * 60 * 1_000 },
  { value: "7d", label: "7d", ms: 7 * 24 * 60 * 60 * 1_000 },
  { value: "all", label: "All", ms: null },
];

export const REMOTE_EVENTS_SEVERITY_OPTIONS: readonly {
  value: RemoteEventsSeverityFilter;
  label: string;
}[] = [
  { value: "all", label: "All" },
  { value: "warning", label: "Warning+" },
  { value: "critical", label: "Critical" },
];

function severityRank(severity: EventSeverity): number {
  switch (severity) {
    case "critical":
      return 3;
    case "warning":
      return 2;
    case "info":
      return 1;
    default:
      return 0;
  }
}

export function remoteEventWindowMs(window: RemoteEventsWindow): number | null {
  return (
    REMOTE_EVENTS_WINDOW_OPTIONS.find((opt) => opt.value === window)?.ms ?? null
  );
}

export function filterRemoteEvents(
  events: readonly RemoteEvent[],
  options: {
    repositoryIds?: ReadonlySet<string>;
    window?: RemoteEventsWindow;
    minSeverity?: RemoteEventsSeverityFilter;
    now?: number;
  } = {},
): RemoteEvent[] {
  const {
    repositoryIds,
    window = "all",
    minSeverity = "all",
    now = Date.now(),
  } = options;
  const maxAgeMs = remoteEventWindowMs(window);
  const minRank =
    minSeverity === "critical" ? 3 : minSeverity === "warning" ? 2 : 0;

  return events.filter((event) => {
    if (repositoryIds && !repositoryIds.has(event.repositoryId)) {
      return false;
    }
    if (minRank > 0 && severityRank(event.severity) < minRank) {
      return false;
    }
    if (maxAgeMs !== null) {
      const detectedMs = Date.parse(event.detectedAt);
      if (Number.isNaN(detectedMs)) {
        return false;
      }
      const elapsed = now - detectedMs;
      if (elapsed > maxAgeMs) {
        return false;
      }
    }
    return true;
  });
}

/**
 * Returns true when an alert-level historical event has since been superseded by a newer recovery
 * event or contradicted by a clean current `remote-snapshot.json` state, preventing stale red
 * indicators in the TitleBar after the underlying issue has already been resolved.
 */
export function isRemoteEventResolved(
  event: RemoteEvent,
  newerEventsForRepo: readonly RemoteEvent[],
  repoSnapshot: RepoRemoteSnapshot | undefined,
): boolean {
  switch (event.kind) {
    case "ciFailed":
    case "ciFailureChanged":
      if (newerEventsForRepo.some((other) => other.kind === "ciRecovered")) {
        return true;
      }
      return (
        repoSnapshot?.forge?.defaultBranchCi !== undefined &&
        repoSnapshot.forge.defaultBranchCi.status !== "failed"
      );
    case "driftDetected":
      if (newerEventsForRepo.some((other) => other.kind === "driftResolved")) {
        return true;
      }
      return repoSnapshot?.probe !== undefined && !repoSnapshot.probe.drifted;
    case "upstreamGone":
      return (
        repoSnapshot?.probe !== undefined && !repoSnapshot.probe.upstreamGone
      );
    case "submoduleDrifted": {
      const subPath = event.details?.submodulePath;
      if (!subPath || !repoSnapshot?.probe?.submodules) {
        return false;
      }
      const current = findRemoteSubmodule(
        repoSnapshot.probe.submodules,
        subPath,
      );
      return current !== undefined && !current.drifted;
    }
    case "mergeRequestConflicts": {
      const num = event.details?.number;
      if (num === undefined) {
        return false;
      }
      if (
        newerEventsForRepo.some(
          (other) =>
            other.kind === "mergeRequestClosed" &&
            other.details?.number === num,
        )
      ) {
        return true;
      }
      if (!repoSnapshot?.forge) {
        return false;
      }
      const open = repoSnapshot.forge.openRequests.find(
        (mr) => mr.number === num,
      );
      return open === undefined || !open.hasConflicts;
    }
    case "mergeRequestUnresolvedIncreased": {
      const num = event.details?.number;
      if (num === undefined) {
        return false;
      }
      if (
        newerEventsForRepo.some(
          (other) =>
            other.kind === "mergeRequestClosed" &&
            other.details?.number === num,
        )
      ) {
        return true;
      }
      if (!repoSnapshot?.forge) {
        return false;
      }
      const open = repoSnapshot.forge.openRequests.find(
        (mr) => mr.number === num,
      );
      return open === undefined || (open.unresolvedDiscussions ?? 0) === 0;
    }
    default:
      return false;
  }
}

export type ActiveRemoteEventsSummary = {
  totalScoped: number;
  recentCount: number;
  activeCritical: number;
  activeWarning: number;
  highestActiveSeverity: "critical" | "warning" | "none";
};

/**
 * Summarizes scoped transition events for the subtle TitleBar indicator.
 * `remote-events.json` is newest-first; only unresolved recent warnings/criticals
 * elevate the indicator tone.
 */
export function activeRemoteEventsSummary(
  events: readonly RemoteEvent[],
  options: {
    repositoryIds?: ReadonlySet<string>;
    window: RemoteEventsWindow;
    snapshot: RemoteSnapshot | null;
    now: number;
  },
): ActiveRemoteEventsSummary {
  const scoped = filterRemoteEvents(events, {
    repositoryIds: options.repositoryIds,
    window: "all",
    now: options.now,
  });
  const recent = filterRemoteEvents(scoped, {
    window: options.window,
    now: options.now,
  });

  // Track newer events seen per repository while iterating newest-first.
  const seenByRepo = new Map<string, RemoteEvent[]>();
  const recentIds = new Set(recent.map((event) => event.id));
  let activeCritical = 0;
  let activeWarning = 0;

  for (const event of scoped) {
    const newer = seenByRepo.get(event.repositoryId) ?? [];
    if (
      recentIds.has(event.id) &&
      (event.severity === "critical" || event.severity === "warning")
    ) {
      const repoSnap = options.snapshot?.repositories[event.repositoryId];
      if (!isRemoteEventResolved(event, newer, repoSnap)) {
        if (event.severity === "critical") {
          activeCritical += 1;
        } else {
          activeWarning += 1;
        }
      }
    }
    newer.push(event);
    seenByRepo.set(event.repositoryId, newer);
  }

  return {
    totalScoped: scoped.length,
    recentCount: recent.length,
    activeCritical,
    activeWarning,
    highestActiveSeverity:
      activeCritical > 0
        ? "critical"
        : activeWarning > 0
          ? "warning"
          : "none",
  };
}

export function remoteEventKindMeta(kind: RemoteEventKind): RemoteStatusMeta {
  switch (kind) {
    case "ciFailed":
      return {
        label: "CI failed",
        toneClass: "border-danger/40 bg-danger/10 text-danger",
      };
    case "ciFailureChanged":
      return {
        label: "CI shifted",
        toneClass: "border-danger/45 bg-danger/15 text-danger",
      };
    case "ciRecovered":
      return {
        label: "CI recovered",
        toneClass: "border-success/35 bg-success/10 text-success",
      };
    case "driftDetected":
      return {
        label: "drift",
        toneClass: "border-warning/40 bg-warning/10 text-warning",
      };
    case "driftResolved":
      return {
        label: "drift resolved",
        toneClass: "border-success/35 bg-success/10 text-success",
      };
    case "upstreamGone":
      return {
        label: "upstream gone",
        toneClass: "border-warning/40 bg-warning/10 text-warning",
      };
    case "submoduleDrifted":
      return {
        label: "sub drift",
        toneClass: "border-info/35 bg-info/10 text-info",
      };
    case "mergeRequestOpened":
      return {
        label: "MR opened",
        toneClass: "border-info/35 bg-info/10 text-info",
      };
    case "mergeRequestClosed":
      return {
        label: "MR closed",
        toneClass: "border-border/70 bg-muted/40 text-muted-foreground",
      };
    case "mergeRequestConflicts":
      return {
        label: "MR conflicts",
        toneClass: "border-danger/40 bg-danger/10 text-danger",
      };
    case "mergeRequestUnresolvedIncreased":
      return {
        label: "discussions",
        toneClass: "border-warning/40 bg-warning/10 text-warning",
      };
    case "releasePublished":
      return {
        label: "release",
        toneClass: "border-info/35 bg-info/10 text-info",
      };
    default:
      return {
        label: "transition",
        toneClass: "border-border/70 bg-muted/40 text-muted-foreground",
      };
  }
}

export function remoteEventSeverityDotClass(severity: EventSeverity): string {
  switch (severity) {
    case "critical":
      return "bg-danger";
    case "warning":
      return "bg-warning";
    case "info":
      return "bg-info";
    default:
      return "bg-muted-foreground/50";
  }
}
