import { memo, useMemo } from "react";
import {
  AlertCircleIcon,
  FileWarningIcon,
  RefreshCwIcon,
  TriangleAlertIcon,
} from "lucide-react";

import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import type { DiffResult } from "@/lib/contracts";
import {
  parsePatch,
  splitHunk,
  type DiffHunk,
  type DiffLine,
  type DiffView,
  type ParsedDiffFile,
  type SplitRow as SplitRowData,
} from "@/lib/diff";
import { cn } from "@/lib/utils";

function numberCell(value: number | null) {
  return value === null ? "" : String(value);
}

function signFor(kind: DiffLine["kind"]): string {
  if (kind === "addition") {
    return "+";
  }
  if (kind === "deletion") {
    return "−";
  }
  return "";
}

function lineTone(kind: DiffLine["kind"]): string {
  if (kind === "addition") {
    return "bg-success/10";
  }
  if (kind === "deletion") {
    return "bg-danger/10";
  }
  return "";
}

function signTone(kind: DiffLine["kind"]): string {
  if (kind === "addition") {
    return "text-success";
  }
  if (kind === "deletion") {
    return "text-danger";
  }
  return "text-muted-foreground/50";
}

function HunkHeaderRow({ hunk }: { hunk: DiffHunk }) {
  return (
    <tr className="border-y border-border/60 bg-muted/40">
      <td
        colSpan={4}
        className="px-3 py-1 font-mono text-[10.5px] whitespace-pre text-muted-foreground"
      >
        {hunk.header}
        {hunk.section ? (
          <span className="ml-2 text-foreground/70">{hunk.section}</span>
        ) : null}
      </td>
    </tr>
  );
}

function UnifiedLineRow({ line }: { line: DiffLine }) {
  if (line.kind === "meta") {
    return (
      <tr>
        <td
          colSpan={4}
          className="bg-muted/20 px-3 py-0.5 font-mono text-[10.5px] whitespace-pre text-muted-foreground italic"
        >
          {line.text}
        </td>
      </tr>
    );
  }

  return (
    <tr className={cn("group/line", lineTone(line.kind))}>
      <td className="w-14 px-2 text-right font-mono text-[10.5px] text-muted-foreground/60 tabular select-none">
        {numberCell(line.oldLine)}
      </td>
      <td className="w-14 px-2 text-right font-mono text-[10.5px] text-muted-foreground/60 tabular select-none">
        {numberCell(line.newLine)}
      </td>
      <td
        aria-hidden
        className={cn(
          "w-4 text-center font-mono text-[11px] select-none",
          signTone(line.kind),
        )}
      >
        {signFor(line.kind)}
      </td>
      <td className="pr-4 font-mono text-[11.5px] leading-5 whitespace-pre">
        {line.text}
      </td>
    </tr>
  );
}

function FileNotice({ file }: { file: ParsedDiffFile }) {
  const details = file.headerLines.filter(
    (line) =>
      !line.startsWith("--- ") &&
      !line.startsWith("+++ ") &&
      !line.startsWith("Binary files ") &&
      line !== "GIT binary patch",
  );

  return (
    <div className="border-b border-border/60 px-3 py-2 last:border-b-0">
      <p className="text-[10.5px] text-muted-foreground">
        {file.binary
          ? "Binary file — content not shown."
          : "No content changes (rename, mode, or metadata)."}
      </p>
      {details.length > 0 ? (
        <pre className="mt-1 font-mono text-[10px] whitespace-pre-wrap text-muted-foreground/80">
          {details.join("\n")}
        </pre>
      ) : null}
    </div>
  );
}

function UnifiedFile({ file }: { file: ParsedDiffFile }) {
  if (file.binary || file.hunks.length === 0) {
    return <FileNotice file={file} />;
  }

  return (
    <div className="border-b border-border/60 last:border-b-0">
      {file.hunks.map((hunk, hunkIndex) => (
        <table
          key={`${file.path ?? "file"}-${hunk.oldStart}-${hunkIndex}`}
          className="w-max min-w-full border-collapse font-mono"
          aria-label={`${file.path ?? "file"} ${hunk.header}`}
        >
          <colgroup>
            <col className="w-14" />
            <col className="w-14" />
            <col className="w-4" />
            <col />
          </colgroup>
          <tbody>
            <HunkHeaderRow hunk={hunk} />
            {hunk.lines.map((line, lineIndex) => (
              <UnifiedLineRow
                key={`${hunkIndex}-${lineIndex}`}
                line={line}
              />
            ))}
          </tbody>
        </table>
      ))}
    </div>
  );
}

