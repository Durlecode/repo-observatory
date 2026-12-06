import {
  FileCode2Icon,
  NetworkIcon,
  RefreshCwIcon,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Skeleton } from "@/components/ui/skeleton";
import type { DiffMode, FileChange } from "@/lib/contracts";
import type { DiffFileSummary } from "@/lib/diff";
import {
  fileStatusMeta,
  pluralize,
  visibleLineDelta,
} from "@/lib/format";
import { cn } from "@/lib/utils";

type ChangeListProps = {
  files: FileChange[];
  mode: DiffMode;
  selectedPath: string | null;
  onSelect: (path: string | null) => void;
  compareRef: string | null;
  compareFiles?: DiffFileSummary[];
  compareLoading?: boolean;
  compareError?: string | null;
  compareTruncated?: boolean;
  onRetryCompare?: () => void;
};

function FileRow({
  file,
  selected,
  onSelect,
}: {
  file: FileChange;
  selected: boolean;
  onSelect: () => void;
}) {
  const meta = fileStatusMeta(file.status);
  const delta = visibleLineDelta(file.additions, file.deletions);

  return (
    <button
      type="button"
      onClick={onSelect}
      aria-pressed={selected}
      title={file.path}
      className={cn(
        "flex w-full min-w-0 items-start gap-2 border-l-2 px-2.5 py-1.5 text-left transition-colors",
        selected
          ? "border-primary bg-accent/70"
          : "border-transparent hover:bg-accent/40",
      )}
    >
      <Badge
        variant="outline"
        className={cn(
          "mt-px h-4 shrink-0 rounded px-1 font-mono text-[9.5px]",
          meta.className,
        )}
      >
        {meta.short}
      </Badge>
      <span className="min-w-0 flex-1">
        <span className="block truncate font-mono text-[10.5px] leading-snug">
          {file.path}
        </span>
        {file.previousPath ? (
          <span className="block truncate font-mono text-[9.5px] text-muted-foreground">
            ← {file.previousPath}
          </span>
        ) : null}
      </span>
      <span className="mt-px flex shrink-0 items-center gap-1 whitespace-nowrap font-mono text-[9.5px] tabular">
        {delta.additions !== null ? (
          <span className="text-success">+{delta.additions}</span>
        ) : null}
        {delta.deletions !== null ? (
          <span className="text-danger">−{delta.deletions}</span>
        ) : null}
      </span>
    </button>
  );
}

function CompareFileRow({
  file,
  selected,
  onSelect,
}: {
  file: DiffFileSummary;
  selected: boolean;
  onSelect: () => void;
}) {
  const delta = visibleLineDelta(file.additions, file.deletions);

  return (
    <button
      type="button"
      onClick={onSelect}
      aria-pressed={selected}
      title={file.path}
      className={cn(
        "flex w-full min-w-0 items-start gap-2 border-l-2 px-2.5 py-1.5 text-left transition-colors",
        selected
          ? "border-primary bg-accent/70"
          : "border-transparent hover:bg-accent/40",
      )}
    >
      <FileCode2Icon
        aria-hidden
        className="mt-0.5 size-3.5 shrink-0 text-info/80"
      />
      <span className="min-w-0 flex-1">
        <span className="block min-w-0 truncate font-mono text-[10.5px] leading-snug">
          {file.path}
        </span>
      </span>
      <span className="mt-px flex shrink-0 items-center gap-1 whitespace-nowrap font-mono text-[9.5px] tabular">
        {file.binary ? (
          <span className="text-warning">binary</span>
        ) : (
          <>
            {delta.additions !== null ? (
              <span className="text-success">+{delta.additions}</span>
            ) : null}
            {delta.deletions !== null ? (
              <span className="text-danger">−{delta.deletions}</span>
            ) : null}
          </>
        )}
      </span>
    </button>
  );
}

