import { memo, useEffect, useState } from "react";
import {
  CheckIcon,
  CopyIcon,
  GitBranchIcon,
  GitForkIcon,
  TriangleAlertIcon,
} from "lucide-react";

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
import type { BranchHygieneSummary, LocalBranchInfo } from "@/lib/contracts";
import {
  formatActivityAge,
  formatExactDateTime,
  pluralize,
} from "@/lib/format";
import { cn } from "@/lib/utils";

function BranchRow({
  branch,
  baseRef,
  now,
  copiedName,
  onCopyName,
}: {
  branch: LocalBranchInfo;
  baseRef: string | null;
  now: number;
  copiedName: string | null;
  onCopyName: (name: string) => void;
}) {
  const copied = copiedName === branch.name;
  const age = branch.committedAt
    ? formatActivityAge(branch.committedAt, now)
    : "—";
  const exact = branch.committedAt
    ? `${formatExactDateTime(branch.committedAt)} (${branch.committedAt})`
    : "Commit date unavailable";

  return (
    <li className="flex min-w-0 items-center gap-2 border-b border-border/40 px-3 py-1.5 text-[11.5px] transition-colors last:border-b-0 hover:bg-accent/30">
      <Tooltip>
        <TooltipTrigger asChild>
          <button
            type="button"
            onClick={() => onCopyName(branch.name)}
            aria-label={`Copy branch ${branch.name}`}
            className="group/copy flex min-w-0 max-w-[44%] items-center gap-1.5 rounded text-left font-mono text-[11.5px] text-foreground transition-colors outline-none hover:text-foreground/90 focus-visible:ring-2 focus-visible:ring-ring/50"
          >
            {copied ? (
              <CheckIcon aria-hidden className="size-3 shrink-0 text-success" />
            ) : (
              <GitBranchIcon
                aria-hidden
                className={cn(
                  "size-3 shrink-0",
                  branch.isCurrent ? "text-agent" : "text-muted-foreground/70",
                )}
              />
            )}
            <span className="min-w-0 truncate">{branch.name}</span>
            <CopyIcon
              aria-hidden
              className="size-2.5 shrink-0 text-muted-foreground opacity-0 transition-opacity group-hover/copy:opacity-70"
            />
          </button>
        </TooltipTrigger>
        <TooltipContent side="bottom" className="font-mono text-[10.5px]">
          {copied ? "Branch name copied" : `Copy ${branch.name}`}
        </TooltipContent>
      </Tooltip>

      <div className="flex shrink-0 flex-wrap items-center gap-1">
        {branch.isCurrent ? (
          <Badge
            variant="outline"
            className="h-4 rounded border-agent/35 bg-agent/10 px-1 font-mono text-[9px] text-agent"
          >
            current
          </Badge>
        ) : null}
        {branch.worktreePath ? (
          <Tooltip>
            <TooltipTrigger asChild>
              <Badge
                variant="outline"
                tabIndex={0}
                className="h-4 gap-0.5 rounded px-1 font-mono text-[9px] text-muted-foreground outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
              >
                <GitForkIcon aria-hidden className="size-2.5" />
                worktree
              </Badge>
            </TooltipTrigger>
            <TooltipContent side="bottom" className="max-w-96 font-mono text-[10.5px]">
              Checked out in {branch.worktreePath}
            </TooltipContent>
          </Tooltip>
        ) : null}
        {branch.isAgentBranch ? (
          <Badge
            variant="outline"
            className="h-4 rounded border-agent/30 bg-agent/10 px-1 font-mono text-[9px] text-agent"
          >
            agent
          </Badge>
        ) : null}
        {branch.mergedIntoBase ? (
          <Tooltip>
            <TooltipTrigger asChild>
              <Badge
                variant="outline"
                tabIndex={0}
                className="h-4 rounded border-success/35 bg-success/10 px-1 font-mono text-[9px] text-success outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
              >
                merged
              </Badge>
            </TooltipTrigger>
            <TooltipContent side="bottom" className="max-w-80 text-[11px] leading-relaxed">
              Strictly merged into{" "}
              <span className="font-mono">{baseRef ?? "base"}</span> locally.
              Verify before deleting — Repo Observatory does not run fetch.
            </TooltipContent>
          </Tooltip>
        ) : null}
        {branch.upstreamGone ? (
          <Tooltip>
            <TooltipTrigger asChild>
              <Badge
                variant="outline"
                tabIndex={0}
                className="h-4 rounded border-warning/40 bg-warning/10 px-1 font-mono text-[9px] text-warning outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
              >
                upstream gone
              </Badge>
            </TooltipTrigger>
            <TooltipContent side="bottom" className="max-w-80 text-[11px] leading-relaxed">
              Tracked upstream is locally marked [gone]. Inspect commits before
              deleting in case it was squash-merged or force-pushed.
            </TooltipContent>
          </Tooltip>
        ) : null}
      </div>

      <div className="ml-auto flex min-w-0 items-center gap-2.5">
        {branch.upstream ? (
          <span
            className={cn(
              "hidden max-w-44 truncate font-mono text-[10px] sm:inline",
              branch.upstreamGone
                ? "text-warning/85 line-through"
                : "text-muted-foreground",
            )}
            title={branch.upstream}
          >
            {branch.upstream}
          </span>
        ) : null}
        {branch.ahead > 0 || branch.behind > 0 ? (
          <span className="inline-flex shrink-0 items-center gap-1 font-mono text-[10px] tabular">
            {branch.ahead > 0 ? (
              <span className="text-info">↑{branch.ahead}</span>
            ) : null}
            {branch.behind > 0 ? (
              <span className="text-warning">↓{branch.behind}</span>
            ) : null}
          </span>
        ) : null}
        <span className="hidden w-14 shrink-0 text-right font-mono text-[10px] text-muted-foreground/75 tabular md:inline">
          {branch.shortHash}
        </span>
        <Tooltip>
          <TooltipTrigger asChild>
            <span
              tabIndex={0}
              className="w-14 shrink-0 text-right font-mono text-[10.5px] text-muted-foreground tabular outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
            >
              {age}
            </span>
          </TooltipTrigger>
          <TooltipContent side="bottom" className="text-[11px]">
            Last commit on {exact}
          </TooltipContent>
        </Tooltip>
      </div>
    </li>
  );
}