function SplitHalf({
  line,
  side,
}: {
  line: DiffLine | null;
  side: "old" | "new";
}) {
  const number = side === "old" ? (line?.oldLine ?? null) : (line?.newLine ?? null);
  const sign = line ? signFor(line.kind) : "";
  const applicable =
    line !== null &&
    (side === "old" ? line.kind !== "addition" : line.kind !== "deletion");

  return (
    <>
      <td className="w-12 pr-2 text-right font-mono text-[10.5px] text-muted-foreground/60 tabular select-none">
        {applicable ? numberCell(number) : ""}
      </td>
      <td
        aria-hidden
        className={cn(
          "w-4 text-center font-mono text-[11px] select-none",
          line ? signTone(line.kind) : undefined,
        )}
      >
        {applicable ? sign : ""}
      </td>
      <td
        className={cn(
          "border-r border-border/40 py-0 font-mono text-[11.5px] leading-5 whitespace-pre last:border-r-0",
          line && applicable ? lineTone(line.kind) : "bg-muted/10",
        )}
      >
        {line ? line.text : ""}
      </td>
    </>
  );
}

function SplitLineRow({ row }: { row: SplitRowData }) {
  if (row.kind === "meta") {
    return (
      <tr>
        <td
          colSpan={6}
          className="bg-muted/20 px-3 py-0.5 font-mono text-[10.5px] whitespace-pre text-muted-foreground italic"
        >
          {row.line.text}
        </td>
      </tr>
    );
  }

  return (
    <tr>
      <SplitHalf line={row.left} side="old" />
      <SplitHalf line={row.right} side="new" />
    </tr>
  );
}

function SplitHunkTable({
  hunk,
  file,
}: {
  hunk: DiffHunk;
  file: ParsedDiffFile;
}) {
  const rows = splitHunk(hunk);

  return (
    <table
      className="w-max min-w-full border-collapse font-mono"
      aria-label={`${file.path ?? "file"} ${hunk.header}`}
    >
      <colgroup>
        <col className="w-12" />
        <col className="w-4" />
        <col />
        <col className="w-12" />
        <col className="w-4" />
        <col />
      </colgroup>
      <tbody>
        <tr className="border-y border-border/60 bg-muted/40">
          <td
            colSpan={6}
            className="px-3 py-1 font-mono text-[10.5px] whitespace-pre text-muted-foreground"
          >
            {hunk.header}
          </td>
        </tr>
        {rows.map((row, index) => (
          <SplitLineRow key={index} row={row} />
        ))}
      </tbody>
    </table>
  );
}

function SplitFile({ file }: { file: ParsedDiffFile }) {
  if (file.binary || file.hunks.length === 0) {
    return <FileNotice file={file} />;
  }

  return (
    <div className="border-b border-border/60 last:border-b-0">
      {file.hunks.map((hunk, hunkIndex) => (
        <SplitHunkTable
          key={`${file.path ?? "file"}-${hunk.oldStart}-${hunkIndex}`}
          hunk={hunk}
          file={file}
        />
      ))}
    </div>
  );
}

function FileHeader({ file }: { file: ParsedDiffFile }) {
  return (
    <div className="flex items-center gap-3 border-b border-border/60 bg-card/70 px-3 py-1.5">
      <span className="min-w-0 flex-1 truncate font-mono text-[11px] font-medium">
        {file.path ?? "Unnamed file"}
      </span>
      {file.binary ? (
        <span className="font-mono text-[10px] text-warning">binary</span>
      ) : (
        <span className="shrink-0 font-mono text-[10px] text-muted-foreground tabular">
          <span className="text-success">+{file.additions}</span>{" "}
          <span className="text-danger">−{file.deletions}</span>
        </span>
      )}
    </div>
  );
}

