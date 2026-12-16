import { memo, useCallback, useRef, useState } from "react";
import {
  ArchiveIcon,
  ArrowUpRightIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  Code2Icon,
  FolderOpenIcon,
  LayersIcon,
  PackageIcon,
  ScissorsIcon,
  SquareTerminalIcon,
  XIcon,
} from "lucide-react";

import { DiffViewer } from "@/components/diff-viewer";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type {
  DiffResult,
  RepoRemoteSnapshot,
  StashInfo,
  SubmoduleInfo,
  WorktreeInfo,
  WorktreeOverlap,
} from "@/lib/contracts";
import type { DiffView } from "@/lib/diff";
import { formatRelativeTime, pluralize } from "@/lib/format";
import { FILE_MANAGER_LABEL } from "@/lib/platform";
import { findRemoteSubmodule, remoteSourceLabel } from "@/lib/remote";
import { errorMessage, getStashDiff } from "@/lib/tauri-api";
import { cn } from "@/lib/utils";

export const WorktreesSection = memo(function WorktreesSection({
  worktrees,
  overlaps = [],
  editorLabel,
  onOpenEditor,
  onOpenFinder,
  onOpenTerminal,
  onSelectRepository,
  onSelectOverlapFile,
}: {
  worktrees: readonly WorktreeInfo[];
  overlaps?: readonly WorktreeOverlap[];
  editorLabel: string;
  onOpenEditor: (path: string) => void;
  onOpenFinder: (path: string) => void;
  onOpenTerminal: (path: string) => void;
  onSelectRepository?: (id: string) => void;
  onSelectOverlapFile?: (path: string) => void;
}) {
  const [open, setOpen] = useState(true);
  const outsideRootWorktreeCount = worktrees.filter(
    (worktree) => worktree.outsideRoot,
  ).length;
  const prunableWorktreeCount = worktrees.filter(
    (worktree) => worktree.prunable,
  ).length;
  const totalOverlapPaths = overlaps.reduce(
    (sum, item) => sum + item.totalPaths,
    0,
  );

  return (
    <div className="mx-4 mt-2 shrink-0 overflow-hidden rounded-md border border-border/60 bg-card/30">
      <button
        type="button"
        onClick={() => setOpen((current) => !current)}
        aria-expanded={open}
        className="flex w-full items-center gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-accent/30"
      >
        {open ? (
          <ChevronDownIcon aria-hidden className="size-3 text-muted-foreground" />
        ) : (
          <ChevronRightIcon aria-hidden className="size-3 text-muted-foreground" />
        )}
        <LayersIcon aria-hidden className="size-3.5 text-muted-foreground" />
        <span className="font-mono text-[10px] tracking-[0.14em] text-muted-foreground uppercase">
          Worktrees
        </span>
        {outsideRootWorktreeCount > 0 ? (
          <Badge
            variant="outline"
            className="h-4 rounded border-warning/40 bg-warning/10 px-1 font-mono text-[9px] text-warning"
          >
            {outsideRootWorktreeCount} outside root
          </Badge>
        ) : null}
        {prunableWorktreeCount > 0 ? (
          <Badge
            variant="outline"
            className="h-4 rounded border-danger/40 bg-danger/10 px-1 font-mono text-[9px] text-danger"
          >
            {prunableWorktreeCount} prunable
          </Badge>
        ) : null}
        {totalOverlapPaths > 0 ? (
          <Badge
            variant="outline"
            title="Modified paths also edited in a sibling worktree of the same repository"
            className="h-4 gap-1 rounded border-warning/45 bg-warning/10 px-1 font-mono text-[9px] text-warning tabular"
          >
            <ScissorsIcon aria-hidden className="size-2.5" />
            {pluralize(totalOverlapPaths, "overlapping file")}
          </Badge>
        ) : null}
        <span className="ml-auto font-mono text-[10px] text-muted-foreground tabular">
          {pluralize(worktrees.length, "worktree")}
        </span>
      </button>
      {open ? (
        <ul className="border-t border-border/40">
          {worktrees.map((worktree) => {
            const openBlockedReason = worktree.outsideRoot
              ? "Outside the active workspace root — confined open actions are disabled"
              : worktree.prunable
                ? "Worktree directory is missing on disk (prunable)"
                : null;
            const openDisabled = openBlockedReason !== null;
            return (
              <li
                key={worktree.path}
                className="flex min-w-0 items-center gap-2 border-b border-border/30 px-2.5 py-1 last:border-b-0"
              >
                <span
                  className="min-w-0 flex-1 truncate font-mono text-[10.5px]"
                  title={worktree.path}
                >
                  {worktree.path}
                </span>
                <span className="shrink-0 font-mono text-[10px] text-muted-foreground">
                  {worktree.branch ?? "Detached HEAD"}
                </span>
                <span className="shrink-0 font-mono text-[9.5px] text-muted-foreground/70">
                  {worktree.head.slice(0, 7)}
                </span>
                {worktree.isMain ? (
                  <Badge
                    variant="outline"
                    className="h-4 rounded px-1 font-mono text-[9px]"
                  >
                    main
                  </Badge>
                ) : null}
                {worktree.isBare ? (
                  <Badge
                    variant="outline"
                    className="h-4 rounded px-1 font-mono text-[9px] text-warning"
                  >
                    bare
                  </Badge>
                ) : null}
                {worktree.isDetached ? (
                  <Badge
                    variant="outline"
                    className="h-4 rounded px-1 font-mono text-[9px] text-info"
                  >
                    detached
                  </Badge>
                ) : null}
                {worktree.outsideRoot ? (
                  <Badge
                    variant="outline"
                    title="This worktree resides outside the active workspace root"
                    className="h-4 rounded border-warning/40 bg-warning/10 px-1 font-mono text-[9px] text-warning"
                  >
                    outside root
                  </Badge>
                ) : null}
                {worktree.prunable ? (
                  <Badge
                    variant="outline"
                    title="Git reports this worktree as prunable (working directory missing)"
                    className="h-4 rounded border-danger/40 bg-danger/10 px-1 font-mono text-[9px] text-danger"
                  >
                    prunable
                  </Badge>
                ) : null}
                <div className="flex shrink-0 items-center gap-0.5">
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    disabled={openDisabled}
                    aria-label={`Open worktree in ${editorLabel}`}
                    title={openBlockedReason ?? `Open in ${editorLabel}`}
                    onClick={() => onOpenEditor(worktree.path)}
                  >
                    <Code2Icon />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    disabled={openDisabled}
                    aria-label={`Open worktree in ${FILE_MANAGER_LABEL}`}
                    title={
                      openBlockedReason ?? `Open in ${FILE_MANAGER_LABEL}`
                    }
                    onClick={() => onOpenFinder(worktree.path)}
                  >
                    <FolderOpenIcon />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    disabled={openDisabled}
                    aria-label="Open worktree in Terminal"
                    title={openBlockedReason ?? "Open in Terminal"}
                    onClick={() => onOpenTerminal(worktree.path)}
                  >
                    <SquareTerminalIcon />
                  </Button>
                </div>
              </li>
            );
          })}
        </ul>
      ) : null}
      {open && overlaps.length > 0 ? (
        <div className="border-t border-warning/30 bg-warning/[0.04] px-2.5 py-1.5">
          <div className="space-y-1">
            {overlaps.map((overlap) => (
              <div
                key={overlap.siblingId}
                className="flex flex-wrap items-center gap-1.5 font-mono text-[10px]"
              >
                <ScissorsIcon
                  aria-hidden
                  className="size-3 shrink-0 text-warning"
                />
                <span className="text-muted-foreground">Shared edits with</span>
                {onSelectRepository ? (
                  <button
                    type="button"
                    onClick={() => onSelectRepository(overlap.siblingId)}
                    className="inline-flex items-center gap-0.5 rounded px-1 text-foreground underline decoration-border underline-offset-2 transition-colors hover:bg-accent/50"
                  >
                    <span>{overlap.siblingName}</span>
                    <ArrowUpRightIcon aria-hidden className="size-2.5" />
                  </button>
                ) : (
                  <span className="text-foreground">{overlap.siblingName}</span>
                )}
                <span className="text-muted-foreground/80">
                  ({overlap.siblingBranch})
                </span>
                <span className="text-muted-foreground/60">·</span>
                <div className="flex flex-wrap items-center gap-1">
                  {overlap.paths.slice(0, 4).map((path) =>
                    onSelectOverlapFile ? (
                      <button
                        key={path}
                        type="button"
                        onClick={() => onSelectOverlapFile(path)}
                        className="rounded border border-warning/35 bg-warning/10 px-1 py-0.25 text-[9.5px] text-warning transition-colors hover:bg-warning/20"
                      >
                        {path}
                      </button>
                    ) : (
                      <span
                        key={path}
                        className="rounded border border-warning/35 bg-warning/10 px-1 py-0.25 text-[9.5px] text-warning"
                      >
                        {path}
                      </span>
                    ),
                  )}
                  {overlap.totalPaths > 4 ? (
                    <span className="text-[9.5px] text-muted-foreground tabular">
                      +{overlap.totalPaths - 4} more
                    </span>
                  ) : null}
                </div>
              </div>
            ))}
          </div>
        </div>
      ) : null}
    </div>
  );
});

