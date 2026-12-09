import type {
  CiState,
  FetchStatus,
  ForgeProvider,
  HostHealth,
  HostStatus,
  ProbeInfo,
  RepoRemoteSnapshot,
  ReviewState,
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
 * Computes discrete, strictly factual Radar micro-signals for one repository from the optional
 * offline `remote-snapshot.json` cache. Returns an empty array when the repository is absent or
 * has no notable remote signal.
 */
export function remoteRadarSignals(
  repo: RepoRemoteSnapshot | undefined,
  snapshotGeneratedAt: string | undefined,
  now: number,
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
    signals.push({
      kind: "requests",
      label: `${openRequests.length} ${terms.short}`,
      hint: `${pluralize(openRequests.length, terms.singular, terms.plural)}${hostSuffix}. ${remoteSourceLabel(timestamp, now)}.`,
      tone: "neutral",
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
  const openCount = repo.forge?.openRequests.length ?? 0;
  if (openCount > 0) {
    const terms = requestTerminology(repo.provider);
    return {
      label: `${openCount} ${terms.short}`,
      toneClass: "text-muted-foreground/80",
    };
  }
  if (repo.probe?.drifted) {
    return {
      label: "drift",
      toneClass: repo.probe.upstreamGone ? "text-warning" : "text-info",
    };
  }
  return null;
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
