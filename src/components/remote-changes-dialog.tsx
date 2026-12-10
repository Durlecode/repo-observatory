import { useEffect, useMemo, useState } from "react";
import { ArrowUpRightIcon, RadioIcon } from "lucide-react";

import {
  CopyUrlButton,
  TimestampBadge,
} from "@/components/remote-primitives";
import { Badge } from "@/components/ui/badge";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { copyText } from "@/lib/clipboard";
import type { RemoteEvent, RemoteSnapshot } from "@/lib/contracts";
import { pluralize } from "@/lib/format";
import {
  REMOTE_EVENTS_SEVERITY_OPTIONS,
  REMOTE_EVENTS_WINDOW_OPTIONS,
  filterRemoteEvents,
  isRemoteEventResolved,
  remoteEventKindMeta,
  remoteEventSeverityDotClass,
  remoteSourceLabel,
  type RemoteEventsSeverityFilter,
  type RemoteEventsWindow,
} from "@/lib/remote";
import { cn } from "@/lib/utils";

function isWindowOption(value: string): value is RemoteEventsWindow {
  return REMOTE_EVENTS_WINDOW_OPTIONS.some((option) => option.value === value);
}

function isSeverityOption(value: string): value is RemoteEventsSeverityFilter {
  return REMOTE_EVENTS_SEVERITY_OPTIONS.some(
    (option) => option.value === value,
  );
}

