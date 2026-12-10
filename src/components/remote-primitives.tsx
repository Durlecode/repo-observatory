import { CheckIcon, CopyIcon } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { formatActivityAge, formatExactDateTime } from "@/lib/format";
import type { RemoteFailureContext } from "@/lib/remote";

export function TimestampBadge({
  prefix,
  timestamp,
  now,
}: {
  prefix?: string;
  timestamp: string | null | undefined;
  now: number;
}) {
  if (!timestamp) {
    return null;
  }
  const age = formatActivityAge(timestamp, now);
  const exact = `${formatExactDateTime(timestamp)} (${timestamp})`;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          tabIndex={0}
          className="shrink-0 font-mono text-[10px] text-muted-foreground/85 tabular outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
        >
          {prefix ? `${prefix} ${age}` : age}
        </span>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="text-[11px]">
        {exact}
      </TooltipContent>
    </Tooltip>
  );
}

export function CopyableSha({
  sha,
  shortSha,
  copiedKey,
  onCopy,
}: {
  sha: string;
  shortSha?: string;
  copiedKey: string | null;
  onCopy: (key: string, value: string) => void;
}) {
  const key = `sha:${sha}`;
  const copied = copiedKey === key;
  const label = shortSha ?? sha.slice(0, 7);
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          onClick={() => onCopy(key, sha)}
          aria-label={`Copy commit ${label}`}
          className="inline-flex h-5 min-w-[60px] shrink-0 items-center justify-center gap-1 rounded border border-border/60 bg-muted/30 px-1.5 font-mono text-[10px] text-muted-foreground transition-colors outline-none hover:border-border hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
        >
          {copied ? (
            <CheckIcon aria-hidden className="size-2.5 text-success" />
          ) : (
            label
          )}
        </button>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="font-mono text-[10.5px]">
        {copied ? "SHA copied" : `Copy ${sha}`}
      </TooltipContent>
    </Tooltip>
  );
}

export function CopyUrlButton({
  url,
  label,
  copiedKey,
  onCopy,
}: {
  url: string;
  label: string;
  copiedKey: string | null;
  onCopy: (key: string, value: string) => void;
}) {
  const key = `url:${url}`;
  const copied = copiedKey === key;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          aria-label={label}
          onClick={(event) => {
            event.stopPropagation();
            onCopy(key, url);
          }}
          className="size-5 shrink-0 text-muted-foreground hover:text-foreground"
        >
          {copied ? (
            <CheckIcon aria-hidden className="size-2.5 text-success" />
          ) : (
            <CopyIcon aria-hidden className="size-2.5" />
          )}
        </Button>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="max-w-96 break-all text-[10.5px]">
        {copied ? "URL copied" : `Copy URL: ${url}`}
      </TooltipContent>
    </Tooltip>
  );
}

export function CachedBadge({
  failure,
  now,
  subject = "sync",
}: {
  failure: RemoteFailureContext;
  now: number;
  subject?: string;
}) {
  const failedAge = failure.failedAt
    ? ` (${formatActivityAge(failure.failedAt, now)})`
    : "";
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Badge
          variant="outline"
          tabIndex={0}
          className="h-4 rounded border-border/70 bg-muted/40 px-1.5 font-mono text-[9.5px] text-muted-foreground outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
        >
          cached
        </Badge>
      </TooltipTrigger>
      <TooltipContent
        side="bottom"
        className="max-w-72 text-[11px] leading-relaxed"
      >
        Preserved from an earlier {subject}; the latest remote check failed
        {failedAge}: {failure.reason}.
      </TooltipContent>
    </Tooltip>
  );
}
