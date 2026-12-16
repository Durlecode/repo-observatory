import { memo, useEffect, useMemo, useState } from "react";
import {
  AlertCircleIcon,
  CloudIcon,
  DownloadIcon,
  GitCommitHorizontalIcon,
  GitPullRequestIcon,
  MessageSquareWarningIcon,
  RadarIcon,
  ShieldAlertIcon,
  TagIcon,
  TriangleAlertIcon,
  XCircleIcon,
} from "lucide-react";

import { RemoteEventsSection } from "@/components/remote-events-section";
import {
  CachedBadge,
  CopyableSha,
  CopyUrlButton,
  TimestampBadge,
} from "@/components/remote-primitives";
import { RemoteSubmodulesSection } from "@/components/remote-submodules-section";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { copyText } from "@/lib/clipboard";
import type {
  CiStatusInfo,
  FetchInfo,
  ForgeInfo,
  HostHealth,
  OpenMergeRequest,
  ProbeInfo,
  RemoteCommitInfo,
  RemoteEvent,
  RemoteReleaseInfo,
  RepoRemoteSnapshot,
} from "@/lib/contracts";
import {
  formatActivityAge,
  formatExactDateTime,
  pluralize,
} from "@/lib/format";
import {
  ciFailureShiftFromEvents,
  ciStateMeta,
  type CiFailureShift,
  fetchStatusMeta,
  hostStatusMeta,
  isRemoteDataCached,
  isRequestAgentBranch,
  isRequestCurrentBranch,
  probeBadgeMeta,
  providerLabel,
  remoteFailureContext,
  remoteSourceExact,
  remoteSourceLabel,
  requestTerminology,
  reviewStateMeta,
  sortOpenRequests,
  type RemoteFailureContext,
} from "@/lib/remote";
import { cn } from "@/lib/utils";

