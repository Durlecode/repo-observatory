import type { LiveStatus } from "@/hooks/use-observatory";
import type { RepositoryDotStatus } from "@/lib/activity";
import type { WatcherStatus } from "@/lib/contracts";
import { formatDateTime } from "@/lib/format";
import { formatShortcut, IS_MACOS } from "@/lib/platform";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

const STATUS_META: Record<
  RepositoryDotStatus,
  { label: string; hint: string; dot: string }
> = {
  live: {
    label: "Active",
    hint: "Git change observed less than 2 minutes ago. The halo fades as the observation ages.",
    dot: "bg-success signal-pulse",
  },
  conflict: {
    label: "Conflict or error",
    hint: "Unresolved conflicts or repository inspection failed. Highest priority.",
    dot: "bg-danger",
  },
  dirty: {
    label: "Local changes",
    hint: "Staged, unstaged, or untracked files, without conflicts.",
    dot: "bg-warning ring-2 ring-warning/20",
  },
  ahead_behind: {
    label: "Ahead or behind",
    hint: "No local changes, but commits ahead of or behind the local upstream.",
    dot: "bg-info",
  },
  clean: {
    label: "Clean",
    hint: "No local changes detected and no divergence from the local upstream.",
    dot: "bg-muted-foreground/35",
  },
};

export function StatusDot({
  status,
  className,
}: {
  status: RepositoryDotStatus;
  className?: string;
}) {
  const meta = STATUS_META[status];

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          role="img"
          aria-label={`${meta.label} — ${meta.hint}`}
          tabIndex={0}
          className={cn(
            "inline-block size-1.5 shrink-0 rounded-full outline-none focus-visible:ring-2 focus-visible:ring-ring/50",
            meta.dot,
            className,
          )}
        />
      </TooltipTrigger>
      <TooltipContent
        side="right"
        className="max-w-64 text-[11px] leading-relaxed"
      >
        <span className="font-medium">{meta.label}</span> — {meta.hint}
      </TooltipContent>
    </Tooltip>
  );
}

const WATCHER_SIGNAL: Record<
  LiveStatus,
  { label: string; dot: string }
> = {
  live: { label: "Live", dot: "bg-success ring-2 ring-success/20" },
  starting: { label: "Starting", dot: "bg-warning" },
  paused: { label: "Paused", dot: "bg-muted-foreground/45" },
  error: { label: "Error", dot: "bg-danger" },
};

/** Titlebar watcher signal; the tooltip never invents a connection. */
export function WatcherLiveDot({
  status,
  watcher,
}: {
  status: LiveStatus;
  watcher: WatcherStatus;
}) {
  const signal = WATCHER_SIGNAL[status];
  const watcherLabel = IS_MACOS ? "FSEvents watcher" : "File watcher";

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          role="status"
          aria-live="polite"
          aria-label={`${watcherLabel}: ${signal.label}`}
          data-tauri-drag-region="false"
          tabIndex={0}
          className="inline-flex h-5 shrink-0 items-center gap-1.5 rounded border border-border/50 bg-muted/25 px-1.5 font-mono text-[9.5px] text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
        >
          <span aria-hidden className={cn("size-1.5 rounded-full", signal.dot)} />
          <span className="hidden min-[740px]:inline">{signal.label}</span>
        </span>
      </TooltipTrigger>
      <TooltipContent
        side="bottom"
        className="max-w-72 space-y-0.5 text-[11px] leading-relaxed"
      >
        <p className="font-medium">
          {watcherLabel} · {signal.label}
        </p>
        {status === "paused" ? (
          <p className="opacity-80">
            Paused in Settings. Refresh manually with {formatShortcut("R")}.
          </p>
        ) : (
          <>
            <p className="opacity-80">
              Root: {watcher.watchingRoot ?? "none"}
            </p>
            <p className="opacity-80">
              Last event:{" "}
              {watcher.lastEventAt
                ? formatDateTime(watcher.lastEventAt)
                : "none"}
            </p>
          </>
        )}
        {watcher.error ? (
          <p className="opacity-90">Error: {watcher.error}</p>
        ) : null}
      </TooltipContent>
    </Tooltip>
  );
}
