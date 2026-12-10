import { useCallback, useEffect, useState } from "react";
import {
  AlertCircleIcon,
  CheckIcon,
  Columns2Icon,
  CopyIcon,
  FileCode2Icon,
  GitCommitHorizontalIcon,
  Rows3Icon,
  XIcon,
} from "lucide-react";

import { DiffViewer } from "@/components/diff-viewer";
import { FileGlyph } from "@/components/file-icon";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { copyText } from "@/lib/clipboard";
import type { CommitRefBadge } from "@/lib/commit-graph";
import type {
  CommitDetail,
  CommitFileChange,
  DiffResult,
} from "@/lib/contracts";
import type { DiffView } from "@/lib/diff";
import {
  formatActivityAge,
  formatExactDateTime,
  pluralize,
} from "@/lib/format";
import {
  errorMessage,
  getCommitDetail,
  getCommitFileDiff,
} from "@/lib/tauri-api";
import { cn } from "@/lib/utils";

function statusTone(status: string): string {
  switch (status) {
    case "A":
      return "border-success/40 bg-success/10 text-success";
    case "D":
      return "border-danger/40 bg-danger/10 text-danger";
    case "R":
    case "C":
      return "border-info/40 bg-info/10 text-info";
    default:
      return "border-warning/40 bg-warning/10 text-warning";
  }
}