function ProbeCard({
  probe,
  cached,
  failure,
  now,
  copiedKey,
  onCopy,
}: {
  probe: ProbeInfo;
  cached: boolean;
  failure: RemoteFailureContext | null;
  now: number;
  copiedKey: string | null;
  onCopy: (key: string, value: string) => void;
}) {
  const badge = probeBadgeMeta(probe, cached);
  const failedAge =
    failure?.failedAt ? ` (${formatActivityAge(failure.failedAt, now)})` : "";
  const headDiffers =
    probe.remoteHeadSha &&
    probe.localTrackingSha &&
    probe.remoteHeadSha !== probe.localTrackingSha;
  const currentDiffers =
    probe.currentRemoteSha &&
    probe.currentLocalTrackingSha &&
    probe.currentRemoteSha !== probe.currentLocalTrackingSha;

  const statusBadge = (
    <Badge
      variant="outline"
      tabIndex={cached ? 0 : undefined}
      className={cn(
        "h-4 rounded px-1.5 font-mono text-[9.5px]",
        cached && "outline-none focus-visible:ring-1 focus-visible:ring-ring/40",
        badge.toneClass,
      )}
    >
      {badge.label}
    </Badge>
  );

  return (
    <section className="overflow-hidden rounded-md border border-border/60 bg-card/30">
      <header className="flex flex-wrap items-center gap-2 border-b border-border/50 bg-muted/20 px-3 py-1.5">
        <RadarIcon aria-hidden className="size-3 text-muted-foreground" />
        <span className="font-mono text-[10px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
          Probe
        </span>
        {cached && failure ? (
          <Tooltip>
            <TooltipTrigger asChild>{statusBadge}</TooltipTrigger>
            <TooltipContent
              side="bottom"
              className="max-w-72 text-[11px] leading-relaxed"
            >
              Preserved from an earlier probe; the latest remote check failed
              {failedAge}: {failure.reason}.
            </TooltipContent>
          </Tooltip>
        ) : (
          statusBadge
        )}
        {probe.upstreamGone ? (
          <Badge
            variant="outline"
            className="h-4 rounded border-warning/40 bg-warning/10 px-1.5 font-mono text-[9.5px] text-warning"
          >
            upstream gone
          </Badge>
        ) : null}
        <span className="ml-auto">
          <TimestampBadge prefix="checked" timestamp={probe.checkedAt} now={now} />
        </span>
      </header>
      <dl className="divide-y divide-border/35 px-3 py-1 text-[11px]">
        {probe.defaultBranch || probe.remoteHeadSha || probe.localTrackingSha ? (
          <div className="flex flex-wrap items-center justify-between gap-2 py-1.5">
            <dt className="font-mono text-[10px] text-muted-foreground">
              Default{" "}
              {probe.defaultBranch ? (
                <span className="text-foreground">{probe.defaultBranch}</span>
              ) : null}
            </dt>
            <dd className="flex flex-wrap items-center gap-1.5 font-mono text-[10px]">
              {probe.remoteHeadSha ? (
                <span className="inline-flex items-center gap-1">
                  <span className="text-muted-foreground/75">remote</span>
                  <CopyableSha
                    sha={probe.remoteHeadSha}
                    copiedKey={copiedKey}
                    onCopy={onCopy}
                  />
                </span>
              ) : null}
              {probe.localTrackingSha ? (
                <span className="inline-flex items-center gap-1">
                  <span className="text-muted-foreground/75">
                    {headDiffers ? "≠ tracking" : "= tracking"}
                  </span>
                  <CopyableSha
                    sha={probe.localTrackingSha}
                    copiedKey={copiedKey}
                    onCopy={onCopy}
                  />
                </span>
              ) : null}
            </dd>
          </div>
        ) : null}

        {probe.currentBranch || probe.currentUpstream ? (
          <div className="flex flex-wrap items-center justify-between gap-2 py-1.5">
            <dt className="min-w-0 font-mono text-[10px] text-muted-foreground">
              Branch{" "}
              <span className="text-foreground">
                {probe.currentBranch ?? "HEAD"}
              </span>
              {probe.currentUpstream ? (
                <span className="text-muted-foreground/75">
                  {" "}
                  → {probe.currentUpstream}
                </span>
              ) : null}
            </dt>
            <dd className="flex flex-wrap items-center gap-1.5 font-mono text-[10px]">
              {probe.currentRemoteSha ? (
                <span className="inline-flex items-center gap-1">
                  <span className="text-muted-foreground/75">remote</span>
                  <CopyableSha
                    sha={probe.currentRemoteSha}
                    copiedKey={copiedKey}
                    onCopy={onCopy}
                  />
                </span>
              ) : null}
              {probe.currentLocalTrackingSha ? (
                <span className="inline-flex items-center gap-1">
                  <span className="text-muted-foreground/75">
                    {currentDiffers ? "≠ tracking" : "= tracking"}
                  </span>
                  <CopyableSha
                    sha={probe.currentLocalTrackingSha}
                    copiedKey={copiedKey}
                    onCopy={onCopy}
                  />
                </span>
              ) : null}
            </dd>
          </div>
        ) : null}

        <div className="flex flex-wrap items-center justify-between gap-2 py-1.5 font-mono text-[10px] text-muted-foreground">
          <span>
            {pluralize(
              probe.remoteBranchCount,
              "remote branch",
              "remote branches",
            )}
          </span>
          {probe.latestTag ? (
            <span className="inline-flex items-center gap-1 text-foreground/85">
              <TagIcon aria-hidden className="size-2.5 text-muted-foreground" />
              {probe.latestTag}
            </span>
          ) : null}
        </div>
      </dl>
    </section>
  );
}

