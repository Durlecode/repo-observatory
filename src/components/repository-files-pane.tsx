import { memo, useEffect, useMemo, useRef, useState } from "react";
import {
  Columns2Icon,
  GitBranchIcon,
  LayersIcon,
  Rows3Icon,
} from "lucide-react";

import { ChangeList } from "@/components/change-list";
import { DiffViewer } from "@/components/diff-viewer";
import { Badge } from "@/components/ui/badge";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type {
  CarbonDiffResult,
  DiffMode,
  DiffResult,
  FileChange,
} from "@/lib/contracts";
import { summarizeDiffFiles, type DiffView } from "@/lib/diff";
import { filesForMode, pluralize } from "@/lib/format";
import { getCarbonDiff } from "@/lib/tauri-api";
import { cn } from "@/lib/utils";

const MODES: readonly { value: DiffMode; label: string }[] = [
  { value: "unstaged", label: "Unstaged" },
  { value: "staged", label: "Staged" },
  { value: "untracked", label: "Untracked" },
  { value: "compare", label: "Compare" },
];

function isDiffMode(value: string): value is DiffMode {
  return MODES.some((mode) => mode.value === value);
}

function modeDescription(mode: DiffMode, ref: string | null): string {
  switch (mode) {
    case "staged":
      return "Git index contents";
    case "untracked":
      return "Untracked files";
    case "compare":
      return ref
        ? `Local changes since the merge base with ${ref}`
        : "Choose a comparison ref";
    default:
      return "Work in progress, including conflicts";
  }
}