export function RemoteChangesDialog({
  open,
  onOpenChange,
  events,
  updatedAt,
  remoteSnapshot,
  activeGroupName,
  defaultWindow,
  now,
  onOpenRepositoryRemote,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  events: readonly RemoteEvent[];
  updatedAt: string | null;
  remoteSnapshot: RemoteSnapshot | null;
  activeGroupName: string | null;
  defaultWindow: RemoteEventsWindow;
  now: number;
  onOpenRepositoryRemote: (repositoryId: string) => void;
}) {
  const [windowFilter, setWindowFilter] =
    useState<RemoteEventsWindow>(defaultWindow);
  const [severityFilter, setSeverityFilter] =
    useState<RemoteEventsSeverityFilter>("all");
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setWindowFilter(defaultWindow);
      setSeverityFilter("all");
    }
  }, [defaultWindow, open]);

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

  const resolvedIds = useMemo(() => {
    const resolved = new Set<string>();
    const seenByRepo = new Map<string, RemoteEvent[]>();
    for (const event of events) {
      const newer = seenByRepo.get(event.repositoryId) ?? [];
      if (
        isRemoteEventResolved(
          event,
          newer,
          remoteSnapshot?.repositories[event.repositoryId],
        )
      ) {
        resolved.add(event.id);
      }
      newer.push(event);
      seenByRepo.set(event.repositoryId, newer);
    }
    return resolved;
  }, [events, remoteSnapshot]);

  const filtered = useMemo(
    () =>
      filterRemoteEvents(events, {
        window: windowFilter,
        minSeverity: severityFilter,
        now,
      }),
    [events, now, severityFilter, windowFilter],
  );

  const counts = useMemo(() => {
    let critical = 0;
    let warning = 0;
    let info = 0;
    for (const event of filtered) {
      if (event.severity === "critical") {
        critical += 1;
      } else if (event.severity === "warning") {
        warning += 1;
      } else {
        info += 1;
      }
    }
    return { critical, warning, info };
  }, [filtered]);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="flex max-h-[82vh] max-w-2xl flex-col gap-0 overflow-hidden p-0 sm:max-w-2xl">
        <DialogHeader className="shrink-0 gap-1 border-b border-border/60 px-4 py-3 pr-10">
          <div className="flex flex-wrap items-center gap-2">
            <RadioIcon aria-hidden className="size-3.5 text-muted-foreground" />
            <DialogTitle className="text-sm font-semibold tracking-tight">
              Remote Transitions
            </DialogTitle>
            {activeGroupName ? (
              <Badge
                variant="outline"
                className="h-4 rounded px-1.5 font-mono text-[9.5px]"
              >
                group: {activeGroupName}
              </Badge>
            ) : null}
            <span className="ml-auto font-mono text-[10px] text-muted-foreground/85 tabular">
              {remoteSourceLabel(updatedAt, now)}
            </span>
          </div>
          <DialogDescription className="text-[11.5px] text-muted-foreground">
            Offline journal of remote snapshot transitions. Select an entry to
            inspect the repository&apos;s Remote tab.
          </DialogDescription>
        </DialogHeader>

        <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border/60 bg-muted/20 px-4 py-2">
          <ToggleGroup
            type="single"
            value={severityFilter}
            onValueChange={(value) => {
              if (value && isSeverityOption(value)) {
                setSeverityFilter(value);
              }
            }}
            className="h-6"
            aria-label="Filter transitions by severity"
            rovingFocus={false}
          >
            {REMOTE_EVENTS_SEVERITY_OPTIONS.map((option) => (
              <ToggleGroupItem
                key={option.value}
                value={option.value}
                className="h-6 px-2 text-[10.5px] text-muted-foreground"
              >
                {option.label}
              </ToggleGroupItem>
            ))}
          </ToggleGroup>

          <ToggleGroup
            type="single"
            value={windowFilter}
            onValueChange={(value) => {
              if (value && isWindowOption(value)) {
                setWindowFilter(value);
              }
            }}
            className="h-6"
            aria-label="Filter transitions by time window"
            rovingFocus={false}
          >
            {REMOTE_EVENTS_WINDOW_OPTIONS.map((option) => (
              <ToggleGroupItem
                key={option.value}
                value={option.value}
                className="h-6 min-w-0 px-1.5 font-mono text-[10px] text-muted-foreground tabular"
              >
                {option.label}
              </ToggleGroupItem>
            ))}
          </ToggleGroup>

          <div className="ml-auto flex items-center gap-2 font-mono text-[10px] text-muted-foreground tabular">
            {counts.critical > 0 ? (
              <span className="text-danger">{counts.critical} crit</span>
            ) : null}
            {counts.warning > 0 ? (
              <span className="text-warning">{counts.warning} warn</span>
            ) : null}
            <span>
              {pluralize(filtered.length, "event")}
              {filtered.length !== events.length ? ` / ${events.length}` : ""}
            </span>
          </div>
        </div>

        <div className="scroll-thin min-h-0 flex-1 overflow-y-auto">
          {filtered.length === 0 ? (
            <Empty className="my-10 border-0">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <RadioIcon />
                </EmptyMedia>
                <EmptyTitle className="text-sm">
                  No matching transitions
                </EmptyTitle>
                <EmptyDescription>
                  No remote transitions recorded in this window and severity
                  filter. Try widening the time window to All.
                </EmptyDescription>
              </EmptyHeader>
            </Empty>
          ) : (
            <ul className="m-0 list-none p-0">
              {filtered.map((event) => {
                const kindMeta = remoteEventKindMeta(event.kind);
                const resolved = resolvedIds.has(event.id);
                const hasRemoteRepo = Boolean(
                  remoteSnapshot?.repositories[event.repositoryId],
                );
                const url = event.details?.url;
                return (
                  <li
                    key={event.id}
                    className={cn(
                      "group flex min-w-0 items-center gap-2 border-b border-border/40 px-4 py-2 text-[11.5px] transition-colors last:border-b-0 hover:bg-accent/35",
                      resolved && "opacity-75",
                    )}
                  >
                    <button
                      type="button"
                      onClick={() => {
                        onOpenRepositoryRemote(event.repositoryId);
                        onOpenChange(false);
                      }}
                      className="flex min-w-0 flex-1 items-center gap-2 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
                    >
                      <span
                        aria-hidden
                        className={cn(
                          "size-1.5 shrink-0 rounded-full",
                          resolved
                            ? "bg-muted-foreground/45"
                            : remoteEventSeverityDotClass(event.severity),
                        )}
                      />
                      <Badge
                        variant="outline"
                        className={cn(
                          "h-4 shrink-0 rounded px-1 font-mono text-[9px]",
                          resolved
                            ? "border-border/70 bg-muted/40 text-muted-foreground"
                            : kindMeta.toneClass,
                        )}
                      >
                        {kindMeta.label}
                      </Badge>
                      <span className="max-w-36 shrink-0 truncate font-mono text-[11px] font-medium text-foreground">
                        {event.repositoryName}
                      </span>
                      <span
                        className="min-w-0 flex-1 truncate text-[11.5px] text-muted-foreground group-hover:text-foreground/90"
                        title={event.summary}
                      >
                        {event.summary}
                      </span>
                      {resolved ? (
                        <Badge
                          variant="outline"
                          className="hidden h-4 shrink-0 rounded border-border/60 bg-muted/35 px-1 font-mono text-[8.5px] text-muted-foreground sm:inline-flex"
                        >
                          resolved
                        </Badge>
                      ) : null}
                      {hasRemoteRepo ? (
                        <ArrowUpRightIcon
                          aria-hidden
                          className="size-3 shrink-0 text-muted-foreground/50 opacity-0 transition-opacity group-hover:opacity-100"
                        />
                      ) : null}
                    </button>

                    <TimestampBadge timestamp={event.detectedAt} now={now} />
                    {url ? (
                      <CopyUrlButton
                        url={url}
                        label={`Copy remote URL for ${event.repositoryName}`}
                        copiedKey={copiedKey}
                        onCopy={handleCopy}
                      />
                    ) : null}
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