function FetchCard({
  fetch,
  cached,
  failure,
  now,
}: {
  fetch: FetchInfo;
  cached: boolean;
  failure: RemoteFailureContext | null;
  now: number;
}) {
  const status = fetchStatusMeta(fetch.status);
  const mutedSuccess = cached && fetch.status === "upToDate";
  return (
    <section className="overflow-hidden rounded-md border border-border/60 bg-card/30">
      <header className="flex flex-wrap items-center gap-2 border-b border-border/50 bg-muted/20 px-3 py-1.5">
        <DownloadIcon aria-hidden className="size-3 text-muted-foreground" />
        <span className="font-mono text-[10px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
          Fetch
        </span>
        <Badge
          variant="outline"
          className={cn(
            "h-4 rounded px-1.5 font-mono text-[9.5px]",
            mutedSuccess
              ? "border-border/70 bg-muted/40 text-muted-foreground"
              : status.toneClass,
          )}
        >
          {status.label}
        </Badge>
        {cached && failure ? (
          <CachedBadge failure={failure} now={now} subject="fetch" />
        ) : null}
        <span className="ml-auto">
          <TimestampBadge prefix="fetched" timestamp={fetch.fetchedAt} now={now} />
        </span>
      </header>
      <div className="space-y-1.5 px-3 py-2 text-[11px]">
        <div className="flex flex-wrap items-center gap-3 font-mono text-[10px] text-muted-foreground tabular">
          <span>
            updated refs{" "}
            <span className="text-foreground">{fetch.updatedRefs}</span>
          </span>
          <span>
            pruned refs{" "}
            <span className="text-foreground">{fetch.prunedRefs}</span>
          </span>
        </div>
        {fetch.message ? (
          <p className="text-[11px] leading-snug text-muted-foreground">
            {fetch.message}
          </p>
        ) : null}
      </div>
    </section>
  );
}