export const RepositoryFilesPane = memo(function RepositoryFilesPane({
  repositoryId,
  detailVersion = 0,
  files,
  refs,
  mode,
  diffPath,
  compareRef,
  branchDiff,
  branchLoading,
  branchError,
  diff,
  diffLoading,
  diffError,
  view,
  onModeChange,
  onSelectFile,
  onCompareRefChange,
  onViewChange,
  onRetry,
}: {
  repositoryId: string;
  detailVersion?: number;
  files: FileChange[];
  refs: readonly string[];
  mode: DiffMode;
  diffPath: string | null;
  compareRef: string | null;
  branchDiff: DiffResult | null;
  branchLoading: boolean;
  branchError: string | null;
  diff: DiffResult | null;
  diffLoading: boolean;
  diffError: string | null;
  view: DiffView;
  onModeChange: (mode: DiffMode) => void;
  onSelectFile: (path: string | null) => void;
  onCompareRefChange: (ref: string) => void;
  onViewChange: (view: DiffView) => void;
  onRetry: () => void;
}) {
  const modeFiles = useMemo(() => filesForMode(files, mode), [files, mode]);
  const modeCounts = useMemo(
    () => ({
      unstaged: filesForMode(files, "unstaged").length,
      staged: filesForMode(files, "staged").length,
      untracked: filesForMode(files, "untracked").length,
      compare: 0,
    }),
    [files],
  );
  const compareFiles = useMemo(
    () => (branchDiff ? summarizeDiffFiles(branchDiff.patch) : []),
    [branchDiff],
  );

  const branchView = mode === "compare" && diffPath === null;
  const noCompareRef = mode === "compare" && compareRef === null;
  const noWorktreeFile = mode !== "compare" && diffPath === null;
  const selectedFile =
    diffPath === null
      ? null
      : (files.find((file) => file.path === diffPath) ?? null);
  const conflictDiff = mode === "unstaged" && selectedFile?.conflicted === true;

  // "Le papier carbone": lazily inspect HEAD -> working tree only when the
  // selected file is simultaneously staged AND unstaged (and not conflicted).
  const isDualStateFile =
    (mode === "unstaged" || mode === "staged") &&
    selectedFile !== null &&
    selectedFile.staged &&
    selectedFile.unstaged &&
    !selectedFile.conflicted;
  const carbonKey = isDualStateFile
    ? `${repositoryId}\0${diffPath}\0${detailVersion}`
    : null;
  const [carbonState, setCarbonState] = useState<{
    key: string;
    result: CarbonDiffResult;
  } | null>(null);
  const [carbonViewKey, setCarbonViewKey] = useState<string | null>(null);
  const carbonReqRef = useRef(0);

  useEffect(() => {
    if (!isDualStateFile || diffPath === null || carbonKey === null) {
      carbonReqRef.current += 1;
      return;
    }
    const reqId = ++carbonReqRef.current;
    let active = true;
    void getCarbonDiff(repositoryId, diffPath)
      .then((result) => {
        if (!active || carbonReqRef.current !== reqId) {
          return;
        }
        setCarbonState({ key: carbonKey, result });
      })
      .catch(() => {
        // Non-fatal: normal staged/unstaged diff stays unaffected.
      });
    return () => {
      active = false;
    };
  }, [carbonKey, diffPath, isDualStateFile, repositoryId]);

  const carbonResult =
    carbonKey !== null && carbonState?.key === carbonKey
      ? carbonState.result
      : null;
  const carbonViewActive =
    isDualStateFile &&
    carbonResult !== null &&
    carbonViewKey === `${repositoryId}\0${diffPath}`;

  const activeDiff = carbonViewActive
    ? carbonResult.netDiff
    : branchView
      ? branchDiff
      : diff;
  const activeLoading = carbonViewActive
    ? false
    : branchView
      ? branchLoading
      : diffLoading;
  const activeError = carbonViewActive
    ? null
    : branchView
      ? branchError
      : diffError;

  return (
    <>
      <div className="flex max-h-[45%] min-h-0 w-full shrink-0 flex-col border-b border-border/70 sm:max-h-none sm:w-[252px] sm:border-r sm:border-b-0 md:w-[300px]">
        <div className="flex shrink-0 flex-col gap-1.5 border-b border-border/60 px-2 py-1.5">
          <ToggleGroup
            type="single"
            value={mode}
            onValueChange={(value) => {
              if (value && isDiffMode(value)) {
                onModeChange(value);
              }
            }}
            aria-label="Diff mode"
            rovingFocus={false}
            className="grid h-6 w-full grid-cols-4 gap-0.5 rounded-md border border-border/60 bg-muted/25 p-0.5"
          >
            {MODES.map((option) => {
              const count = modeCounts[option.value];
              return (
                <ToggleGroupItem
                  key={option.value}
                  value={option.value}
                  title={modeDescription(option.value, compareRef)}
                  className="h-full min-w-0 gap-1 rounded-sm px-1 text-[10px] text-muted-foreground data-[state=on]:bg-background data-[state=on]:text-foreground data-[state=on]:shadow-xs dark:data-[state=on]:bg-accent"
                >
                  <span className="truncate">{option.label}</span>
                  {count > 0 ? (
                    <span className="shrink-0 font-mono text-[9px] opacity-75 tabular">
                      {count}
                    </span>
                  ) : null}
                </ToggleGroupItem>
              );
            })}
          </ToggleGroup>

          {mode === "compare" ? (
            <Select
              value={compareRef ?? undefined}
              onValueChange={onCompareRefChange}
              disabled={refs.length === 0}
            >
              <SelectTrigger
                size="sm"
                className="h-7 w-full text-[11px]"
                aria-label="Comparison ref"
              >
                <SelectValue placeholder="Choose a ref" />
              </SelectTrigger>
              <SelectContent>
                <SelectGroup>
                  {refs.map((ref) => (
                    <SelectItem key={ref} value={ref}>
                      {ref}
                    </SelectItem>
                  ))}
                </SelectGroup>
              </SelectContent>
            </Select>
          ) : null}
        </div>

        <div className="grid min-h-0 min-w-0 flex-1 grid-cols-1 grid-rows-[minmax(0,1fr)]">
          <ChangeList
            files={modeFiles}
            mode={mode}
            selectedPath={diffPath}
            onSelect={onSelectFile}
            compareRef={compareRef}
            compareFiles={compareFiles}
            compareLoading={branchLoading}
            compareError={branchError}
            compareTruncated={branchDiff?.truncated ?? false}
            onRetryCompare={onRetry}
          />
        </div>
      </div>

      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/60 px-3 py-1.5">
          <div className="min-w-0">
            <p className="truncate font-mono text-[10.5px]">
              {mode === "compare"
                ? (diffPath ?? "Branch changes")
                : (diffPath ?? "No file selected")}
            </p>
            <p
              className={
                conflictDiff
                  ? "font-mono text-[9.5px] text-danger"
                  : carbonViewActive
                    ? "font-mono text-[9.5px] text-info"
                    : "font-mono text-[9.5px] text-muted-foreground"
              }
            >
              {conflictDiff
                ? "Conflict: working copy vs. ours (--ours)"
                : carbonViewActive
                  ? carbonResult.fullyCancelled
                    ? "HEAD → working tree: file matches HEAD on disk, while staged edits remain in the index"
                    : carbonResult.cancelledLines > 0
                      ? `HEAD → working tree: net diff (${pluralize(carbonResult.cancelledLines, "staged line")} reversed on disk)`
                      : "HEAD → working tree: combined net diff on disk"
                  : mode === "compare" && compareRef
                    ? `${compareRef} → HEAD`
                    : modeDescription(mode, compareRef)}
            </p>
          </div>
          <div className="flex items-center gap-1.5">
            {isDualStateFile && carbonResult && !carbonResult.indeterminate ? (
              <>
                {carbonResult.fullyCancelled ? (
                  <Tooltip>
                    <TooltipTrigger asChild>
                      <Badge
                        variant="outline"
                        className="h-6 rounded border-warning/45 bg-warning/10 px-1.5 font-mono text-[9.5px] text-warning"
                      >
                        index ≠ disk
                      </Badge>
                    </TooltipTrigger>
                    <TooltipContent
                      side="bottom"
                      className="max-w-72 text-[11px] leading-relaxed"
                    >
                      Staged changes ({carbonResult.stagedAdded > 0 ? `+${carbonResult.stagedAdded}` : ""}{carbonResult.stagedAdded > 0 && carbonResult.stagedRemoved > 0 ? " " : ""}{carbonResult.stagedRemoved > 0 ? `−${carbonResult.stagedRemoved}` : ""}) were fully reverted in the working tree. The file on disk matches HEAD, but the Git index still holds those edits.
                    </TooltipContent>
                  </Tooltip>
                ) : carbonResult.cancelledLines > 0 ? (
                  <Tooltip>
                    <TooltipTrigger asChild>
                      <Badge
                        variant="outline"
                        className="h-6 rounded border-info/35 bg-info/10 px-1.5 font-mono text-[9.5px] text-info tabular"
                      >
                        {pluralize(carbonResult.cancelledLines, "cancelled line")}
                      </Badge>
                    </TooltipTrigger>
                    <TooltipContent
                      side="bottom"
                      className="max-w-72 text-[11px] leading-relaxed"
                    >
                      {pluralize(carbonResult.cancelledLines, "line")} staged in the index{" "}
                      {carbonResult.cancelledLines === 1 ? "was" : "were"} reversed on disk. Toggle{" "}
                      <span className="font-mono">Net vs HEAD</span> to inspect the combined result on disk.
                    </TooltipContent>
                  </Tooltip>
                ) : null}
                <button
                  type="button"
                  onClick={() => {
                    const toggleId = `${repositoryId}\0${diffPath}`;
                    setCarbonViewKey((current) =>
                      current === toggleId ? null : toggleId,
                    );
                  }}
                  aria-pressed={carbonViewActive}
                  title="Project HEAD → working tree directly to spot staged edits reversed on disk"
                  className={cn(
                    "inline-flex h-6 items-center gap-1 rounded-md border px-1.5 font-mono text-[10px] transition-colors",
                    carbonViewActive
                      ? "border-info/45 bg-info/12 text-info"
                      : "border-border/60 bg-muted/25 text-muted-foreground hover:bg-accent/50 hover:text-foreground",
                  )}
                >
                  <LayersIcon aria-hidden className="size-3" />
                  <span>Net vs HEAD</span>
                </button>
              </>
            ) : null}
            <ToggleGroup
              type="single"
              value={view}
              onValueChange={(value) => {
                if (value === "unified" || value === "split") {
                  onViewChange(value);
                }
              }}
              className="h-6 rounded-md border border-border/60 bg-muted/25 p-0.5"
              rovingFocus={false}
            >
              <ToggleGroupItem
                value="unified"
                aria-label="Unified view"
                title="Unified view"
                className="h-full rounded-sm px-1.5 text-muted-foreground data-[state=on]:bg-accent data-[state=on]:text-foreground"
              >
                <Rows3Icon className="size-3" />
              </ToggleGroupItem>
              <ToggleGroupItem
                value="split"
                aria-label="Side-by-side view"
                title="Side-by-side view"
                className="h-full rounded-sm px-1.5 text-muted-foreground data-[state=on]:bg-accent data-[state=on]:text-foreground"
              >
                <Columns2Icon className="size-3" />
              </ToggleGroupItem>
            </ToggleGroup>
          </div>
        </div>

        <div className="flex min-h-0 flex-1 flex-col">
          {noCompareRef ? (
            <Empty className="m-auto max-w-md border-0">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <GitBranchIcon />
                </EmptyMedia>
                <EmptyTitle className="text-sm">No ref selected</EmptyTitle>
                <EmptyDescription>
                  Choose a ref to compare the branch&apos;s local changes.
                </EmptyDescription>
              </EmptyHeader>
            </Empty>
          ) : noWorktreeFile ? (
            <Empty className="m-auto max-w-md border-0">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <GitBranchIcon />
                </EmptyMedia>
                <EmptyTitle className="text-sm">No file selected</EmptyTitle>
                <EmptyDescription>
                  {modeFiles.length === 0
                    ? "No files in this state."
                    : "Select a file from the list."}
                </EmptyDescription>
              </EmptyHeader>
            </Empty>
          ) : carbonViewActive && carbonResult.fullyCancelled ? (
            <Empty className="m-auto max-w-md border-0">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <LayersIcon />
                </EmptyMedia>
                <EmptyTitle className="text-sm">
                  Working file matches HEAD
                </EmptyTitle>
                <EmptyDescription>
                  All staged edits ({carbonResult.stagedAdded > 0 ? `+${carbonResult.stagedAdded}` : ""}{carbonResult.stagedAdded > 0 && carbonResult.stagedRemoved > 0 ? " " : ""}{carbonResult.stagedRemoved > 0 ? `−${carbonResult.stagedRemoved}` : ""}) were reversed on disk, leaving zero net diff against HEAD while the Git index still contains staged changes.
                </EmptyDescription>
              </EmptyHeader>
            </Empty>
          ) : (
            <DiffViewer
              diff={activeDiff}
              loading={activeLoading}
              error={activeError}
              view={view}
              showFileHeaders={branchView}
              onRetry={onRetry}
            />
          )}
        </div>
      </div>
    </>
  );
});