export const SubmodulesSection = memo(function SubmodulesSection({
  submodules,
  truncated,
  remoteRepo,
  remoteGeneratedAt,
  now,
  onOpenRemoteTab,
  onSelectRepository,
}: {
  submodules: readonly SubmoduleInfo[];
  truncated: boolean;
  remoteRepo?: RepoRemoteSnapshot;
  remoteGeneratedAt?: string;
  now: number;
  onOpenRemoteTab: () => void;
  onSelectRepository?: (id: string) => void;
}) {
  const dirtyCount = submodules.filter((sub) => sub.state === "dirty").length;
  const driftedCount = submodules.filter(
    (sub) => sub.state === "drifted",
  ).length;
  const uninitCount = submodules.filter(
    (sub) => sub.state === "uninitialized",
  ).length;
  const headMismatchCount = submodules.filter(
    (sub) => sub.behindLinkedHead,
  ).length;
  const remoteAttentionCount = submodules.filter((sub) => {
    const remoteSub = findRemoteSubmodule(
      remoteRepo?.probe?.submodules,
      sub.path,
    );
    return Boolean(remoteSub && (remoteSub.drifted || remoteSub.error));
  }).length;
  const hasAttention =
    dirtyCount > 0 ||
    driftedCount > 0 ||
    uninitCount > 0 ||
    headMismatchCount > 0 ||
    remoteAttentionCount > 0;

  const [open, setOpen] = useState(hasAttention);

  return (
    <div className="mx-4 mt-2 shrink-0 overflow-hidden rounded-md border border-border/60 bg-card/30">
      <button
        type="button"
        onClick={() => setOpen((current) => !current)}
        aria-expanded={open}
        className="flex w-full items-center gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-accent/30"
      >
        {open ? (
          <ChevronDownIcon aria-hidden className="size-3 text-muted-foreground" />
        ) : (
          <ChevronRightIcon aria-hidden className="size-3 text-muted-foreground" />
        )}
        <PackageIcon aria-hidden className="size-3.5 text-muted-foreground" />
        <span className="font-mono text-[10px] tracking-[0.14em] text-muted-foreground uppercase">
          Submodules
        </span>
        {!open ? (
          <>
            {dirtyCount > 0 ? (
              <Badge
                variant="outline"
                className="h-4 rounded border-warning/40 bg-warning/10 px-1 font-mono text-[9px] text-warning"
              >
                {dirtyCount} dirty
              </Badge>
            ) : null}
            {driftedCount > 0 ? (
              <Badge
                variant="outline"
                className="h-4 rounded border-info/40 bg-info/10 px-1 font-mono text-[9px] text-info"
              >
                {driftedCount} drifted
              </Badge>
            ) : null}
            {remoteAttentionCount > 0 ? (
              <Badge
                variant="outline"
                className="h-4 rounded border-info/35 bg-info/10 px-1 font-mono text-[9px] text-info"
              >
                {remoteAttentionCount} remote
              </Badge>
            ) : null}
            {headMismatchCount > 0 ? (
              <Badge
                variant="outline"
                className="h-4 rounded border-warning/40 bg-warning/10 px-1 font-mono text-[9px] text-warning"
              >
                {headMismatchCount} ≠ root HEAD
              </Badge>
            ) : null}
            {!hasAttention ? (
              <Badge
                variant="outline"
                className="h-4 rounded border-success/30 bg-success/10 px-1 font-mono text-[9px] text-success"
              >
                clean
              </Badge>
            ) : null}
          </>
        ) : null}
        <span className="ml-auto font-mono text-[10px] text-muted-foreground tabular">
          {pluralize(submodules.length, "submodule")}
          {truncated ? "+" : ""}
        </span>
      </button>
      {open ? (
        <ul className="border-t border-border/40">
          {submodules.map((submodule) => {
            const expectedShort = submodule.expectedCommit?.slice(0, 7) ?? null;
            const checkedShort =
              submodule.checkedOutCommit?.slice(0, 7) ?? null;
            const remoteSub = findRemoteSubmodule(
              remoteRepo?.probe?.submodules,
              submodule.path,
            );
            const remoteSubAttention =
              remoteSub && (remoteSub.drifted || Boolean(remoteSub.error))
                ? remoteSub
                : null;
            const stateTone =
              submodule.state === "dirty"
                ? "border-warning/40 bg-warning/10 text-warning"
                : submodule.state === "drifted"
                  ? "border-info/40 bg-info/10 text-info"
                  : submodule.state === "uninitialized"
                    ? "text-muted-foreground"
                    : "border-success/30 bg-success/10 text-success";
            return (
              <li
                key={submodule.path}
                className="flex min-w-0 items-center gap-2 border-b border-border/30 px-2.5 py-1 last:border-b-0"
              >
                <span
                  className="min-w-0 flex-1 truncate font-mono text-[10.5px]"
                  title={
                    submodule.url
                      ? `${submodule.path} (${submodule.url})`
                      : submodule.path
                  }
                >
                  {submodule.path}
                </span>
                {submodule.branch ? (
                  <span className="shrink-0 font-mono text-[10px] text-muted-foreground">
                    {submodule.branch}
                  </span>
                ) : null}
                {checkedShort || expectedShort ? (
                  <span
                    className="shrink-0 font-mono text-[9.5px] text-muted-foreground/75 tabular"
                    title={
                      submodule.state === "drifted" &&
                      checkedShort &&
                      expectedShort
                        ? `Checked out ${checkedShort} vs pinned ${expectedShort}`
                        : (submodule.checkedOutCommit ??
                          submodule.expectedCommit ??
                          undefined)
                    }
                  >
                    {submodule.state === "drifted" &&
                    checkedShort &&
                    expectedShort
                      ? `${checkedShort} ≠ ${expectedShort}`
                      : (checkedShort ?? expectedShort)}
                  </span>
                ) : null}
                <Badge
                  variant="outline"
                  className={cn(
                    "h-4 shrink-0 rounded px-1 font-mono text-[9px]",
                    stateTone,
                  )}
                >
                  {submodule.state}
                </Badge>
                {remoteSubAttention && remoteRepo ? (
                  <Tooltip>
                    <TooltipTrigger asChild>
                      <button
                        type="button"
                        onClick={onOpenRemoteTab}
                        className={cn(
                          "inline-flex h-4 shrink-0 items-center rounded border px-1 font-mono text-[9px] transition-colors outline-none focus-visible:ring-1 focus-visible:ring-ring/40",
                          remoteSubAttention.error
                            ? "border-danger/40 bg-danger/10 text-danger hover:bg-danger/15"
                            : "border-info/35 bg-info/10 text-info hover:bg-info/15",
                        )}
                      >
                        {remoteSubAttention.error
                          ? "probe error"
                          : "remote drifted"}
                      </button>
                    </TooltipTrigger>
                    <TooltipContent
                      side="bottom"
                      className="max-w-80 text-[11px] leading-relaxed"
                    >
                      {remoteSubAttention.error
                        ? `Remote submodule probe error: ${remoteSubAttention.error}`
                        : `Remote ${remoteSubAttention.targetBranch ?? "HEAD"} (${remoteSubAttention.remoteSha?.slice(0, 7) ?? "—"}) differs from pinned ${remoteSubAttention.pinnedSha?.slice(0, 7) ?? "—"}`}
                      {" · "}
                      {remoteSourceLabel(
                        remoteRepo.probe?.checkedAt ?? remoteGeneratedAt,
                        now,
                      )}
                      . Click to open Remote tab.
                    </TooltipContent>
                  </Tooltip>
                ) : null}
                {submodule.behindLinkedHead ? (
                  <Badge
                    variant="outline"
                    title="Submodule commit differs from the linked workspace repository HEAD"
                    className="h-4 shrink-0 rounded border-warning/40 bg-warning/10 px-1 font-mono text-[9px] text-warning"
                  >
                    ≠ root HEAD
                  </Badge>
                ) : null}
                {submodule.linkedRepositoryId &&
                submodule.linkedRepositoryName &&
                onSelectRepository ? (
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    title={`Inspect linked workspace repository ${submodule.linkedRepositoryName}`}
                    onClick={() =>
                      onSelectRepository(submodule.linkedRepositoryId!)
                    }
                    className="h-5 shrink-0 gap-1 px-1.5 font-mono text-[10px] text-foreground/85"
                  >
                    <span className="max-w-28 truncate">
                      {submodule.linkedRepositoryName}
                    </span>
                    <ArrowUpRightIcon aria-hidden className="size-2.5" />
                  </Button>
                ) : null}
              </li>
            );
          })}
        </ul>
      ) : null}
    </div>
  );
});