export const BranchList = memo(function BranchList({
  branches,
  baseRef,
  truncated,
  summary,
  now,
}: {
  branches: readonly LocalBranchInfo[];
  baseRef: string | null;
  truncated: boolean;
  summary?: BranchHygieneSummary;
  now: number;
}) {
  const [copiedName, setCopiedName] = useState<string | null>(null);

  useEffect(() => {
    if (copiedName === null) {
      return;
    }
    const timer = window.setTimeout(() => setCopiedName(null), 1_200);
    return () => window.clearTimeout(timer);
  }, [copiedName]);

  const handleCopyName = (name: string) => {
    void copyText(name).then((ok) => {
      if (ok) {
        setCopiedName(name);
      }
    });
  };

  if (branches.length === 0) {
    return (
      <Empty className="m-auto max-w-md border-0">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <GitBranchIcon />
          </EmptyMedia>
          <EmptyTitle className="text-sm">No local branches yet</EmptyTitle>
          <EmptyDescription>
            This repository has no local refs under{" "}
            <span className="font-mono">refs/heads/</span> (for example an
            unborn initial branch).
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  }

  const mergedCount = summary?.mergedCount ?? 0;
  const goneCount = summary?.goneCount ?? 0;

  return (
    <div className="scroll-thin min-h-0 flex-1 overflow-y-auto">
      <div className="flex flex-col gap-3 px-4 py-3">
      <div className="flex flex-wrap items-center gap-2 text-[11px] text-muted-foreground">
        <span className="font-mono text-[10.5px] text-foreground/85 tabular">
          {pluralize(branches.length, "local branch", "local branches")}
          {truncated ? "+" : ""}
        </span>
        {mergedCount > 0 ? (
          <>
            <span aria-hidden className="opacity-40">
              ·
            </span>
            <span className="font-mono text-[10.5px] text-success tabular">
              {mergedCount} merged{baseRef ? ` into ${baseRef}` : ""}
            </span>
          </>
        ) : null}
        {goneCount > 0 ? (
          <>
            <span aria-hidden className="opacity-40">
              ·
            </span>
            <span className="font-mono text-[10.5px] text-warning tabular">
              {goneCount} upstream gone
            </span>
          </>
        ) : null}
        <span className="ml-auto font-mono text-[10px] text-muted-foreground/75">
          Local branches only — no git fetch or branch deletion is run by Repo
          Observatory.
        </span>
      </div>

      {truncated ? (
        <Alert className="shrink-0 border-warning/30 bg-warning/5 py-2">
          <TriangleAlertIcon className="text-warning" />
          <AlertTitle>Branch list truncated</AlertTitle>
          <AlertDescription>
            Showing the {branches.length} most recently committed local
            branches.
          </AlertDescription>
        </Alert>
      ) : null}

      <section className="overflow-hidden rounded-md border border-border/60 bg-card/30">
        <header className="flex flex-wrap items-center gap-2 border-b border-border/50 bg-muted/20 px-3 py-1.5">
          <span className="font-mono text-[10px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
            Local branches
          </span>
          <Badge
            variant="outline"
            className="h-4 rounded px-1.5 font-mono text-[9.5px] tabular"
          >
            {branches.length}
            {truncated ? "+" : ""}
          </Badge>
          {baseRef ? (
            <span className="ml-auto font-mono text-[9.5px] text-muted-foreground/80">
              merged check vs {baseRef} · sorted by latest commit
            </span>
          ) : null}
        </header>
        <ul className="m-0 list-none p-0">
          {branches.map((branch) => (
            <BranchRow
              key={branch.name}
              branch={branch}
              baseRef={baseRef}
              now={now}
              copiedName={copiedName}
              onCopyName={handleCopyName}
            />
          ))}
        </ul>
      </section>
      </div>
    </div>
  );
});