function DefaultBranchCiSection({
  ci,
  ciFailureShift,
  branchName,
  syncedAt,
  cached,
  failure,
  now,
  copiedKey,
  onCopy,
}: {
  ci: CiStatusInfo;
  ciFailureShift?: CiFailureShift | null;
  branchName: string | undefined;
  syncedAt: string;
  cached: boolean;
  failure: RemoteFailureContext | null;
  now: number;
  copiedKey: string | null;
  onCopy: (key: string, value: string) => void;
}) {
  const meta = ciStateMeta(ci.status);
  const failedJobs = ci.failedJobs ?? [];
  const mutedSuccess = cached && ci.status === "success";
  return (
    <section className="overflow-hidden rounded-md border border-border/60 bg-card/30">
      <header className="flex flex-wrap items-center gap-2 border-b border-border/50 bg-muted/20 px-3 py-1.5">
        <span className="font-mono text-[10px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
          Default Branch CI
        </span>
        {branchName ? (
          <span className="rounded border border-border/60 bg-background/60 px-1.5 font-mono text-[9.5px] text-foreground">
            {branchName}
          </span>
        ) : null}
        <Badge
          variant="outline"
          className={cn(
            "h-4 gap-1 rounded px-1.5 font-mono text-[9.5px]",
            mutedSuccess
              ? "border-border/70 bg-muted/40 text-muted-foreground"
              : meta.toneClass,
          )}
        >
          {ciFailureShift ? (
            <span
              aria-hidden
              className="size-1.5 rounded-full bg-background ring-1 ring-current"
              title="Failing job set changed while CI remained failed"
            />
          ) : null}
          {meta.label}
        </Badge>
        {ciFailureShift ? (
          <Badge
            variant="outline"
            title="The set of failing jobs changed while default-branch CI stayed red"
            className="h-4 rounded border-warning/40 bg-warning/10 px-1.5 font-mono text-[9px] text-warning"
          >
            failure shifted
          </Badge>
        ) : null}
        {cached && failure ? <CachedBadge failure={failure} now={now} /> : null}
        {ci.sha ? (
          <CopyableSha sha={ci.sha} copiedKey={copiedKey} onCopy={onCopy} />
        ) : null}
        <span className="ml-auto flex items-center gap-1.5">
          <TimestampBadge
            prefix={ci.updatedAt ? "updated" : "synced"}
            timestamp={ci.updatedAt ?? syncedAt}
            now={now}
          />
          {ci.url ? (
            <CopyUrlButton
              url={ci.url}
              label="Copy CI pipeline URL"
              copiedKey={copiedKey}
              onCopy={onCopy}
            />
          ) : null}
        </span>
      </header>
      {failedJobs.length > 0 ? (
        <div className="px-3 py-2">
          <p className="mb-1.5 font-mono text-[9.5px] tracking-[0.1em] text-danger uppercase">
            {pluralize(failedJobs.length, "failed job")}
          </p>
          <ul className="m-0 flex list-none flex-wrap gap-1.5 p-0">
            {failedJobs.map((job) => {
              const isNew = ciFailureShift?.addedJobs.includes(job) ?? false;
              return (
                <li
                  key={job}
                  className={cn(
                    "inline-flex items-center gap-1 rounded border px-1.5 py-0.5 font-mono text-[10px]",
                    isNew
                      ? "border-danger/60 bg-danger/15 text-danger"
                      : "border-danger/35 bg-danger/10 text-danger",
                  )}
                >
                  <XCircleIcon aria-hidden className="size-2.5 shrink-0" />
                  <span>{job}</span>
                  {isNew ? (
                    <span className="text-[8.5px] uppercase opacity-80">
                      new
                    </span>
                  ) : null}
                </li>
              );
            })}
          </ul>
          {ciFailureShift && ciFailureShift.removedJobs.length > 0 ? (
            <p className="mt-1.5 font-mono text-[9.5px] text-muted-foreground">
              Cleared since previous failure:{" "}
              <span className="line-through opacity-80">
                {ciFailureShift.removedJobs.join(", ")}
              </span>
            </p>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}

function MergeRequestRow({
  request,
  localBranch,
  now,
  copiedKey,
  onCopy,
}: {
  request: OpenMergeRequest;
  localBranch?: string | null;
  now: number;
  copiedKey: string | null;
  onCopy: (key: string, value: string) => void;
}) {
  const review = reviewStateMeta(request.reviewState);
  const showCi =
    request.ciStatus !== "none" && request.ciStatus !== "unknown";
  const ci = showCi ? ciStateMeta(request.ciStatus) : null;
  const isCurrent = isRequestCurrentBranch(request, localBranch);
  const isAgent = isRequestAgentBranch(request);

  return (
    <li
      className={cn(
        "flex flex-col gap-1 border-b border-border/40 px-3 py-2 text-[11.5px] transition-colors last:border-b-0 hover:bg-accent/25",
        isCurrent && "border-l-2 border-l-foreground/45 bg-accent/20 pl-2.5",
      )}
    >
      <div className="flex min-w-0 items-center gap-2">
        <span className="shrink-0 font-mono text-[10.5px] text-muted-foreground tabular">
          #{request.number}
        </span>
        <span
          className="min-w-0 flex-1 truncate text-[12px] font-medium text-foreground"
          title={request.title}
        >
          {request.title}
        </span>
        {request.updatedAt ? (
          <TimestampBadge timestamp={request.updatedAt} now={now} />
        ) : null}
        {request.url ? (
          <CopyUrlButton
            url={request.url}
            label={`Copy URL for #${request.number}`}
            copiedKey={copiedKey}
            onCopy={onCopy}
          />
        ) : null}
      </div>

      <div className="flex flex-wrap items-center gap-1.5">
        <span className="max-w-full truncate font-mono text-[10px] text-muted-foreground">
          {request.sourceBranch} → {request.targetBranch}
        </span>
        {request.author ? (
          <span className="font-mono text-[10px] text-muted-foreground/75">
            · {request.author}
          </span>
        ) : null}
        {isCurrent ? (
          <Badge
            variant="outline"
            className="h-4 rounded border-foreground/25 bg-accent/70 px-1 font-mono text-[9px] text-foreground"
          >
            current
          </Badge>
        ) : null}
        {isAgent ? (
          <Badge
            variant="outline"
            className="h-4 rounded border-agent/30 bg-agent/10 px-1 font-mono text-[9px] text-agent"
          >
            agent
          </Badge>
        ) : null}
        {request.draft ? (
          <Badge
            variant="outline"
            className="h-4 rounded border-border/70 bg-muted/40 px-1 font-mono text-[9px] text-muted-foreground"
          >
            draft
          </Badge>
        ) : null}
        {review ? (
          <Badge
            variant="outline"
            className={cn("h-4 rounded px-1 font-mono text-[9px]", review.toneClass)}
          >
            {review.label}
          </Badge>
        ) : null}
        {request.hasConflicts ? (
          <Badge
            variant="outline"
            className="h-4 rounded border-danger/40 bg-danger/10 px-1 font-mono text-[9px] text-danger"
          >
            conflicts
          </Badge>
        ) : null}
        {ci ? (
          <Badge
            variant="outline"
            className={cn("h-4 rounded px-1 font-mono text-[9px]", ci.toneClass)}
          >
            {ci.label}
          </Badge>
        ) : null}
        {request.unresolvedDiscussions && request.unresolvedDiscussions > 0 ? (
          <Tooltip>
            <TooltipTrigger asChild>
              <Badge
                variant="outline"
                tabIndex={0}
                className="h-4 gap-0.5 rounded border-warning/40 bg-warning/10 px-1 font-mono text-[9px] text-warning tabular outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
              >
                <MessageSquareWarningIcon aria-hidden className="size-2.5" />
                {pluralize(request.unresolvedDiscussions, "thread")}
              </Badge>
            </TooltipTrigger>
            <TooltipContent side="bottom" className="text-[11px]">
              {pluralize(request.unresolvedDiscussions, "unresolved discussion")}{" "}
              on remote
            </TooltipContent>
          </Tooltip>
        ) : null}
      </div>
    </li>
  );
}

function RemoteCommitsSection({
  commits,
  syncedAt,
  cached,
  failure,
  now,
  copiedKey,
  onCopy,
}: {
  commits: readonly RemoteCommitInfo[];
  syncedAt: string;
  cached: boolean;
  failure: RemoteFailureContext | null;
  now: number;
  copiedKey: string | null;
  onCopy: (key: string, value: string) => void;
}) {
  return (
    <section className="overflow-hidden rounded-md border border-border/60 bg-card/30">
      <header className="flex flex-wrap items-center gap-2 border-b border-border/50 bg-muted/20 px-3 py-1.5">
        <GitCommitHorizontalIcon
          aria-hidden
          className="size-3 text-muted-foreground"
        />
        <span className="font-mono text-[10px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
          Latest Remote Commits
        </span>
        <Badge
          variant="outline"
          className="h-4 rounded px-1.5 font-mono text-[9.5px] tabular"
        >
          {commits.length}
        </Badge>
        {cached && failure ? <CachedBadge failure={failure} now={now} /> : null}
        <span className="ml-auto">
          <TimestampBadge prefix="synced" timestamp={syncedAt} now={now} />
        </span>
      </header>
      <ul className="m-0 list-none p-0">
        {commits.map((commit) => (
          <li
            key={commit.sha}
            className="flex min-w-0 items-center gap-2.5 border-b border-border/40 px-3 py-1.5 text-[11.5px] transition-colors last:border-b-0 hover:bg-accent/30"
          >
            <CopyableSha
              sha={commit.sha}
              shortSha={commit.shortSha}
              copiedKey={copiedKey}
              onCopy={onCopy}
            />
            <span
              className="min-w-0 flex-1 truncate text-[12px] text-foreground"
              title={commit.subject}
            >
              {commit.subject || "(no subject)"}
            </span>
            {commit.author ? (
              <span
                className="hidden max-w-36 shrink-0 truncate text-[10.5px] text-muted-foreground sm:inline"
                title={commit.author}
              >
                {commit.author}
              </span>
            ) : null}
            <TimestampBadge timestamp={commit.committedAt} now={now} />
          </li>
        ))}
      </ul>
    </section>
  );
}

function ReleaseSection({
  release,
  syncedAt,
  cached,
  failure,
  now,
  copiedKey,
  onCopy,
}: {
  release: RemoteReleaseInfo;
  syncedAt: string;
  cached: boolean;
  failure: RemoteFailureContext | null;
  now: number;
  copiedKey: string | null;
  onCopy: (key: string, value: string) => void;
}) {
  return (
    <section className="overflow-hidden rounded-md border border-border/60 bg-card/30">
      <header className="flex flex-wrap items-center gap-2 border-b border-border/50 bg-muted/20 px-3 py-1.5">
        <TagIcon aria-hidden className="size-3 text-muted-foreground" />
        <span className="font-mono text-[10px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
          Latest Release
        </span>
        {cached && failure ? <CachedBadge failure={failure} now={now} /> : null}
        <span className="ml-auto">
          <TimestampBadge
            prefix={release.publishedAt ? "published" : "synced"}
            timestamp={release.publishedAt ?? syncedAt}
            now={now}
          />
        </span>
      </header>
      <div className="flex min-w-0 items-center gap-2 px-3 py-2 text-[11.5px]">
        <Badge
          variant="outline"
          className="h-5 shrink-0 rounded border-info/35 bg-info/10 px-1.5 font-mono text-[10px] text-info"
        >
          {release.tag}
        </Badge>
        {release.name && release.name !== release.tag ? (
          <span
            className="min-w-0 flex-1 truncate text-[12px] text-foreground"
            title={release.name}
          >
            {release.name}
          </span>
        ) : (
          <span className="min-w-0 flex-1" />
        )}
        {release.url ? (
          <CopyUrlButton
            url={release.url}
            label={`Copy release URL for ${release.tag}`}
            copiedKey={copiedKey}
            onCopy={onCopy}
          />
        ) : null}
      </div>
    </section>
  );
}

function ForgeRequestsSection({
  forge,
  provider,
  localBranch,
  cached,
  failure,
  now,
  copiedKey,
  onCopy,
}: {
  forge: ForgeInfo;
  provider: RepoRemoteSnapshot["provider"];
  localBranch?: string | null;
  cached: boolean;
  failure: RemoteFailureContext | null;
  now: number;
  copiedKey: string | null;
  onCopy: (key: string, value: string) => void;
}) {
  const terms = requestTerminology(provider);
  const title =
    provider === "gitlab" ? "Open Merge Requests" : "Open Pull Requests";
  const orderedRequests = useMemo(
    () => sortOpenRequests(forge.openRequests, localBranch),
    [forge.openRequests, localBranch],
  );
  return (
    <section className="overflow-hidden rounded-md border border-border/60 bg-card/30">
      <header className="flex flex-wrap items-center gap-2 border-b border-border/50 bg-muted/20 px-3 py-1.5">
        <GitPullRequestIcon
          aria-hidden
          className="size-3 text-muted-foreground"
        />
        <span className="font-mono text-[10px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
          {title}
        </span>
        <Badge
          variant="outline"
          className="h-4 rounded px-1.5 font-mono text-[9.5px] tabular"
        >
          {forge.openRequests.length}
        </Badge>
        {cached && failure ? <CachedBadge failure={failure} now={now} /> : null}
        <span className="ml-auto">
          <TimestampBadge prefix="synced" timestamp={forge.syncedAt} now={now} />
        </span>
      </header>
      {orderedRequests.length === 0 ? (
        <p className="px-3 py-2 text-[11px] text-muted-foreground">
          No {terms.plural} as of {formatExactDateTime(forge.syncedAt)}.
        </p>
      ) : (
        <ul className="m-0 list-none p-0">
          {orderedRequests.map((request) => (
            <MergeRequestRow
              key={request.number}
              request={request}
              localBranch={localBranch}
              now={now}
              copiedKey={copiedKey}
              onCopy={onCopy}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

const EMPTY_EVENTS: readonly RemoteEvent[] = [];

export const RemotePanel = memo(function RemotePanel({
  remote,
  hostHealth,
  snapshotGeneratedAt,
  localBranch,
  events = EMPTY_EVENTS,
  ciFailureShift = null,
  now,
}: {
  remote: RepoRemoteSnapshot;
  hostHealth?: HostHealth;
  snapshotGeneratedAt: string;
  localBranch?: string | null;
  events?: readonly RemoteEvent[];
  ciFailureShift?: CiFailureShift | null;
  now: number;
}) {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  useEffect(() => {
    if (copiedKey === null) {
      return;
    }
    const timer = window.setTimeout(() => setCopiedKey(null), 1_200);
    return () => window.clearTimeout(timer);
  }, [copiedKey]);

  const handleCopy = (key: string, value: string) => {
    void copyText(value).then((ok) => {
      if (ok) {
        setCopiedKey(key);
      }
    });
  };

  const forge = remote.forge;
  const hasAnySection = Boolean(
    remote.probe || remote.fetch || forge || remote.error,
  );
  const showHostNotice = hostHealth !== undefined && hostHealth.status !== "ok";
  const hostStatus = hostHealth ? hostStatusMeta(hostHealth.status) : null;
  const failure = remoteFailureContext(remote, hostHealth, snapshotGeneratedAt);
  const probeCached = isRemoteDataCached(remote.probe?.checkedAt, failure);
  const fetchCached = isRemoteDataCached(remote.fetch?.fetchedAt, failure);
  const forgeCached = isRemoteDataCached(forge?.syncedAt, failure);
  const effectiveCiShift =
    ciFailureShift ?? ciFailureShiftFromEvents(events, remote);

  return (
    <div className="scroll-thin min-h-0 flex-1 overflow-y-auto">
      <div className="flex min-h-full flex-col gap-3 px-4 py-3">
      <div className="flex flex-wrap items-center gap-2 text-[11px] text-muted-foreground">
        <Badge
          variant="outline"
          className="h-5 rounded px-1.5 font-mono text-[9.5px] text-foreground"
        >
          {providerLabel(remote.provider)}
        </Badge>
        {remote.remoteHost ? (
          <span className="font-mono text-[10.5px] text-foreground/90">
            {remote.remoteHost}
          </span>
        ) : null}
        {remote.projectPath ? (
          <span className="min-w-0 truncate font-mono text-[10.5px] text-muted-foreground">
            {remote.projectPath}
          </span>
        ) : null}
        {remote.remoteName ? (
          <span className="rounded border border-border/60 bg-muted/35 px-1 font-mono text-[9.5px] text-muted-foreground">
            {remote.remoteName}
          </span>
        ) : null}

        <div className="ml-auto flex items-center gap-1.5">
          <Tooltip>
            <TooltipTrigger asChild>
              <span
                tabIndex={0}
                className="font-mono text-[10px] text-muted-foreground/85 tabular outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
              >
                {remoteSourceLabel(snapshotGeneratedAt, now)}
              </span>
            </TooltipTrigger>
            <TooltipContent
              side="bottom"
              className="max-w-80 text-[11px] leading-relaxed"
            >
              Offline cache {remoteSourceExact(snapshotGeneratedAt, now)}. Repo
              Observatory never makes network calls or invokes the companion.
            </TooltipContent>
          </Tooltip>
          {forge?.webUrl ? (
            <CopyUrlButton
              url={forge.webUrl}
              label="Copy repository remote URL"
              copiedKey={copiedKey}
              onCopy={handleCopy}
            />
          ) : null}
        </div>
      </div>

      {remote.error ? (
        <Alert variant="destructive" className="py-2">
          <AlertCircleIcon />
          <AlertTitle>Remote sync error</AlertTitle>
          <AlertDescription>{remote.error}</AlertDescription>
        </Alert>
      ) : null}

      {showHostNotice && hostHealth && hostStatus ? (
        <Alert className="border-warning/35 bg-warning/5 py-2">
          {hostHealth.status === "unreachable" ? (
            <ShieldAlertIcon className="text-danger" />
          ) : (
            <TriangleAlertIcon className="text-warning" />
          )}
          <AlertTitle className="flex flex-wrap items-center gap-2 text-xs">
            <span>Host {remote.remoteHost ?? "remote"}</span>
            <Badge
              variant="outline"
              className={cn(
                "h-4 rounded px-1.5 font-mono text-[9px]",
                hostStatus.toneClass,
              )}
            >
              {hostStatus.label}
            </Badge>
            <span className="ml-auto font-normal">
              <TimestampBadge
                prefix="checked"
                timestamp={hostHealth.checkedAt}
                now={now}
              />
            </span>
          </AlertTitle>
          {hostHealth.message ? (
            <AlertDescription>{hostHealth.message}</AlertDescription>
          ) : null}
        </Alert>
      ) : null}

      {!hasAnySection ? (
        <Empty className="m-auto max-w-md border-0">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <CloudIcon />
            </EmptyMedia>
            <EmptyTitle className="text-sm">No cached remote details</EmptyTitle>
            <EmptyDescription>
              This repository appears in the local companion snapshot (
              {remoteSourceLabel(snapshotGeneratedAt, now)}), with no probe,
              fetch, or forge payload recorded yet.
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : null}

      {remote.probe || remote.fetch ? (
        (() => {
          const pairCiWithFetch = Boolean(
            remote.probe && remote.fetch && forge?.defaultBranchCi,
          );
          return (
            <div
              className={cn(
                "grid grid-cols-1 items-start gap-3",
                remote.probe && remote.fetch && "md:grid-cols-2",
              )}
            >
              {remote.probe ? (
                <ProbeCard
                  probe={remote.probe}
                  cached={probeCached}
                  failure={failure}
                  now={now}
                  copiedKey={copiedKey}
                  onCopy={handleCopy}
                />
              ) : null}
              {remote.fetch ? (
                pairCiWithFetch && forge?.defaultBranchCi ? (
                  <div className="flex flex-col gap-3">
                    <FetchCard
                      fetch={remote.fetch}
                      cached={fetchCached}
                      failure={failure}
                      now={now}
                    />
                    <DefaultBranchCiSection
                      ci={forge.defaultBranchCi}
                      ciFailureShift={effectiveCiShift}
                      branchName={
                        forge.defaultBranch ?? remote.probe?.defaultBranch
                      }
                      syncedAt={forge.syncedAt}
                      cached={forgeCached}
                      failure={failure}
                      now={now}
                      copiedKey={copiedKey}
                      onCopy={handleCopy}
                    />
                  </div>
                ) : (
                  <FetchCard
                    fetch={remote.fetch}
                    cached={fetchCached}
                    failure={failure}
                    now={now}
                  />
                )
              ) : null}
            </div>
          );
        })()
      ) : null}

      {remote.probe && (remote.probe.submodules?.length ?? 0) > 0 ? (
        <RemoteSubmodulesSection
          submodules={remote.probe.submodules ?? []}
          checkedAt={remote.probe.checkedAt}
          cached={probeCached}
          failure={failure}
          now={now}
          copiedKey={copiedKey}
          onCopy={handleCopy}
        />
      ) : null}

      {forge?.defaultBranchCi && !(remote.probe && remote.fetch) ? (
        <DefaultBranchCiSection
          ci={forge.defaultBranchCi}
          ciFailureShift={effectiveCiShift}
          branchName={forge.defaultBranch ?? remote.probe?.defaultBranch}
          syncedAt={forge.syncedAt}
          cached={forgeCached}
          failure={failure}
          now={now}
          copiedKey={copiedKey}
          onCopy={handleCopy}
        />
      ) : null}

      {forge ? (
        <ForgeRequestsSection
          forge={forge}
          provider={remote.provider}
          localBranch={localBranch}
          cached={forgeCached}
          failure={failure}
          now={now}
          copiedKey={copiedKey}
          onCopy={handleCopy}
        />
      ) : null}

      {events.length > 0 ? (
        <RemoteEventsSection
          events={events}
          now={now}
          copiedKey={copiedKey}
          onCopy={handleCopy}
        />
      ) : null}

      {forge && forge.latestRemoteCommits.length > 0 ? (
        <RemoteCommitsSection
          commits={forge.latestRemoteCommits}
          syncedAt={forge.syncedAt}
          cached={forgeCached}
          failure={failure}
          now={now}
          copiedKey={copiedKey}
          onCopy={handleCopy}
        />
      ) : null}

      {forge?.latestRelease ? (
        <ReleaseSection
          release={forge.latestRelease}
          syncedAt={forge.syncedAt}
          cached={forgeCached}
          failure={failure}
          now={now}
          copiedKey={copiedKey}
          onCopy={handleCopy}
        />
      ) : null}
      </div>
    </div>
  );
});