export function ChangeList({
  files,
  mode,
  selectedPath,
  onSelect,
  compareRef,
  compareFiles = [],
  compareLoading = false,
  compareError = null,
  compareTruncated = false,
  onRetryCompare,
}: ChangeListProps) {
  const compareMode = mode === "compare";
  const activeCount = compareMode ? compareFiles.length : files.length;
  const noReference = compareMode && compareRef === null;
  const showLoadingCount =
    compareMode && compareLoading && compareFiles.length === 0;
  // A failed comparison or a truncated output with no usable file has no count to report.
  // Never present either as "0 files" or as an empty branch.
  const countUnavailable =
    compareMode &&
    !noReference &&
    !showLoadingCount &&
    (compareError !== null ||
      (compareTruncated && compareFiles.length === 0));
  const showEmptyBranch =
    compareMode &&
    !noReference &&
    !compareLoading &&
    !compareError &&
    !compareTruncated &&
    compareFiles.length === 0;

  return (
    <div className="flex min-h-0 flex-col">
      <div className="flex items-center justify-between border-b border-border/60 px-3 py-1.5">
        <span className="font-mono text-[10px] tracking-[0.14em] text-muted-foreground uppercase">
          Files
        </span>
        <span className="min-w-16 text-right font-mono text-[10px] text-muted-foreground tabular">
          {noReference || countUnavailable
            ? "—"
            : showLoadingCount
              ? "…"
              : `${pluralize(activeCount, "file")}${compareMode && compareTruncated ? " (partial)" : ""}`}
        </span>
      </div>
      {compareMode && compareTruncated ? (
        <p className="border-b border-warning/20 bg-warning/5 px-3 py-1.5 text-[10px] text-warning">
          Partial list: branch diff truncated.
        </p>
      ) : null}
      <ScrollArea className="min-h-0 min-w-0 flex-1 [&>[data-radix-scroll-area-viewport]>div]:block! [&>[data-radix-scroll-area-viewport]>div]:w-full! [&>[data-radix-scroll-area-viewport]>div]:min-w-0! [&>[data-radix-scroll-area-viewport]>div]:pr-3!">
        <div className="flex min-w-0 flex-col">
          {compareMode ? (
            <button
              type="button"
              onClick={() => onSelect(null)}
              aria-pressed={selectedPath === null}
              title={
                compareRef
                  ? `Local changes since the merge base with ${compareRef}`
                  : "No ref selected"
              }
              className={cn(
                "flex w-full items-center gap-2 border-l-2 px-2.5 py-2 text-left transition-colors",
                selectedPath === null
                  ? "border-primary bg-accent/70"
                  : "border-transparent hover:bg-accent/40",
              )}
            >
              <NetworkIcon
                aria-hidden
                className="size-3.5 shrink-0 text-info"
              />
              <span className="min-w-0 flex-1">
                <span className="block text-[11px] font-medium">
                  Branch changes
                </span>
                <span
                  className="block truncate font-mono text-[10px] text-muted-foreground"
                  title={compareRef ?? undefined}
                >
                  {compareRef
                    ? `${compareRef} → HEAD`
                    : "No ref selected"}
                </span>
              </span>
            </button>
          ) : null}

          {compareMode && compareLoading && compareFiles.length === 0 ? (
            <div className="flex flex-col gap-2 px-3 py-3">
              {Array.from({ length: 4 }).map((_, index) => (
                <Skeleton key={index} className="h-4 w-full" />
              ))}
            </div>
          ) : null}

          {compareMode && compareError ? (
            <div className="flex flex-col items-center gap-2 px-3 py-4 text-center">
              <p className="text-[11px] text-danger">{compareError}</p>
              {onRetryCompare ? (
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  onClick={onRetryCompare}
                >
                  <RefreshCwIcon data-icon="inline-start" />
                  Retry
                </Button>
              ) : null}
            </div>
          ) : null}

          {!compareMode && files.length === 0 ? (
            <p className="px-3 py-6 text-center text-[11px] text-muted-foreground">
              No files in this state.
            </p>
          ) : null}

          {compareMode &&
          compareTruncated &&
          !compareLoading &&
          !compareError &&
          compareFiles.length === 0 ? (
            <p className="px-3 py-6 text-center text-[11px] text-warning">
              Diff truncated: no usable files. A &quot;no changes&quot; result
              cannot be confirmed.
            </p>
          ) : null}

          {showEmptyBranch ? (
            <p className="px-3 py-6 text-center text-[11px] text-muted-foreground">
              No changed files in the branch.
            </p>
          ) : null}

          {compareMode
            ? compareFiles.map((file) => (
                <CompareFileRow
                  key={file.path}
                  file={file}
                  selected={file.path === selectedPath}
                  onSelect={() => onSelect(file.path)}
                />
              ))
            : files.map((file) => (
                <FileRow
                  key={`${file.status}-${file.path}`}
                  file={file}
                  selected={file.path === selectedPath}
                  onSelect={() => onSelect(file.path)}
                />
              ))}
        </div>
      </ScrollArea>
    </div>
  );
}