export const StashesSection = memo(function StashesSection({
  repositoryId,
  stashes,
  truncated,
  now,
  view,
}: {
  repositoryId: string;
  stashes: readonly StashInfo[];
  truncated: boolean;
  now: number;
  view: DiffView;
}) {
  const [open, setOpen] = useState(false);
  const [selectedIndex, setSelectedIndex] = useState<number | null>(null);
  const [diff, setDiff] = useState<DiffResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const requestSeqRef = useRef(0);

  const loadStashDiff = useCallback(
    (index: number) => {
      const seq = requestSeqRef.current + 1;
      requestSeqRef.current = seq;
      setLoading(true);
      setError(null);
      void getStashDiff(repositoryId, index).then(
        (result) => {
          if (requestSeqRef.current !== seq) {
            return;
          }
          setDiff(result);
          setLoading(false);
        },
        (err: unknown) => {
          if (requestSeqRef.current !== seq) {
            return;
          }
          setDiff(null);
          setError(errorMessage(err));
          setLoading(false);
        },
      );
    },
    [repositoryId],
  );

  const selectedStash =
    selectedIndex !== null
      ? (stashes.find((stash) => stash.index === selectedIndex) ?? null)
      : null;

  const handleToggleStash = (index: number) => {
    if (selectedStash?.index === index) {
      requestSeqRef.current += 1;
      setSelectedIndex(null);
      setDiff(null);
      setError(null);
      setLoading(false);
      return;
    }
    setSelectedIndex(index);
    setDiff(null);
    loadStashDiff(index);
  };

  return (
    <div className="mx-4 mt-2 shrink-0 overflow-hidden rounded-md border border-border/60 bg-card/30">
      <button
        type="button"
        onClick={() => setOpen((current) => !current)}
        aria-expanded={open}
        className="flex w-full items-center gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-accent/30"
      >
        {open ? (
          <ChevronDownIcon aria-hidden className="size-3 text-muted-foreground" />
        ) : (
          <ChevronRightIcon aria-hidden className="size-3 text-muted-foreground" />
        )}
        <ArchiveIcon aria-hidden className="size-3.5 text-info" />
        <span className="font-mono text-[10px] tracking-[0.14em] text-muted-foreground uppercase">
          Stashes
        </span>
        {!open && stashes[0] ? (
          <span className="min-w-0 flex-1 truncate font-mono text-[10px] text-muted-foreground/80">
            {stashes[0].reference}
            {stashes[0].branch ? ` (${stashes[0].branch})` : ""}:{" "}
            {stashes[0].message}
          </span>
        ) : null}
        <span className="ml-auto shrink-0 font-mono text-[10px] text-muted-foreground tabular">
          {pluralize(stashes.length, "stash", "stashes")}
          {truncated ? "+" : ""}
        </span>
      </button>
      {open ? (
        <div className="border-t border-border/40">
          <ul>
            {stashes.map((stash) => {
              const selected = selectedIndex === stash.index;
              return (
                <li
                  key={stash.reference}
                  className="border-b border-border/30 last:border-b-0"
                >
                  <button
                    type="button"
                    onClick={() => handleToggleStash(stash.index)}
                    aria-expanded={selected}
                    className={cn(
                      "flex w-full min-w-0 items-center gap-2 px-2.5 py-1 text-left transition-colors outline-none focus-visible:ring-1 focus-visible:ring-ring/40",
                      selected ? "bg-accent/70" : "hover:bg-accent/35",
                    )}
                  >
                    <span className="shrink-0 font-mono text-[10px] text-info tabular">
                      {stash.reference}
                    </span>
                    <span className="shrink-0 font-mono text-[9.5px] text-muted-foreground/70">
                      {stash.shortHash}
                    </span>
                    {stash.branch ? (
                      <Badge
                        variant="outline"
                        className="h-4 max-w-36 shrink-0 rounded px-1 font-mono text-[9px] text-muted-foreground"
                      >
                        <span className="truncate">{stash.branch}</span>
                      </Badge>
                    ) : null}
                    <span
                      className="min-w-0 flex-1 truncate text-[11px]"
                      title={stash.message}
                    >
                      {stash.message}
                    </span>
                    {stash.createdAt ? (
                      <span className="shrink-0 font-mono text-[9.5px] text-muted-foreground/75 tabular">
                        {formatRelativeTime(stash.createdAt, now)}
                      </span>
                    ) : null}
                  </button>
                </li>
              );
            })}
          </ul>
          {selectedStash ? (
            <div className="flex max-h-72 flex-col border-t border-border/50 bg-background/60">
              <div className="flex shrink-0 items-center gap-2 border-b border-border/50 bg-muted/20 px-2.5 py-1">
                <span className="font-mono text-[10px] text-info">
                  {selectedStash.reference}
                </span>
                <span className="min-w-0 flex-1 truncate text-[10.5px] text-muted-foreground">
                  {selectedStash.message} · read-only preview (no apply or drop)
                </span>
                <Button
                  type="button"
                  size="icon-xs"
                  variant="ghost"
                  aria-label="Close stash preview"
                  onClick={() => handleToggleStash(selectedStash.index)}
                >
                  <XIcon />
                </Button>
              </div>
              <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
                <DiffViewer
                  diff={diff}
                  loading={loading}
                  error={error}
                  view={view}
                  showFileHeaders
                  onRetry={() => loadStashDiff(selectedStash.index)}
                />
              </div>
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
});