export function CommitInspector({
  repositoryId,
  hash,
  badges,
  knownHashes,
  now,
  view,
  onViewChange,
  onSelectCommit,
  onClose,
}: {
  repositoryId: string;
  hash: string;
  badges: readonly CommitRefBadge[];
  knownHashes: ReadonlySet<string>;
  now: number;
  view: DiffView;
  onViewChange: (view: DiffView) => void;
  onSelectCommit: (hash: string) => void;
  onClose: () => void;
}) {
  const [detail, setDetail] = useState<CommitDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(true);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [reloadNonce, setReloadNonce] = useState(0);

  const [selectedFile, setSelectedFile] = useState<CommitFileChange | null>(
    null,
  );
  const [diff, setDiff] = useState<DiffResult | null>(null);
  const [diffLoading, setDiffLoading] = useState(false);
  const [diffError, setDiffError] = useState<string | null>(null);
  const [diffReloadNonce, setDiffReloadNonce] = useState(0);
  const [copiedSha, setCopiedSha] = useState(false);

  useEffect(() => {
    if (!copiedSha) {
      return;
    }
    const timer = window.setTimeout(() => setCopiedSha(false), 1_200);
    return () => window.clearTimeout(timer);
  }, [copiedSha]);

  // Load commit metadata and touched files when commit hash changes.
  useEffect(() => {
    let cancelled = false;
    setDetail(null);
    setDetailLoading(true);
    setDetailError(null);
    setSelectedFile(null);
    setDiff(null);
    setDiffError(null);

    void getCommitDetail(repositoryId, hash)
      .then((result) => {
        if (cancelled) {
          return;
        }
        setDetail(result);
        setSelectedFile(result.files[0] ?? null);
        setDetailLoading(false);
      })
      .catch((error) => {
        if (cancelled) {
          return;
        }
        setDetailError(errorMessage(error));
        setDetailLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [repositoryId, hash, reloadNonce]);

  // Load per-file diff on demand when a file is selected.
  useEffect(() => {
    if (!selectedFile) {
      setDiff(null);
      setDiffLoading(false);
      setDiffError(null);
      return;
    }
    let cancelled = false;
    setDiffLoading(true);
    setDiffError(null);

    void getCommitFileDiff({
      id: repositoryId,
      hash,
      filePath: selectedFile.path,
      previousPath: selectedFile.previousPath ?? null,
    })
      .then((result) => {
        if (cancelled) {
          return;
        }
        setDiff(result);
        setDiffLoading(false);
      })
      .catch((error) => {
        if (cancelled) {
          return;
        }
        setDiffError(errorMessage(error));
        setDiffLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [repositoryId, hash, selectedFile, diffReloadNonce]);

  const handleCopySha = useCallback(() => {
    void copyText(hash).then((ok) => {
      if (ok) {
        setCopiedSha(true);
      }
    });
  }, [hash]);

  return (
    <section
      aria-label="Commit inspector"
      className="flex h-[46%] min-h-[210px] shrink-0 flex-col border-t border-border/80 bg-card/40"
    >
      {/* Inspector header */}
      <header className="flex shrink-0 items-center gap-2 border-b border-border/60 bg-muted/25 px-3 py-1.5">
        <GitCommitHorizontalIcon
          aria-hidden
          className="size-3.5 shrink-0 text-muted-foreground"
        />
        <Tooltip>
          <TooltipTrigger asChild>
            <button
              type="button"
              onClick={handleCopySha}
              className="inline-flex h-5 shrink-0 items-center gap-1 rounded border border-border/60 bg-background/70 px-1.5 font-mono text-[10px] text-foreground transition-colors outline-none hover:border-border focus-visible:ring-2 focus-visible:ring-ring/50"
            >
              {copiedSha ? (
                <CheckIcon aria-hidden className="size-2.5 text-success" />
              ) : (
                <CopyIcon
                  aria-hidden
                  className="size-2.5 text-muted-foreground"
                />
              )}
              <span>{detail?.shortHash ?? hash.slice(0, 7)}</span>
            </button>
          </TooltipTrigger>
          <TooltipContent side="top" className="font-mono text-[10.5px]">
            {copiedSha ? "SHA copied" : `Copy ${hash}`}
          </TooltipContent>
        </Tooltip>

        <span className="min-w-0 flex-1 truncate text-[12px] font-medium text-foreground">
          {detail?.subject ?? "Loading commit…"}
        </span>

        {badges.length > 0 ? (
          <div className="hidden items-center gap-1 md:flex">
            {badges.slice(0, 3).map((badge) => (
              <Badge
                key={badge.key}
                variant="outline"
                className={cn(
                  "h-4 rounded px-1.5 font-mono text-[9.5px]",
                  badge.isCurrent
                    ? "border-info/40 bg-info/10 text-info"
                    : badge.isAgentBranch
                      ? "border-agent/40 bg-agent/10 text-agent"
                      : "text-muted-foreground",
                )}
              >
                {badge.syncedRemote
                  ? `${badge.label} · ${badge.syncedRemote}`
                  : badge.label}
              </Badge>
            ))}
          </div>
        ) : null}

        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label="Close commit inspector"
              onClick={onClose}
              className="size-6 shrink-0 text-muted-foreground hover:text-foreground"
            >
              <XIcon className="size-3.5" />
            </Button>
          </TooltipTrigger>
          <TooltipContent side="left" className="text-[11px]">
            Close inspector (Esc)
          </TooltipContent>
        </Tooltip>
      </header>

      {/* Inspector body */}
      {detailLoading ? (
        <div className="flex flex-1 flex-col gap-2 p-3">
          <Skeleton className="h-4 w-2/3" />
          <Skeleton className="h-3.5 w-1/3" />
          <Skeleton className="mt-2 h-24 w-full" />
        </div>
      ) : detailError ? (
        <div className="p-3">
          <Alert variant="destructive" className="py-2">
            <AlertCircleIcon />
            <AlertTitle>Could not inspect commit</AlertTitle>
            <AlertDescription className="flex items-center justify-between gap-2">
              <span>{detailError}</span>
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => setReloadNonce((n) => n + 1)}
              >
                Retry
              </Button>
            </AlertDescription>
          </Alert>
        </div>
      ) : detail ? (
        <div className="flex min-h-0 flex-1 flex-col sm:flex-row">
          {/* Left column: metadata + touched files */}
          <div className="scroll-thin flex max-h-[45%] min-h-0 w-full shrink-0 flex-col overflow-y-auto border-b border-border/60 sm:max-h-none sm:w-[290px] sm:border-r sm:border-b-0 md:w-[330px]">
            <div className="flex flex-col gap-1.5 border-b border-border/50 px-3 py-2 text-[11px]">
              {detail.body ? (
                <p className="max-h-24 overflow-y-auto rounded border border-border/40 bg-muted/20 px-2 py-1.5 font-sans text-[11px] leading-relaxed whitespace-pre-wrap text-foreground/90">
                  {detail.body}
                </p>
              ) : null}

              <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[10.5px] text-muted-foreground">
                <span className="truncate font-medium text-foreground/90">
                  {detail.author}
                </span>
                {detail.authorEmail ? (
                  <span className="truncate font-mono text-[9.5px] opacity-75">
                    &lt;{detail.authorEmail}&gt;
                  </span>
                ) : null}
                <Tooltip>
                  <TooltipTrigger asChild>
                    <span className="ml-auto shrink-0 font-mono text-[10px] tabular">
                      {formatActivityAge(detail.authoredAt, now)}
                    </span>
                  </TooltipTrigger>
                  <TooltipContent side="bottom" className="text-[11px]">
                    Authored {formatExactDateTime(detail.authoredAt)}
                  </TooltipContent>
                </Tooltip>
              </div>

              {detail.parents.length > 0 ? (
                <div className="flex flex-wrap items-center gap-1 text-[10px] text-muted-foreground">
                  <span className="font-mono text-[9.5px] uppercase opacity-70">
                    {detail.parents.length > 1 ? "Parents" : "Parent"}
                  </span>
                  {detail.parents.map((parentHash, idx) => (
                    <button
                      key={parentHash}
                      type="button"
                      onClick={() => onSelectCommit(parentHash)}
                      title={
                        knownHashes.has(parentHash)
                          ? `Jump to parent ${parentHash.slice(0, 7)}`
                          : `Inspect parent ${parentHash.slice(0, 7)}`
                      }
                      className="rounded border border-border/60 bg-muted/30 px-1.5 py-0.5 font-mono text-[9.5px] text-foreground/85 transition-colors hover:border-border hover:bg-accent/60"
                    >
                      {detail.parents.length > 1 ? `p${idx + 1}: ` : ""}
                      {parentHash.slice(0, 7)}
                    </button>
                  ))}
                </div>
              ) : (
                <span className="font-mono text-[9.5px] text-muted-foreground/75">
                  Root commit
                </span>
              )}
            </div>

            {/* File list header */}
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-border/40 bg-muted/15 px-3 py-1">
              <span className="font-mono text-[9.5px] tracking-[0.12em] text-muted-foreground uppercase">
                {pluralize(detail.files.length, "file")}
                {detail.filesTruncated ? "+" : ""}
                {detail.parents.length > 1 ? " · first-parent" : ""}
              </span>
              <span className="font-mono text-[10px] tabular">
                <span className="text-success">+{detail.totalAdditions}</span>{" "}
                <span className="text-danger">−{detail.totalDeletions}</span>
              </span>
            </div>

            {/* Files */}
            {detail.files.length === 0 ? (
              <p className="px-3 py-4 text-[11px] text-muted-foreground">
                No file changes recorded for this commit.
              </p>
            ) : (
              <ul className="m-0 list-none p-0">
                {detail.files.map((file) => {
                  const active = selectedFile?.path === file.path;
                  return (
                    <li key={file.path}>
                      <button
                        type="button"
                        onClick={() => setSelectedFile(file)}
                        className={cn(
                          "flex w-full min-w-0 items-center gap-1.5 border-b border-border/30 px-2.5 py-1 text-left text-[11px] transition-colors outline-none focus-visible:bg-accent/50",
                          active
                            ? "bg-accent/70 text-foreground"
                            : "hover:bg-accent/35",
                        )}
                      >
                        <Badge
                          variant="outline"
                          className={cn(
                            "h-4 w-4 shrink-0 justify-center rounded p-0 font-mono text-[9px]",
                            statusTone(file.status),
                          )}
                        >
                          {file.status}
                        </Badge>
                        <FileGlyph
                          name={file.path.split("/").pop() ?? file.path}
                          className="size-3.5 shrink-0"
                        />
                        <span
                          className="min-w-0 flex-1 truncate font-mono text-[10.5px]"
                          title={
                            file.previousPath
                              ? `${file.previousPath} → ${file.path}`
                              : file.path
                          }
                        >
                          {file.path}
                        </span>
                        <span className="shrink-0 font-mono text-[9.5px] text-muted-foreground tabular">
                          {file.binary ? (
                            "bin"
                          ) : (
                            <>
                              {file.additions > 0 ? (
                                <span className="text-success">
                                  +{file.additions}
                                </span>
                              ) : null}
                              {file.additions > 0 && file.deletions > 0
                                ? " "
                                : null}
                              {file.deletions > 0 ? (
                                <span className="text-danger">
                                  −{file.deletions}
                                </span>
                              ) : null}
                            </>
                          )}
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>

          {/* Right column: read-only file diff */}
          <div className="flex min-h-0 min-w-0 flex-1 flex-col">
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-border/50 bg-muted/15 px-3 py-1">
              <div className="flex min-w-0 items-center gap-1.5">
                <FileCode2Icon
                  aria-hidden
                  className="size-3 shrink-0 text-muted-foreground"
                />
                <span className="truncate font-mono text-[10.5px] text-foreground/90">
                  {selectedFile
                    ? selectedFile.previousPath
                      ? `${selectedFile.previousPath} → ${selectedFile.path}`
                      : selectedFile.path
                    : "Select a file to inspect patch"}
                </span>
              </div>
              <ToggleGroup
                type="single"
                value={view}
                onValueChange={(next) => {
                  if (next === "unified" || next === "split") {
                    onViewChange(next);
                  }
                }}
                className="h-5 rounded-md border border-border/60 bg-muted/25 p-0.5"
                rovingFocus={false}
              >
                <ToggleGroupItem
                  value="unified"
                  aria-label="Unified view"
                  title="Unified view"
                  className="h-full rounded-sm px-1 text-muted-foreground data-[state=on]:bg-accent data-[state=on]:text-foreground"
                >
                  <Rows3Icon className="size-2.5" />
                </ToggleGroupItem>
                <ToggleGroupItem
                  value="split"
                  aria-label="Side-by-side view"
                  title="Side-by-side view"
                  className="h-full rounded-sm px-1 text-muted-foreground data-[state=on]:bg-accent data-[state=on]:text-foreground"
                >
                  <Columns2Icon className="size-2.5" />
                </ToggleGroupItem>
              </ToggleGroup>
            </div>

            <div className="flex min-h-0 flex-1 flex-col">
              {selectedFile ? (
                <DiffViewer
                  diff={diff}
                  loading={diffLoading}
                  error={diffError}
                  view={view}
                  showFileHeaders={false}
                  onRetry={() => setDiffReloadNonce((n) => n + 1)}
                />
              ) : (
                <div className="m-auto text-[11px] text-muted-foreground">
                  No file selected
                </div>
              )}
            </div>
          </div>
        </div>
      ) : null}
    </section>
  );
}