export const DiffViewer = memo(function DiffViewer({
  diff,
  loading,
  error,
  view,
  showFileHeaders,
  onRetry,
}: {
  diff: DiffResult | null;
  loading: boolean;
  error: string | null;
  view: DiffView;
  showFileHeaders?: boolean;
  onRetry: () => void;
}) {
  const files = useMemo(
    () => (diff ? parsePatch(diff.patch) : []),
    [diff],
  );

  if (loading && !diff) {
    return (
      <div
        className="flex flex-col gap-2 p-4"
        role="status"
        aria-label="Loading diff"
      >
        <Skeleton className="h-3 w-1/3" />
        {Array.from({ length: 12 }).map((_, index) => (
          <Skeleton
            key={index}
            className="h-4"
            style={{ width: `${45 + ((index * 13) % 50)}%` }}
          />
        ))}
      </div>
    );
  }

  if (error) {
    return (
      <div className="p-4">
        <Alert variant="destructive">
          <AlertCircleIcon />
          <AlertTitle>Diff unavailable</AlertTitle>
          <AlertDescription className="gap-3">
            <p>{error}</p>
            <Button type="button" size="xs" variant="outline" onClick={onRetry}>
              <RefreshCwIcon data-icon="inline-start" />
              Retry
            </Button>
          </AlertDescription>
        </Alert>
      </div>
    );
  }

  if (!diff) {
    return (
      <Empty className="m-auto max-w-md border-0">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <FileWarningIcon />
          </EmptyMedia>
          <EmptyTitle className="text-sm">No diff loaded</EmptyTitle>
          <EmptyDescription>
            Select a file or a comparison ref.
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  }

  if (files.length === 0 && diff.truncated) {
    return (
      <Empty className="m-auto max-w-md border-0">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <TriangleAlertIcon className="text-warning" />
          </EmptyMedia>
          <EmptyTitle className="text-sm">Diff truncated</EmptyTitle>
          <EmptyDescription>
            Output exceeded the local engine limit before any usable diff line.
            No &quot;no differences&quot; result can be asserted.
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  }

  if (files.length === 0 && diff.binary) {
    return (
      <Empty className="m-auto max-w-md border-0">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <FileWarningIcon />
          </EmptyMedia>
          <EmptyTitle className="text-sm">Binary file</EmptyTitle>
          <EmptyDescription>
            Binary content is not shown. Use a local tool if needed.
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  }

  if (files.length === 0) {
    return (
      <Empty className="m-auto max-w-md border-0">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <FileWarningIcon />
          </EmptyMedia>
          <EmptyTitle className="text-sm">No differences</EmptyTitle>
          <EmptyDescription>
            Git returned an empty patch for this selection.
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  }

  const displayFileHeaders =
    showFileHeaders ??
    (files.length > 1 || files.some((file) => file.hunks.length === 0));

  return (
    <div
      className="flex min-h-0 flex-1 flex-col overflow-auto scroll-thin font-mono"
      role="region"
      aria-label="Diff content"
    >
      {diff.truncated ? (
        <Alert className="m-3 border-warning/40 bg-warning/5">
          <TriangleAlertIcon className="text-warning" />
          <AlertTitle>Diff truncated</AlertTitle>
          <AlertDescription>
            Output exceeds the local engine limit. Only the first lines are
            shown.
          </AlertDescription>
        </Alert>
      ) : null}
      {view === "split" ? (
        <div className="sticky top-0 z-10 grid min-w-max grid-cols-2 border-b border-border/60 bg-background/95 backdrop-blur">
          <span className="px-3 py-1 font-mono text-[9.5px] tracking-[0.14em] text-muted-foreground uppercase">
            Before
          </span>
          <span className="border-l border-border/40 px-3 py-1 font-mono text-[9.5px] tracking-[0.14em] text-muted-foreground uppercase">
            After
          </span>
        </div>
      ) : null}
      <div className="min-w-max">
        {files.map((file, index) => (
          <div key={`${file.path ?? "file"}-${index}`}>
            {displayFileHeaders ? <FileHeader file={file} /> : null}
            {view === "unified" ? (
              <UnifiedFile file={file} />
            ) : (
              <SplitFile file={file} />
            )}
          </div>
        ))}
      </div>
    </div>
  );
});
