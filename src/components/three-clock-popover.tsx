import type {
  LocalModificationEstimate,
  RepoRemoteSnapshot,
  RepositoryActivity,
} from "@/lib/contracts";
import { formatDateTime, formatRelativeTime } from "@/lib/format";
import { cn } from "@/lib/utils";

type ClockMark = {
  key: "disk" | "remote" | "git";
  label: string;
  at: string;
  ms: number;
  note?: string;
  dotClass: string;
  textClass: string;
};

/**
 * "La montre à trois échappements" — projects the three distinct clocks
 * already tracked by the engine (disk mtime estimate, remote check, observed
 * Git state change) onto one hairline scale, plus an honest hatched span when
 * the observatory session started after an earlier disk/remote timestamp.
 */
export function ThreeClockTooltipContent({
  activity,
  estimate,
  remote,
  sessionStartedAtMs,
  now,
}: {
  activity: RepositoryActivity | null;
  estimate: LocalModificationEstimate | null;
  remote: RepoRemoteSnapshot | undefined;
  sessionStartedAtMs: number;
  now: number;
}) {
  const marks: ClockMark[] = [];

  if (estimate) {
    const ms = Date.parse(estimate.at);
    if (!Number.isNaN(ms)) {
      marks.push({
        key: "disk",
        label: "Disk (mtime)",
        at: estimate.at,
        ms,
        note: estimate.partial ? "partial estimate" : "local files",
        dotClass: "bg-warning",
        textClass: "text-warning",
      });
    }
  }

  const remoteAt = remote?.forge?.syncedAt ?? remote?.probe?.checkedAt ?? null;
  if (remoteAt) {
    const ms = Date.parse(remoteAt);
    if (!Number.isNaN(ms)) {
      marks.push({
        key: "remote",
        label: "Remote check",
        at: remoteAt,
        ms,
        note: remote?.forge?.syncedAt ? "forge sync" : "probe",
        dotClass: "bg-info",
        textClass: "text-info",
      });
    }
  }

  const gitAt = activity?.lastChangedAt ?? activity?.firstObservedAt ?? null;
  if (gitAt) {
    const ms = Date.parse(gitAt);
    if (!Number.isNaN(ms)) {
      marks.push({
        key: "git",
        label: activity?.lastChangedAt ? "Git observed" : "Baseline",
        at: gitAt,
        ms,
        note: activity?.lastChangedAt ? "detected by observatory" : "first scan",
        dotClass: "bg-foreground",
        textClass: "text-foreground",
      });
    }
  }

  marks.sort((left, right) => left.ms - right.ms);

  const earliestMark = marks[0] ?? null;
  const earliestMs = earliestMark?.ms ?? now;
  const latestMs = Math.max(now, marks[marks.length - 1]?.ms ?? now);
  const spanMs = Math.max(1, latestMs - earliestMs);

  const positionOf = (ms: number) =>
    latestMs === earliestMs
      ? 100
      : Math.min(100, Math.max(0, ((ms - earliestMs) / spanMs) * 100));

  // Show a hatched blind-spot span when an earlier disk or remote timestamp
  // precedes the current observatory session start and Git observation occurred
  // at or after startup — explaining why "observed now" does not mean "edited now".
  const showBlindSpot =
    marks.length >= 2 &&
    earliestMs < sessionStartedAtMs - 60_000 &&
    sessionStartedAtMs <= latestMs;
  const blindEndPct = showBlindSpot ? positionOf(sessionStartedAtMs) : 0;

  return (
    <div className="w-72 space-y-2 py-0.5 text-[11px] leading-snug text-popover-foreground">
      <div className="flex items-center justify-between gap-2">
        <span className="font-mono text-[9.5px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
          Observation clocks
        </span>
        <span className="font-mono text-[9.5px] text-muted-foreground/75 tabular">
          {marks.length} {marks.length === 1 ? "source" : "sources"}
        </span>
      </div>

      {marks.length >= 2 ? (
        <div className="space-y-1">
          <div className="relative mx-1 h-3 py-1">
            <div className="relative h-1 w-full overflow-hidden rounded-full bg-border">
              {showBlindSpot && blindEndPct > 2 ? (
                <div
                  aria-hidden
                  className="absolute inset-y-0 left-0 opacity-45"
                  style={{
                    width: `${blindEndPct}%`,
                    backgroundImage:
                      "repeating-linear-gradient(-45deg, transparent, transparent 2px, var(--muted-foreground) 2px, var(--muted-foreground) 4px)",
                  }}
                />
              ) : null}
            </div>
            <span
              aria-hidden
              className="absolute top-1/2 right-0 h-2.5 w-px -translate-y-1/2 bg-muted-foreground/50"
            />
            {marks.map((mark) => (
              <span
                key={mark.key}
                aria-hidden
                style={{ left: `${positionOf(mark.ms)}%` }}
                className={cn(
                  "absolute top-1/2 size-2 -translate-x-1/2 -translate-y-1/2 rounded-full ring-2 ring-popover",
                  mark.dotClass,
                )}
              />
            ))}
          </div>
          <div className="flex items-center justify-between font-mono text-[9px] text-muted-foreground/75 tabular">
            <span>
              {earliestMark ? formatRelativeTime(earliestMark.at, now) : ""}
            </span>
            <span>now</span>
          </div>
        </div>
      ) : null}

      <dl className="space-y-1">
        {marks.length === 0 ? (
          <p className="text-muted-foreground">No observation timestamp yet.</p>
        ) : (
          marks.map((mark) => (
            <div
              key={mark.key}
              className="flex items-baseline justify-between gap-2 font-mono text-[10px]"
            >
              <dt className="flex min-w-0 items-center gap-1.5">
                <span
                  aria-hidden
                  className={cn("size-1.5 shrink-0 rounded-full", mark.dotClass)}
                />
                <span className="truncate text-popover-foreground/90">
                  {mark.label}
                </span>
              </dt>
              <dd className="shrink-0 text-right tabular">
                <span className={mark.textClass}>
                  {formatRelativeTime(mark.at, now)}
                </span>
                <span className="ml-1.5 text-[9.5px] text-muted-foreground/75">
                  {formatDateTime(mark.at)}
                </span>
              </dd>
            </div>
          ))
        )}
      </dl>

      {showBlindSpot ? (
        <p className="border-t border-border/50 pt-1.5 text-[10px] text-muted-foreground">
          Hatched span predates this session (
          {formatDateTime(new Date(sessionStartedAtMs).toISOString())}): earlier
          changes occurred while Repo Observatory was closed or inactive.
        </p>
      ) : null}
    </div>
  );
}
