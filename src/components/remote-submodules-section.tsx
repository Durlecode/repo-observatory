import { PackageIcon } from "lucide-react";

import {
  CachedBadge,
  CopyableSha,
  TimestampBadge,
} from "@/components/remote-primitives";
import { Badge } from "@/components/ui/badge";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type { SubmoduleProbeInfo } from "@/lib/contracts";
import {
  submoduleProbeStatusMeta,
  type RemoteFailureContext,
} from "@/lib/remote";
import { cn } from "@/lib/utils";

export function RemoteSubmodulesSection({
  submodules,
  checkedAt,
  cached,
  failure,
  now,
  copiedKey,
  onCopy,
}: {
  submodules: readonly SubmoduleProbeInfo[];
  checkedAt: string;
  cached: boolean;
  failure: RemoteFailureContext | null;
  now: number;
  copiedKey: string | null;
  onCopy: (key: string, value: string) => void;
}) {
  if (submodules.length === 0) {
    return null;
  }

  const driftedCount = submodules.filter((sub) => sub.drifted).length;
  const errorCount = submodules.filter((sub) => Boolean(sub.error)).length;

  return (
    <section className="overflow-hidden rounded-md border border-border/60 bg-card/30">
      <header className="flex flex-wrap items-center gap-2 border-b border-border/50 bg-muted/20 px-3 py-1.5">
        <PackageIcon aria-hidden className="size-3 text-muted-foreground" />
        <span className="font-mono text-[10px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
          Submodules
        </span>
        <Badge
          variant="outline"
          className="h-4 rounded px-1.5 font-mono text-[9.5px] tabular"
        >
          {submodules.length}
        </Badge>
        {driftedCount > 0 ? (
          <Badge
            variant="outline"
            className={cn(
              "h-4 rounded px-1.5 font-mono text-[9.5px] tabular",
              cached
                ? "border-border/70 bg-muted/40 text-muted-foreground"
                : "border-info/35 bg-info/10 text-info",
            )}
          >
            {driftedCount} remote drifted
          </Badge>
        ) : null}
        {errorCount > 0 ? (
          <Badge
            variant="outline"
            className="h-4 rounded border-danger/40 bg-danger/10 px-1.5 font-mono text-[9.5px] text-danger tabular"
          >
            {errorCount} error
          </Badge>
        ) : null}
        {cached && failure ? (
          <CachedBadge failure={failure} now={now} subject="probe" />
        ) : null}
        <span className="ml-auto">
          <TimestampBadge prefix="checked" timestamp={checkedAt} now={now} />
        </span>
      </header>
      <ul className="m-0 list-none p-0">
        {submodules.map((sub) => {
          const status = submoduleProbeStatusMeta(sub, cached);
          const showDiffShas =
            Boolean(sub.pinnedSha && sub.remoteSha) &&
            sub.pinnedSha !== sub.remoteSha;
          const singleSha = sub.remoteSha ?? sub.pinnedSha ?? null;

          return (
            <li
              key={sub.path}
              className="flex flex-col gap-1 border-b border-border/40 px-3 py-2 text-[11.5px] transition-colors last:border-b-0 hover:bg-accent/25"
            >
              <div className="flex flex-wrap items-center gap-2">
                <Tooltip>
                  <TooltipTrigger asChild>
                    <span
                      tabIndex={0}
                      className="min-w-0 truncate font-mono text-[11px] font-medium text-foreground outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
                    >
                      {sub.path}
                    </span>
                  </TooltipTrigger>
                  <TooltipContent
                    side="bottom"
                    className="max-w-96 space-y-0.5 text-[11px] leading-relaxed"
                  >
                    <p className="font-mono font-medium">
                      {sub.name !== sub.path
                        ? `${sub.path} (${sub.name})`
                        : sub.path}
                    </p>
                    {sub.url ? (
                      <p className="break-all font-mono opacity-75">
                        {sub.url}
                      </p>
                    ) : null}
                    {sub.pinnedSha ? (
                      <p className="font-mono opacity-75">
                        pin: {sub.pinnedSha.slice(0, 12)}
                      </p>
                    ) : null}
                    {sub.localHeadSha ? (
                      <p className="font-mono opacity-75">
                        local: {sub.localHeadSha.slice(0, 12)}
                      </p>
                    ) : null}
                    {sub.remoteSha ? (
                      <p className="font-mono opacity-75">
                        remote: {sub.remoteSha.slice(0, 12)}
                      </p>
                    ) : null}
                  </TooltipContent>
                </Tooltip>

                {sub.targetBranch ? (
                  <span className="rounded border border-border/60 bg-background/60 px-1.5 font-mono text-[9.5px] text-muted-foreground">
                    {sub.targetBranch}
                  </span>
                ) : null}

                {sub.remoteHost ? (
                  <span className="hidden font-mono text-[10px] text-muted-foreground/75 sm:inline">
                    {sub.remoteHost}
                  </span>
                ) : null}

                <Badge
                  variant="outline"
                  className={cn(
                    "h-4 rounded px-1.5 font-mono text-[9px]",
                    status.toneClass,
                  )}
                >
                  {status.label}
                </Badge>

                {sub.localMismatch ? (
                  <Tooltip>
                    <TooltipTrigger asChild>
                      <Badge
                        variant="outline"
                        tabIndex={0}
                        className="h-4 rounded border-warning/40 bg-warning/10 px-1.5 font-mono text-[9px] text-warning outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
                      >
                        local ≠ pin
                      </Badge>
                    </TooltipTrigger>
                    <TooltipContent
                      side="bottom"
                      className="max-w-80 text-[11px] leading-relaxed"
                    >
                      Checked-out submodule HEAD (
                      {sub.localHeadSha?.slice(0, 7) ?? "unknown"}) differs from
                      the parent gitlink ({sub.pinnedSha?.slice(0, 7) ?? "unknown"}).
                    </TooltipContent>
                  </Tooltip>
                ) : null}

                <div className="ml-auto flex flex-wrap items-center gap-1.5 font-mono text-[10px]">
                  {showDiffShas && sub.pinnedSha && sub.remoteSha ? (
                    <>
                      <span className="inline-flex items-center gap-1">
                        <span className="text-muted-foreground/75">pin</span>
                        <CopyableSha
                          sha={sub.pinnedSha}
                          copiedKey={copiedKey}
                          onCopy={onCopy}
                        />
                      </span>
                      <span className="inline-flex items-center gap-1">
                        <span className="text-muted-foreground/75">
                          ≠ remote
                        </span>
                        <CopyableSha
                          sha={sub.remoteSha}
                          copiedKey={copiedKey}
                          onCopy={onCopy}
                        />
                      </span>
                    </>
                  ) : singleSha ? (
                    <span className="inline-flex items-center gap-1">
                      <span className="text-muted-foreground/75">
                        {sub.remoteSha ? "= remote" : "pin"}
                      </span>
                      <CopyableSha
                        sha={singleSha}
                        copiedKey={copiedKey}
                        onCopy={onCopy}
                      />
                    </span>
                  ) : null}
                </div>
              </div>

              {sub.error ? (
                <p className="font-mono text-[10.5px] leading-snug text-danger/90">
                  {sub.error}
                </p>
              ) : null}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
