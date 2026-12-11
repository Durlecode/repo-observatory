import { memo, useState } from "react";
import {
  ArrowUpRightIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  Code2Icon,
  FolderOpenIcon,
  LayersIcon,
  PackageIcon,
  SquareTerminalIcon,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type {
  RepoRemoteSnapshot,
  SubmoduleInfo,
  WorktreeInfo,
} from "@/lib/contracts";
import { pluralize } from "@/lib/format";
import { FILE_MANAGER_LABEL } from "@/lib/platform";
import { findRemoteSubmodule, remoteSourceLabel } from "@/lib/remote";
import { cn } from "@/lib/utils";

export const WorktreesSection = memo(function WorktreesSection({
  worktrees,
  editorLabel,
  onOpenEditor,
  onOpenFinder,
  onOpenTerminal,
}: {
  worktrees: readonly WorktreeInfo[];
  editorLabel: string;
  onOpenEditor: (path: string) => void;
  onOpenFinder: (path: string) => void;
  onOpenTerminal: (path: string) => void;
}) {
  const [open, setOpen] = useState(true);
  const outsideRootWorktreeCount = worktrees.filter(
    (worktree) => worktree.outsideRoot,
  ).length;
  const prunableWorktreeCount = worktrees.filter(
    (worktree) => worktree.prunable,
  ).length;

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
  const [open, setOpen] = useState(true);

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
