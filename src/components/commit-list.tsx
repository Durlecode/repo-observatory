import { useEffect, useMemo, useState } from "react";
import {
  ArrowDownIcon,
  ArrowUpIcon,
  CheckIcon,
  GitCommitHorizontalIcon,
} from "lucide-react";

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
import type { CommitInfo, RepositoryCommits } from "@/lib/contracts";
import {
  formatActivityAge,
  formatExactDateTime,
  pluralize,
} from "@/lib/format";
import { cn } from "@/lib/utils";

function CommitRow({
  commit,
  now,
  isAhead,
  copiedHash,
  onCopyHash,
}: {
  commit: CommitInfo;
  now: number;
  isAhead?: boolean;
  copiedHash: string | null;
  onCopyHash: (hash: string) => void;
}) {
  const copied = copiedHash === commit.hash;
  const age = formatActivityAge(commit.authoredAt, now);
  const exact = `${formatExactDateTime(commit.authoredAt)} (${commit.authoredAt})`;

  return (
    <li className="flex min-w-0 items-center gap-2.5 border-b border-border/40 px-3 py-1.5 text-[11.5px] transition-colors last:border-b-0 hover:bg-accent/30">
      <Tooltip>
        <TooltipTrigger asChild>
          <button
            type="button"
            onClick={() => onCopyHash(commit.hash)}
            aria-label={`Copy commit ${commit.shortHash}`}
            className="inline-flex h-5 w-[62px] shrink-0 items-center justify-center gap-1 rounded border border-border/60 bg-muted/30 px-1.5 font-mono text-[10px] text-muted-foreground transition-colors outline-none hover:border-border hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
          >
            {copied ? (
              <CheckIcon aria-hidden className="size-2.5 text-success" />
            ) : (
              commit.shortHash
            )}
          </button>
        </TooltipTrigger>
        <TooltipContent side="bottom" className="font-mono text-[10.5px]">
          {copied ? "SHA copied" : `Copy ${commit.hash}`}
        </TooltipContent>
      </Tooltip>

      {isAhead ? (
        <span
          title="Ahead of upstream"
          className="inline-flex h-4 shrink-0 items-center rounded border border-info/30 bg-info/10 px-1 font-mono text-[9px] text-info"
        >
          ↑
        </span>
      ) : null}

      <span
        className="min-w-0 flex-1 truncate text-[12px] text-foreground"
        title={commit.subject}
      >
        {commit.subject || "(no subject)"}
      </span>

      <span
        className="hidden max-w-36 shrink-0 truncate text-[10.5px] text-muted-foreground sm:inline"
        title={commit.author}
      >
        {commit.author}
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
          Authored on {exact}
        </TooltipContent>
      </Tooltip>
    </li>
  );
}

function CommitSection({
  title,
  badge,
  badgeTone,
  note,
  commits,
  now,
  aheadHashes,
  copiedHash,
  onCopyHash,
}: {
  title: string;
  badge: string;
  badgeTone?: string;
  note?: string;
  commits: readonly CommitInfo[];
  now: number;
  aheadHashes?: ReadonlySet<string>;
  copiedHash: string | null;
  onCopyHash: (hash: string) => void;
}) {
  return (
    <section className="overflow-hidden rounded-md border border-border/60 bg-card/30">
      <header className="flex flex-wrap items-center gap-2 border-b border-border/50 bg-muted/20 px-3 py-1.5">
        <span className="font-mono text-[10px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
          {title}
        </span>
        <Badge
          variant="outline"
          className={cn(
            "h-4 rounded px-1.5 font-mono text-[9.5px] tabular",
            badgeTone,
          )}
        >
          {badge}
        </Badge>
        {note ? (
          <span className="ml-auto font-mono text-[9.5px] text-muted-foreground/80">
            {note}
          </span>
        ) : null}
      </header>
      <ul className="m-0 list-none p-0">
        {commits.map((commit) => (
          <CommitRow
            key={commit.hash}
            commit={commit}
            now={now}
            isAhead={aheadHashes?.has(commit.hash)}
            copiedHash={copiedHash}
            onCopyHash={onCopyHash}
          />
        ))}
      </ul>
    </section>
  );
}

