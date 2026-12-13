import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircleIcon,
  ArrowDownIcon,
  ArrowUpIcon,
  CheckIcon,
  CloudIcon,
  GitBranchIcon,
  GitCommitHorizontalIcon,
  GitForkIcon,
  SearchIcon,
  TagIcon,
  XIcon,
} from "lucide-react";

import {
  CommitGraphRail,
  GRAPH_ROW_HEIGHT,
  graphCanvasWidth,
} from "@/components/commit-graph-rail";
import { CommitInspector } from "@/components/commit-inspector";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { copyText } from "@/lib/clipboard";
import {
  buildCommitRefBadges,
  computeCommitGraphLayout,
  matchesCommitFilter,
  type CommitRefBadge,
} from "@/lib/commit-graph";
import type {
  CiState,
  CommitGraphPage,
  CommitGraphScope,
  LocalBranchInfo,
  RepoRemoteSnapshot,
  RepositoryCommits,
  WorktreeInfo,
} from "@/lib/contracts";
import type { DiffView } from "@/lib/diff";
import {
  formatActivityAge,
  formatExactDateTime,
  pluralize,
} from "@/lib/format";
import { branchesHeadSignature } from "@/lib/live-refresh";
import { remoteSourceLabel } from "@/lib/remote";
import { errorMessage, getCommitGraph } from "@/lib/tauri-api";
import { cn } from "@/lib/utils";

const INITIAL_LIMIT = 80;
const PAGE_STEP = 80;
const MAX_LIMIT = 400;

function ciDotClass(ci: CiState): string {
  switch (ci) {
    case "success":
      return "bg-success";
    case "failed":
      return "bg-danger";
    case "running":
    case "pending":
      return "bg-warning";
    default:
      return "bg-muted-foreground/50";
  }
}

function RefBadgePill({
  badge,
  remoteProvenance,
}: {
  badge: CommitRefBadge;
  remoteProvenance: string | null;
}) {
  const isTag = badge.kind === "tag";
  const isRemoteOnly = badge.kind === "remote";

  const pillClass = cn(
    "inline-flex h-[18px] max-w-[210px] shrink-0 items-center gap-1 rounded border px-1.5 font-mono text-[9.5px] leading-none",
    badge.isCurrent
      ? badge.isAgentBranch
        ? "border-agent/45 bg-agent/14 font-medium text-agent"
        : "border-info/45 bg-info/14 font-medium text-info"
      : badge.isAgentBranch
        ? "border-agent/35 bg-agent/10 text-agent"
        : isTag
          ? "border-warning/35 bg-warning/10 text-warning"
          : isRemoteOnly
            ? "border-border/70 bg-muted/40 text-muted-foreground"
            : "border-border/80 bg-muted/55 text-foreground/90",
  );

  const tooltipLines: string[] = [];
  if (badge.kind === "head") {
    tooltipLines.push("Detached HEAD");
  } else if (badge.syncedRemote) {
    tooltipLines.push(
      `Local branch ${badge.label} synced with ${badge.syncedRemote}/${badge.label}`,
    );
  } else if (badge.kind === "local") {
    tooltipLines.push(
      badge.isCurrent
        ? `Current local branch ${badge.label}`
        : `Local branch ${badge.label}`,
    );
  } else if (badge.kind === "remote") {
    tooltipLines.push(`Remote-tracking ref ${badge.label} (local)`);
  } else {
    tooltipLines.push(`Tag ${badge.label}`);
  }
  if (badge.inSecondaryWorktree) {
    tooltipLines.push("Checked out in a secondary worktree");
  }
  if (badge.pullRequest) {
    const pr = badge.pullRequest;
    const prBits = [`#${pr.number}`, pr.title];
    if (pr.draft) prBits.push("draft");
    if (pr.ci !== "none" && pr.ci !== "unknown") prBits.push(`CI ${pr.ci}`);
    if (pr.hasConflicts) prBits.push("conflicts");
    if (pr.unresolvedDiscussions > 0) {
      prBits.push(
        pluralize(pr.unresolvedDiscussions, "unresolved thread"),
      );
    }
    tooltipLines.push(
      `${prBits.join(" · ")}${remoteProvenance ? ` (${remoteProvenance})` : ""}`,
    );
  }
  if (badge.remoteMovedSha) {
    tooltipLines.push(
      `Remote moved to ${badge.remoteMovedSha} (not fetched locally yet)${remoteProvenance ? ` · ${remoteProvenance}` : ""}`,
    );
  }

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span tabIndex={0} className={pillClass}>
          {isTag ? (
            <TagIcon aria-hidden className="size-2.5 shrink-0 opacity-80" />
          ) : isRemoteOnly ? (
            <CloudIcon aria-hidden className="size-2.5 shrink-0 opacity-70" />
          ) : (
            <GitBranchIcon
              aria-hidden
              className="size-2.5 shrink-0 opacity-80"
            />
          )}
          <span className="truncate">{badge.label}</span>
          {badge.syncedRemote ? (
            <span className="shrink-0 opacity-65">· {badge.syncedRemote}</span>
          ) : null}
          {badge.inSecondaryWorktree ? (
            <GitForkIcon
              aria-hidden
              className="size-2.5 shrink-0 opacity-75"
            />
          ) : null}
          {badge.pullRequest ? (
            <span className="inline-flex shrink-0 items-center gap-0.5 border-l border-current/20 pl-1 text-[9px]">
              <span
                aria-hidden
                className={cn(
                  "size-1.5 rounded-full",
                  badge.pullRequest.hasConflicts
                    ? "bg-danger"
                    : ciDotClass(badge.pullRequest.ci),
                )}
              />
              <span>#{badge.pullRequest.number}</span>
            </span>
          ) : null}
          {badge.remoteMovedSha ? (
            <span
              aria-hidden
              className="size-1.5 shrink-0 rounded-full bg-info"
            />
          ) : null}
        </span>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="max-w-80 text-[11px] leading-relaxed">
        {tooltipLines.map((line, index) => (
          <p key={index} className={index > 0 ? "mt-0.5 text-muted-foreground" : undefined}>
            {line}
          </p>
        ))}
      </TooltipContent>
    </Tooltip>
  );
}

