import { useState } from "react";
import { RadioIcon } from "lucide-react";

import {
  CopyUrlButton,
  TimestampBadge,
} from "@/components/remote-primitives";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import type { RemoteEvent } from "@/lib/contracts";
import {
  remoteEventKindMeta,
  remoteEventSeverityDotClass,
} from "@/lib/remote";
import { cn } from "@/lib/utils";

const INITIAL_VISIBLE_EVENTS = 5;

export function RemoteEventsSection({
  events,
  now,
  copiedKey,
  onCopy,
}: {
  events: readonly RemoteEvent[];
  now: number;
  copiedKey: string | null;
  onCopy: (key: string, value: string) => void;
}) {
  const [expanded, setExpanded] = useState(false);

  if (events.length === 0) {
    return null;
  }

  const visible = expanded ? events : events.slice(0, INITIAL_VISIBLE_EVENTS);
  const hiddenCount = events.length - visible.length;

  return (
    <section className="overflow-hidden rounded-md border border-border/60 bg-card/30">
      <header className="flex flex-wrap items-center gap-2 border-b border-border/50 bg-muted/20 px-3 py-1.5">
        <RadioIcon aria-hidden className="size-3 text-muted-foreground" />
        <span className="font-mono text-[10px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
          Recent Transitions
        </span>
        <Badge
          variant="outline"
          className="h-4 rounded px-1.5 font-mono text-[9.5px] tabular"
        >
          {events.length}
        </Badge>
        <span className="ml-auto">
          <TimestampBadge
            prefix="latest"
            timestamp={events[0]?.detectedAt}
            now={now}
          />
        </span>
      </header>
      <ul className="m-0 list-none p-0">
        {visible.map((event) => {
          const kindMeta = remoteEventKindMeta(event.kind);
          const url = event.details?.url;
          return (
            <li
              key={event.id}
              className="flex min-w-0 items-center gap-2 border-b border-border/40 px-3 py-1.5 text-[11.5px] transition-colors last:border-b-0 hover:bg-accent/25"
            >
              <span
                aria-hidden
                className={cn(
                  "size-1.5 shrink-0 rounded-full",
                  remoteEventSeverityDotClass(event.severity),
                )}
              />
              <Badge
                variant="outline"
                className={cn(
                  "h-4 shrink-0 rounded px-1 font-mono text-[9px]",
                  kindMeta.toneClass,
                )}
              >
                {kindMeta.label}
              </Badge>
              <span
                className="min-w-0 flex-1 truncate text-[11.5px] text-foreground/90"
                title={event.summary}
              >
                {event.summary}
              </span>
              <TimestampBadge timestamp={event.detectedAt} now={now} />
              {url ? (
                <CopyUrlButton
                  url={url}
                  label="Copy remote event URL"
                  copiedKey={copiedKey}
                  onCopy={onCopy}
                />
              ) : null}
            </li>
          );
        })}
      </ul>
      {events.length > INITIAL_VISIBLE_EVENTS ? (
        <div className="flex items-center justify-end border-t border-border/40 bg-muted/15 px-3 py-1">
          <Button
            type="button"
            variant="ghost"
            size="xs"
            onClick={() => setExpanded((current) => !current)}
            className="h-5 px-1.5 font-mono text-[10px] text-muted-foreground hover:text-foreground"
          >
            {expanded
              ? "Show fewer"
              : `Show all (${events.length} · +${hiddenCount})`}
          </Button>
        </div>
      ) : null}
    </section>
  );
}