export function CommitList({
  commits,
  branch,
  upstream,
  ahead,
  behind,
  now,
}: {
  commits: RepositoryCommits;
  branch: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  now: number;
}) {
  const [copiedHash, setCopiedHash] = useState<string | null>(null);

  useEffect(() => {
    if (copiedHash === null) {
      return;
    }
    const timer = window.setTimeout(() => setCopiedHash(null), 1_200);
    return () => window.clearTimeout(timer);
  }, [copiedHash]);

  const aheadHashes = useMemo(
    () => new Set(commits.ahead.map((commit) => commit.hash)),
    [commits.ahead],
  );

  const handleCopyHash = (hash: string) => {
    void copyText(hash).then((ok) => {
      if (ok) {
        setCopiedHash(hash);
      }
    });
  };

  if (
    commits.ahead.length === 0 &&
    commits.behind.length === 0 &&
    commits.recent.length === 0
  ) {
    return (
      <Empty className="m-auto max-w-md border-0">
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
    );
  }

  return (
    <div className="scroll-thin min-h-0 flex-1 overflow-y-auto">
      <div className="flex flex-col gap-3 px-4 py-3">
      <div className="flex flex-wrap items-center gap-2 text-[11px] text-muted-foreground">
        <span className="inline-flex items-center gap-1 font-mono text-[10.5px]">
          <ArrowUpIcon aria-hidden className="size-3 text-info" />
          <span className={ahead > 0 ? "text-info" : undefined}>
            {pluralize(ahead, "commit ahead", "commits ahead")}
          </span>
        </span>
        <span aria-hidden className="opacity-40">
          ·
        </span>
        <span className="inline-flex items-center gap-1 font-mono text-[10.5px]">
          <ArrowDownIcon aria-hidden className="size-3 text-warning" />
          <span className={behind > 0 ? "text-warning" : undefined}>
            {pluralize(behind, "commit behind", "commits behind")}
          </span>
        </span>
        <span className="ml-auto font-mono text-[10px] text-muted-foreground/75">
          {upstream
            ? `vs ${upstream} · local view (no fetch)`
            : "No upstream · local view"}
        </span>
      </div>

      {commits.ahead.length > 0 ? (
        <CommitSection
          title={`Ahead of ${upstream ?? "upstream"}`}
          badge={`↑${ahead}`}
          badgeTone="border-info/30 bg-info/10 text-info"
          note={
            commits.aheadTruncated
              ? `Showing latest ${commits.ahead.length} of ${ahead}`
              : undefined
          }
          commits={commits.ahead}
          now={now}
          copiedHash={copiedHash}
          onCopyHash={handleCopyHash}
        />
      ) : null}

      {commits.behind.length > 0 ? (
        <CommitSection
          title={`Behind ${upstream ?? "upstream"}`}
          badge={`↓${behind}`}
          badgeTone="border-warning/30 bg-warning/10 text-warning"
          note={
            commits.behindTruncated
              ? `Showing latest ${commits.behind.length} of ${behind}`
              : "Local tracking ref · no fetch"
          }
          commits={commits.behind}
          now={now}
          copiedHash={copiedHash}
          onCopyHash={handleCopyHash}
        />
      ) : null}

      {commits.recent.length > 0 ? (
        <CommitSection
          title={`Recent on ${branch || "HEAD"}`}
          badge={`${commits.recent.length}`}
          note="Read-only bounded log (up to 15)"
          commits={commits.recent}
          now={now}
          aheadHashes={aheadHashes.size > 0 ? aheadHashes : undefined}
          copiedHash={copiedHash}
          onCopyHash={handleCopyHash}
        />
      ) : null}
      </div>
    </div>
  );
}
