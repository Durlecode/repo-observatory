import { memo, useMemo } from "react";
import { Columns2Icon, GitBranchIcon, Rows3Icon } from "lucide-react";

import { ChangeList } from "@/components/change-list";
import { DiffViewer } from "@/components/diff-viewer";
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
import type { DiffMode, DiffResult, FileChange } from "@/lib/contracts";
import { summarizeDiffFiles, type DiffView } from "@/lib/diff";
import { filesForMode } from "@/lib/format";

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
  const activeDiff = branchView ? branchDiff : diff;
  const activeLoading = branchView ? branchLoading : diffLoading;
  const activeError = branchView ? branchError : diffError;
  const noCompareRef = mode === "compare" && compareRef === null;
  const noWorktreeFile = mode !== "compare" && diffPath === null;
  const selectedFile =
    diffPath === null
      ? null
      : (files.find((file) => file.path === diffPath) ?? null);
  const conflictDiff = mode === "unstaged" && selectedFile?.conflicted === true;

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
                  : "font-mono text-[9.5px] text-muted-foreground"
              }
            >
              {conflictDiff
                ? "Conflict: working copy vs. ours (--ours)"
                : mode === "compare" && compareRef
                  ? `${compareRef} → HEAD`
                  : modeDescription(mode, compareRef)}
            </p>
          </div>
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