export const CommitGraphView = memo(function CommitGraphView({
  repositoryId,
  commits,
  branches = [],
  branch,
  upstream,
  ahead,
  behind,
  refsCount,
  worktrees,
  remoteRepo,
  remoteGeneratedAt,
  now,
  view,
  active = true,
  onViewChange,
}: {
  repositoryId: string;
  commits: RepositoryCommits;
  branches?: readonly LocalBranchInfo[];
  branch: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  refsCount: number;
  worktrees: readonly WorktreeInfo[];
  remoteRepo: RepoRemoteSnapshot | null;
  remoteGeneratedAt: string | null;
  now: number;
  view: DiffView;
  active?: boolean;
  onViewChange: (view: DiffView) => void;
}) {
  const [scope, setScope] = useState<CommitGraphScope>("all");
  const [limit, setLimit] = useState(INITIAL_LIMIT);
  const [filterText, setFilterText] = useState("");
  const [page, setPage] = useState<CommitGraphPage | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [reloadNonce, setReloadNonce] = useState(0);

  const [selectedHash, setSelectedHash] = useState<string | null>(null);
  const [copiedHash, setCopiedHash] = useState<string | null>(null);

  const rowRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const prevRepoRef = useRef(repositoryId);
  const lastFetchedKeyRef = useRef<string | null>(null);

  // Reset per-repository state cleanly when switching repositories.
  useEffect(() => {
    if (prevRepoRef.current !== repositoryId) {
      prevRepoRef.current = repositoryId;
      lastFetchedKeyRef.current = null;
      setLimit(INITIAL_LIMIT);
      setFilterText("");
      setSelectedHash(null);
      setPage(null);
      setError(null);
    }
  }, [repositoryId]);

  useEffect(() => {
    if (copiedHash === null) {
      return;
    }
    const timer = window.setTimeout(() => setCopiedHash(null), 1_200);
    return () => window.clearTimeout(timer);
  }, [copiedHash]);

  const branchesSignature = useMemo(
    () => branchesHeadSignature(branches),
    [branches],
  );

  // Fingerprint of local repository state (including every local branch head so
  // commits on other branches or linked worktrees refresh `All refs` live).
  const refreshKey = [
    repositoryId,
    branch,
    upstream ?? "",
    ahead,
    behind,
    refsCount,
    commits.recent[0]?.hash ?? "",
    branchesSignature,
    remoteRepo?.fetch?.fetchedAt ?? "",
  ].join("|");

  const fetchKey = `${scope}|${limit}|${refreshKey}|${reloadNonce}`;
  const hasExistingPage = page !== null && prevRepoRef.current === repositoryId;

  useEffect(() => {
    if (!active || lastFetchedKeyRef.current === fetchKey) {
      return;
    }
    let cancelled = false;
    if (!hasExistingPage) {
      setLoading(true);
    } else if (page && limit > page.commits.length) {
      setLoadingMore(true);
    }
    setError(null);

    void getCommitGraph({ id: repositoryId, scope, limit })
      .then((nextPage) => {
        if (cancelled) {
          return;
        }
        lastFetchedKeyRef.current = fetchKey;
        setPage(nextPage);
        setLoading(false);
        setLoadingMore(false);
      })
      .catch((err) => {
        if (cancelled) {
          return;
        }
        setError(errorMessage(err));
        setLoading(false);
        setLoadingMore(false);
      });

    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, fetchKey, repositoryId, scope, limit]);

  const aheadHashes = useMemo(
    () => new Set(commits.ahead.map((commit) => commit.hash)),
    [commits.ahead],
  );

  const layout = useMemo(
    () =>
      computeCommitGraphLayout(page?.commits ?? [], page?.headHash ?? null),
    [page],
  );

  const knownHashes = useMemo(
    () => new Set((page?.commits ?? []).map((commit) => commit.hash)),
    [page],
  );

  const filterActive = filterText.trim().length > 0;

  const visibleRows = useMemo(() => {
    if (!filterActive) {
      return layout.rows;
    }
    return layout.rows.filter((row) =>
      matchesCommitFilter(row.node, filterText),
    );
  }, [layout.rows, filterActive, filterText]);

  const badgesByHash = useMemo(() => {
    const map = new Map<string, CommitRefBadge[]>();
    for (const row of layout.rows) {
      if (row.node.refs.length > 0) {
        map.set(
          row.node.hash,
          buildCommitRefBadges(row.node.hash, row.node.refs, {
            remoteRepo,
            worktrees,
          }),
        );
      }
    }
    return map;
  }, [layout.rows, remoteRepo, worktrees]);

  const remoteProvenance = useMemo(() => {
    if (!remoteRepo) {
      return null;
    }
    return remoteSourceLabel(
      remoteRepo.probe?.checkedAt ??
        remoteRepo.forge?.syncedAt ??
        remoteGeneratedAt,
      now,
    );
  }, [remoteRepo, remoteGeneratedAt, now]);

  const handleCopyHash = useCallback((hash: string) => {
    void copyText(hash).then((ok) => {
      if (ok) {
        setCopiedHash(hash);
      }
    });
  }, []);

  const handleSelectCommit = useCallback((hash: string) => {
    setSelectedHash((current) => (current === hash ? null : hash));
  }, []);

  const handleJumpToCommit = useCallback((hash: string) => {
    setSelectedHash(hash);
    const el = rowRefs.current.get(hash);
    if (el) {
      el.scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
  }, []);

  // Keyboard navigation: Escape closes inspector; Up/Down steps through visible rows when active.
  useEffect(() => {
    if (!active || !selectedHash) {
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable)
      ) {
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        setSelectedHash(null);
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        const idx = visibleRows.findIndex(
          (row) => row.node.hash === selectedHash,
        );
        if (idx === -1) {
          return;
        }
        const nextIdx =
          event.key === "ArrowDown"
            ? Math.min(visibleRows.length - 1, idx + 1)
            : Math.max(0, idx - 1);
        const nextHash = visibleRows[nextIdx]?.node.hash;
        if (nextHash && nextHash !== selectedHash) {
          event.preventDefault();
          handleJumpToCommit(nextHash);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [active, selectedHash, visibleRows, handleJumpToCommit]);

  const railWidth = graphCanvasWidth(layout.laneCount);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {/* Compact instrument toolbar */}
      <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border/60 bg-muted/15 px-3 py-1.5">
        <ToggleGroup
          type="single"
          value={scope}
          onValueChange={(value) => {
            if (value === "all" || value === "current") {
              setScope(value);
              setLimit(INITIAL_LIMIT);
            }
          }}
          aria-label="Commit graph scope"
          rovingFocus={false}
          className="h-6 rounded-md border border-border/60 bg-muted/25 p-0.5"
        >
          <ToggleGroupItem
            value="all"
            className="h-full rounded-sm px-2 font-mono text-[10px] text-muted-foreground data-[state=on]:bg-background data-[state=on]:text-foreground data-[state=on]:shadow-xs dark:data-[state=on]:bg-accent"
          >
            All refs
          </ToggleGroupItem>
          <ToggleGroupItem
            value="current"
            className="h-full rounded-sm px-2 font-mono text-[10px] text-muted-foreground data-[state=on]:bg-background data-[state=on]:text-foreground data-[state=on]:shadow-xs dark:data-[state=on]:bg-accent"
          >
            Current
          </ToggleGroupItem>
        </ToggleGroup>

        {ahead > 0 || behind > 0 ? (
          <div className="flex items-center gap-1.5 font-mono text-[10px] text-muted-foreground">
            {ahead > 0 ? (
              <span className="inline-flex items-center gap-0.5 tabular">
                <ArrowUpIcon aria-hidden className="size-2.5 text-info" />
                <span className="text-info">{ahead}</span>
              </span>
            ) : null}
            {behind > 0 ? (
              <span className="inline-flex items-center gap-0.5 tabular">
                <ArrowDownIcon aria-hidden className="size-2.5 text-warning" />
                <span className="text-warning">{behind}</span>
              </span>
            ) : null}
            {upstream ? (
              <span className="hidden truncate text-[9.5px] opacity-75 lg:inline">
                vs {upstream}
              </span>
            ) : null}
          </div>
        ) : null}

        <div className="relative ml-auto flex w-44 items-center sm:w-56">
          <SearchIcon
            aria-hidden
            className="pointer-events-none absolute left-2 size-3 text-muted-foreground/70"
          />
          <Input
            value={filterText}
            onChange={(event) => setFilterText(event.target.value)}
            placeholder="Filter commits, refs…"
            aria-label="Filter commits"
            className="h-6 border-border/60 bg-background/60 pr-6 pl-6 font-mono text-[10.5px] placeholder:text-muted-foreground/60 md:text-[10.5px]"
          />
          {filterActive ? (
            <button
              type="button"
              onClick={() => setFilterText("")}
              aria-label="Clear commit filter"
              className="absolute right-1.5 rounded p-0.5 text-muted-foreground hover:text-foreground"
            >
              <XIcon className="size-2.5" />
            </button>
          ) : null}
        </div>

        <span className="hidden font-mono text-[9.5px] text-muted-foreground/75 tabular xl:inline">
          {page
            ? filterActive
              ? `${visibleRows.length}/${page.commits.length}`
              : `${page.commits.length}${page.hasMore ? "+" : ""}`
            : "—"}
          {" · local"}
        </span>
      </div>

      {/* Main graph area */}
      <div className="scroll-thin min-h-0 flex-1 overflow-y-auto">
        {loading && !page ? (
          <div className="flex flex-col gap-1.5 p-3">
            {Array.from({ length: 10 }).map((_, idx) => (
              <Skeleton key={idx} className="h-6 w-full" />
            ))}
          </div>
        ) : error && !page ? (
          <div className="p-3">
            <Alert variant="destructive" className="py-2">
              <AlertCircleIcon />
              <AlertTitle>Commit graph unavailable</AlertTitle>
              <AlertDescription className="flex items-center justify-between gap-2">
                <span>{error}</span>
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() => setReloadNonce((n) => n + 1)}
                >
                  Retry
                </Button>
              </AlertDescription>
            </Alert>
          </div>
        ) : !page || page.commits.length === 0 ? (
          <Empty className="m-auto max-w-md border-0 py-12">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <GitCommitHorizontalIcon />
              </EmptyMedia>
              <EmptyTitle className="text-sm">No commits yet</EmptyTitle>
              <EmptyDescription>
                This repository has no reachable commits on{" "}
                <span className="font-mono">{branch || "HEAD"}</span>.
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : visibleRows.length === 0 ? (
          <Empty className="m-auto max-w-md border-0 py-10">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <SearchIcon />
              </EmptyMedia>
              <EmptyTitle className="text-sm">No matching commits</EmptyTitle>
              <EmptyDescription>
                No commits in the loaded window match{" "}
                <span className="font-mono">&ldquo;{filterText}&rdquo;</span>.
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <div role="list" aria-label="Commit history graph" className="py-1">
            {visibleRows.map((row) => {
              const { node } = row;
              const selected = selectedHash === node.hash;
              const copied = copiedHash === node.hash;
              const isAhead = aheadHashes.has(node.hash);
              const badges = badgesByHash.get(node.hash) ?? [];
              const age = formatActivityAge(node.authoredAt, now);
              const exact = `${formatExactDateTime(node.authoredAt)} (${node.authoredAt})`;

              return (
                <div
                  key={node.hash}
                  role="listitem"
                  ref={(el) => {
                    if (el) {
                      rowRefs.current.set(node.hash, el);
                    } else {
                      rowRefs.current.delete(node.hash);
                    }
                  }}
                  style={{ height: GRAPH_ROW_HEIGHT }}
                  onClick={() => handleSelectCommit(node.hash)}
                  className={cn(
                    "group flex min-w-0 cursor-pointer items-center gap-2 px-2.5 text-[11.5px] transition-colors select-none",
                    selected
                      ? "bg-accent/75 text-foreground"
                      : "hover:bg-accent/35",
                  )}
                >
                  {/* Graph swimlane rail (hidden when text filter breaks topological continuity) */}
                  {filterActive ? (
                    <span className="flex w-4 shrink-0 items-center justify-center">
                      <GitCommitHorizontalIcon
                        aria-hidden
                        className="size-3 text-muted-foreground/70"
                      />
                    </span>
                  ) : (
                    <div
                      style={{ width: railWidth }}
                      className="flex shrink-0 items-center"
                    >
                      <CommitGraphRail
                        row={row}
                        laneCount={layout.laneCount}
                        selected={selected}
                      />
                    </div>
                  )}

                  {/* Copyable short SHA */}
                  <Tooltip>
                    <TooltipTrigger asChild>
                      <button
                        type="button"
                        onClick={(event) => {
                          event.stopPropagation();
                          handleCopyHash(node.hash);
                        }}
                        aria-label={`Copy commit ${node.shortHash}`}
                        className="inline-flex h-[19px] w-[58px] shrink-0 items-center justify-center rounded border border-border/50 bg-muted/25 px-1 font-mono text-[10px] text-muted-foreground transition-colors outline-none hover:border-border hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
                      >
                        {copied ? (
                          <CheckIcon
                            aria-hidden
                            className="size-2.5 text-success"
                          />
                        ) : (
                          node.shortHash
                        )}
                      </button>
                    </TooltipTrigger>
                    <TooltipContent
                      side="bottom"
                      className="font-mono text-[10.5px]"
                    >
                      {copied ? "SHA copied" : `Copy ${node.hash}`}
                    </TooltipContent>
                  </Tooltip>

                  {/* Subject + inline ref badges */}
                  <div className="flex min-w-0 flex-1 items-center gap-1.5 overflow-hidden">
                    {isAhead ? (
                      <span
                        title="Ahead of upstream"
                        className="inline-flex h-4 shrink-0 items-center rounded border border-info/30 bg-info/10 px-1 font-mono text-[9px] text-info"
                      >
                        ↑
                      </span>
                    ) : null}

                    {badges.map((badge) => (
                      <RefBadgePill
                        key={badge.key}
                        badge={badge}
                        remoteProvenance={remoteProvenance}
                      />
                    ))}

                    <span
                      className={cn(
                        "min-w-0 flex-1 truncate text-[12px]",
                        row.isHead || selected
                          ? "font-medium text-foreground"
                          : "text-foreground/90",
                      )}
                      title={node.subject}
                    >
                      {node.subject || "(no subject)"}
                    </span>
                  </div>

                  {/* Author */}
                  <span
                    className="hidden max-w-28 shrink-0 truncate text-[10.5px] text-muted-foreground md:inline"
                    title={node.author}
                  >
                    {node.author}
                  </span>

                  {/* Relative age */}
                  <Tooltip>
                    <TooltipTrigger asChild>
                      <span className="w-11 shrink-0 text-right font-mono text-[10px] text-muted-foreground/85 tabular">
                        {age}
                      </span>
                    </TooltipTrigger>
                    <TooltipContent side="left" className="text-[11px]">
                      Authored on {exact}
                    </TooltipContent>
                  </Tooltip>
                </div>
              );
            })}

            {/* Bounded pagination footer */}
            {page.canLoadMore ? (
              <div className="flex items-center justify-center border-t border-border/40 px-3 py-2">
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  disabled={loadingMore}
                  onClick={() =>
                    setLimit((current) =>
                      Math.min(MAX_LIMIT, current + PAGE_STEP),
                    )
                  }
                  className="h-6 gap-1.5 font-mono text-[10px] text-muted-foreground hover:text-foreground"
                >
                  {loadingMore
                    ? "Loading more commits…"
                    : `Load ${Math.min(PAGE_STEP, MAX_LIMIT - page.commits.length)} more commits`}
                </Button>
              </div>
            ) : page.hasMore ? (
              <p className="border-t border-border/40 px-3 py-1.5 text-center font-mono text-[9.5px] text-muted-foreground/70">
                Read-only graph bounded to {page.commits.length} commits
                {page.truncated ? " (output limit reached)" : ""}
              </p>
            ) : null}
          </div>
        )}
      </div>

      {/* On-demand commit inspector (zero chrome until a commit is clicked) */}
      {selectedHash ? (
        <CommitInspector
          repositoryId={repositoryId}
          hash={selectedHash}
          badges={badgesByHash.get(selectedHash) ?? []}
          knownHashes={knownHashes}
          now={now}
          view={view}
          onViewChange={onViewChange}
          onSelectCommit={handleJumpToCommit}
          onClose={() => setSelectedHash(null)}
        />
      ) : null}
    </div>
  );
});
