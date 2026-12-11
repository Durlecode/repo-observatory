import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircleIcon,
  BinaryIcon,
  CheckIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  Code2Icon,
  CopyIcon,
  EyeIcon,
  FolderOpenIcon,
  FolderTreeIcon,
  LockIcon,
  Minimize2Icon,
  RefreshCwIcon,
  SearchIcon,
  XIcon,
} from "lucide-react";

import { FileGlyph, FileTreeIcon } from "@/components/file-icon";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Spinner } from "@/components/ui/spinner";
import { copyText } from "@/lib/clipboard";
import type {
  DirectoryListing,
  FileChange,
  FilePreview,
  TreeEntry,
} from "@/lib/contracts";
import { fileStatusMeta, pluralize } from "@/lib/format";
import { isSameDirectoryListing, isSameFilePreview } from "@/lib/live-refresh";
import { FILE_MANAGER_LABEL } from "@/lib/platform";
import { detectSyntaxLanguage, highlightCodeLines } from "@/lib/syntax";
import {
  errorMessage,
  listRepositoryDirectory,
  readRepositoryFile,
} from "@/lib/tauri-api";
import {
  buildChangedStatusIndex,
  canOpenSelectedTreeFile,
  filterTreeEntries,
  findLoadedTreeEntry,
  formatByteSize,
  joinNativeRepoPath,
  splitPreviewLines,
  type ChangedStatusIndex,
} from "@/lib/tree";
import { cn } from "@/lib/utils";

function TreeRows({
  dirPath,
  depth,
  listings,
  expandedDirs,
  loadingDirs,
  dirErrors,
  selectedPath,
  filterQuery,
  changedIndex,
  onToggleDir,
  onSelectFile,
}: {
  dirPath: string;
  depth: number;
  listings: Readonly<Record<string, DirectoryListing>>;
  expandedDirs: ReadonlySet<string>;
  loadingDirs: ReadonlySet<string>;
  dirErrors: Readonly<Record<string, string>>;
  selectedPath: string | null;
  filterQuery: string;
  changedIndex: ChangedStatusIndex;
  onToggleDir: (path: string) => void;
  onSelectFile: (entry: TreeEntry) => void;
}) {
  const listing = listings[dirPath];
  if (!listing) {
    return null;
  }

  const visibleEntries = filterTreeEntries(
    listing.entries,
    filterQuery,
    listings,
  );

  if (visibleEntries.length === 0 && depth === 0) {
    return (
      <p className="px-3 py-6 text-center text-[11px] text-muted-foreground">
        {filterQuery.trim()
          ? "No loaded files match this filter."
          : "This directory is empty."}
      </p>
    );
  }

  return (
    <ul className="m-0 list-none p-0">
      {visibleEntries.map((entry) => {
        const isDir = entry.kind === "dir";
        const isSymlink = entry.kind === "symlink";
        const isExpanded = isDir && expandedDirs.has(entry.path);
        const isLoading = isDir && loadingDirs.has(entry.path);
        const dirError = isDir ? dirErrors[entry.path] : undefined;
        const isSelected = !isDir && selectedPath === entry.path;
        const change = !isDir ? changedIndex.byPath.get(entry.path) : undefined;
        const statusMeta = change ? fileStatusMeta(change.status) : null;
        const hasDirtyChildren = isDir && changedIndex.dirtyDirs.has(entry.path);

        return (
          <li key={entry.path}>
            <button
              type="button"
              disabled={isSymlink}
              aria-expanded={isDir ? isExpanded : undefined}
              aria-current={isSelected ? "true" : undefined}
              title={
                isSymlink
                  ? `${entry.path} (symlink — not followed)`
                  : entry.sizeBytes !== undefined
                    ? `${entry.path} · ${formatByteSize(entry.sizeBytes)}`
                    : entry.path
              }
              onClick={() => {
                if (isDir) {
                  onToggleDir(entry.path);
                } else if (!isSymlink) {
                  onSelectFile(entry);
                }
              }}
              style={{ paddingLeft: `${10 + depth * 12}px` }}
              className={cn(
                "flex h-7 w-full min-w-0 items-center gap-1.5 pr-2.5 text-left font-mono text-[11px] transition-colors outline-none focus-visible:ring-1 focus-visible:ring-ring/50",
                isSelected
                  ? "bg-accent text-foreground"
                  : isSymlink
                    ? "cursor-default text-muted-foreground/55"
                    : "text-foreground/85 hover:bg-accent/45",
                entry.dimmed && !isSelected && "opacity-60",
              )}
            >
              {isDir ? (
                isLoading ? (
                  <Spinner className="size-3 shrink-0 text-muted-foreground" />
                ) : isExpanded ? (
                  <ChevronDownIcon
                    aria-hidden
                    className="size-3 shrink-0 text-muted-foreground"
                  />
                ) : (
                  <ChevronRightIcon
                    aria-hidden
                    className="size-3 shrink-0 text-muted-foreground"
                  />
                )
              ) : (
                <span aria-hidden className="w-3 shrink-0" />
              )}

              <FileTreeIcon entry={entry} expanded={isExpanded} />

              <span className="min-w-0 flex-1 truncate">{entry.name}</span>

              {hasDirtyChildren && !isExpanded ? (
                <span
                  aria-label="Contains local changes"
                  className="size-1.5 shrink-0 rounded-full bg-warning/80"
                />
              ) : null}

              {statusMeta ? (
                <span
                  title={statusMeta.label}
                  className={cn(
                    "inline-flex h-4 min-w-4 shrink-0 items-center justify-center rounded border px-1 font-mono text-[9px]",
                    statusMeta.className,
                  )}
                >
                  {statusMeta.short}
                </span>
              ) : null}
            </button>

            {isExpanded && dirError ? (
              <p
                style={{ paddingLeft: `${26 + depth * 12}px` }}
                className="py-1 pr-2 font-mono text-[10px] text-danger"
              >
                {dirError}
              </p>
            ) : null}

            {isExpanded && listings[entry.path] ? (
              <TreeRows
                dirPath={entry.path}
                depth={depth + 1}
                listings={listings}
                expandedDirs={expandedDirs}
                loadingDirs={loadingDirs}
                dirErrors={dirErrors}
                selectedPath={selectedPath}
                filterQuery={filterQuery}
                changedIndex={changedIndex}
                onToggleDir={onToggleDir}
                onSelectFile={onSelectFile}
              />
            ) : null}
          </li>
        );
      })}
      {listing.truncated ? (
        <li
          style={{ paddingLeft: `${26 + depth * 12}px` }}
          className="py-1 pr-2 font-mono text-[9.5px] text-muted-foreground/75"
        >
          Showing first {listing.entries.length} entries
        </li>
      ) : null}
    </ul>
  );
}

const MAX_LIVE_REFRESH_DIRS = 20;
const LIVE_REFRESH_CONCURRENCY = 4;

export const TreeViewer = memo(function TreeViewer({
  repositoryId,
  repositoryPath,
  changedFiles,
  refreshVersion = 0,
  active = true,
  editorLabel,
  onOpenEditor,
  onOpenFinder,
  initialSelectedPath = null,
}: {
  repositoryId: string;
  repositoryPath: string;
  changedFiles: readonly FileChange[];
  refreshVersion?: number;
  active?: boolean;
  editorLabel: string;
  onOpenEditor: (path: string) => void;
  onOpenFinder: (path: string) => void;
  initialSelectedPath?: string | null;
}) {
  const [listings, setListings] = useState<Record<string, DirectoryListing>>(
    {},
  );
  const [loadingDirs, setLoadingDirs] = useState<Set<string>>(() => new Set());
  const [dirErrors, setDirErrors] = useState<Record<string, string>>({});
  const [expandedDirs, setExpandedDirs] = useState<Set<string>>(
    () => new Set(),
  );
  const [filterQuery, setFilterQuery] = useState("");
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [preview, setPreview] = useState<FilePreview | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [revealedPaths, setRevealedPaths] = useState<Set<string>>(
    () => new Set(),
  );
  const [copied, setCopied] = useState<"path" | "content" | null>(null);

  const generationRef = useRef(0);
  const previewRequestRef = useRef(0);
  const expandedDirsRef = useRef<Set<string>>(new Set());
  const selectedPathRef = useRef<string | null>(null);
  const lastRefreshVersionRef = useRef(refreshVersion);
  const pendingRefreshRef = useRef(false);
  const silentRefreshInFlightRef = useRef(false);
  const silentRefreshQueuedRef = useRef(false);
  const silentRefreshRef = useRef<(manual?: boolean) => Promise<void>>(
    async () => {},
  );

  const changedIndex = useMemo(
    () => buildChangedStatusIndex(changedFiles),
    [changedFiles],
  );

  useEffect(() => {
    if (copied === null) {
      return;
    }
    const timer = window.setTimeout(() => setCopied(null), 1_200);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const loadDirectory = useCallback(
    async (repoId: string, dirPath: string, generation: number) => {
      setLoadingDirs((current) => {
        const next = new Set(current);
        next.add(dirPath);
        return next;
      });
      setDirErrors((current) => {
        if (!(dirPath in current)) {
          return current;
        }
        const next = { ...current };
        delete next[dirPath];
        return next;
      });

      try {
        const listing = await listRepositoryDirectory(
          repoId,
          dirPath === "" ? null : dirPath,
        );
        if (generationRef.current !== generation) {
          return;
        }
        setListings((current) => ({ ...current, [dirPath]: listing }));
      } catch (error) {
        if (generationRef.current !== generation) {
          return;
        }
        setDirErrors((current) => ({
          ...current,
          [dirPath]: errorMessage(error),
        }));
      } finally {
        if (generationRef.current === generation) {
          setLoadingDirs((current) => {
            if (!current.has(dirPath)) {
              return current;
            }
            const next = new Set(current);
            next.delete(dirPath);
            return next;
          });
        }
      }
    },
    [],
  );

  const loadFile = useCallback(
    async (repoId: string, filePath: string, generation: number) => {
      const request = previewRequestRef.current + 1;
      previewRequestRef.current = request;
      setPreviewLoading(true);
      setPreviewError(null);
      setPreview(null);

      try {
        const result = await readRepositoryFile(repoId, filePath);
        if (
          generationRef.current !== generation ||
          previewRequestRef.current !== request
        ) {
          return;
        }
        setPreview(result);
      } catch (error) {
        if (
          generationRef.current !== generation ||
          previewRequestRef.current !== request
        ) {
          return;
        }
        setPreviewError(errorMessage(error));
      } finally {
        if (
          generationRef.current === generation &&
          previewRequestRef.current === request
        ) {
          setPreviewLoading(false);
        }
      }
    },
    [],
  );

  useEffect(() => {
    expandedDirsRef.current = expandedDirs;
  }, [expandedDirs]);

  useEffect(() => {
    selectedPathRef.current = selectedPath;
  }, [selectedPath]);

  const resetAndLoadRoot = useCallback(() => {
    const generation = generationRef.current + 1;
    generationRef.current = generation;
    previewRequestRef.current += 1;
    expandedDirsRef.current = new Set();
    selectedPathRef.current = initialSelectedPath;
    pendingRefreshRef.current = false;
    silentRefreshQueuedRef.current = false;
    setListings({});
    setLoadingDirs(new Set());
    setDirErrors({});
    setExpandedDirs(new Set());
    setSelectedPath(initialSelectedPath);
    setPreview(null);
    setPreviewError(null);
    setPreviewLoading(false);
    setRevealedPaths(new Set());
    void loadDirectory(repositoryId, "", generation);
    if (initialSelectedPath) {
      void loadFile(repositoryId, initialSelectedPath, generation);
    }
  }, [initialSelectedPath, loadDirectory, loadFile, repositoryId]);

  /**
   * Non-destructive live refresh: re-reads root, expanded directories, and the
   * currently previewed file in place without collapsing folders, clearing
   * revealed sensitive paths, or resetting scroll position.
   */
  const silentRefresh = useCallback(
    async (manual = false) => {
      if (silentRefreshInFlightRef.current) {
        silentRefreshQueuedRef.current = true;
        return;
      }
      silentRefreshInFlightRef.current = true;
      silentRefreshQueuedRef.current = false;
      if (manual) {
        setRefreshing(true);
      }

      const generation = generationRef.current;
      const dirsToRefresh = [
        "",
        ...Array.from(expandedDirsRef.current).slice(0, MAX_LIVE_REFRESH_DIRS),
      ];
      const fileToRefresh = selectedPathRef.current;

      try {
        const updatedListings: Record<string, DirectoryListing> = {};
        const removedDirs: string[] = [];
        let rootRefreshError: string | null = null;

        for (
          let offset = 0;
          offset < dirsToRefresh.length;
          offset += LIVE_REFRESH_CONCURRENCY
        ) {
          if (generationRef.current !== generation) {
            return;
          }
          const batch = dirsToRefresh.slice(
            offset,
            offset + LIVE_REFRESH_CONCURRENCY,
          );
          await Promise.all(
            batch.map(async (dirPath) => {
              try {
                const listing = await listRepositoryDirectory(
                  repositoryId,
                  dirPath === "" ? null : dirPath,
                );
                updatedListings[dirPath] = listing;
              } catch (error) {
                if (dirPath === "") {
                  rootRefreshError = errorMessage(error);
                } else {
                  removedDirs.push(dirPath);
                }
              }
            }),
          );
        }

        if (generationRef.current !== generation) {
          return;
        }

        if (Object.keys(updatedListings).length > 0 || removedDirs.length > 0) {
          setListings((current) => {
            let changed = false;
            const next = { ...current };
            for (const [dirPath, listing] of Object.entries(updatedListings)) {
              if (!isSameDirectoryListing(current[dirPath], listing)) {
                next[dirPath] = listing;
                changed = true;
              }
            }
            for (const removed of removedDirs) {
              if (removed in next) {
                delete next[removed];
                changed = true;
              }
            }
            return changed ? next : current;
          });
        }

        if (removedDirs.length > 0) {
          setExpandedDirs((current) => {
            let changed = false;
            const next = new Set(current);
            for (const removed of removedDirs) {
              if (next.delete(removed)) {
                changed = true;
              }
            }
            return changed ? next : current;
          });
        }

        if (rootRefreshError !== null) {
          setDirErrors((current) => ({ ...current, "": rootRefreshError! }));
        } else if ("" in updatedListings) {
          setDirErrors((current) => {
            if (!("" in current)) {
              return current;
            }
            const next = { ...current };
            delete next[""];
            return next;
          });
        }

        if (
          fileToRefresh !== null &&
          selectedPathRef.current === fileToRefresh
        ) {
          const request = previewRequestRef.current + 1;
          previewRequestRef.current = request;
          try {
            const result = await readRepositoryFile(
              repositoryId,
              fileToRefresh,
            );
            if (
              generationRef.current !== generation ||
              previewRequestRef.current !== request ||
              selectedPathRef.current !== fileToRefresh
            ) {
              return;
            }
            setPreview((current) =>
              isSameFilePreview(current, result) ? current : result,
            );
            setPreviewError(null);
          } catch (error) {
            if (
              generationRef.current !== generation ||
              previewRequestRef.current !== request ||
              selectedPathRef.current !== fileToRefresh
            ) {
              return;
            }
            setPreviewError(errorMessage(error));
          }
        }
      } finally {
        silentRefreshInFlightRef.current = false;
        if (manual) {
          setRefreshing(false);
        }
        if (
          silentRefreshQueuedRef.current &&
          generationRef.current === generation
        ) {
          silentRefreshQueuedRef.current = false;
          void silentRefreshRef.current(false);
        }
      }
    },
    [repositoryId],
  );

  useEffect(() => {
    silentRefreshRef.current = silentRefresh;
  }, [silentRefresh]);

  useEffect(() => {
    resetAndLoadRoot();
  }, [resetAndLoadRoot]);

  useEffect(() => {
    if (refreshVersion === lastRefreshVersionRef.current) {
      return;
    }
    lastRefreshVersionRef.current = refreshVersion;
    if (!active) {
      pendingRefreshRef.current = true;
      return;
    }
    void silentRefresh(false);
  }, [active, refreshVersion, silentRefresh]);

  useEffect(() => {
    if (active && pendingRefreshRef.current) {
      pendingRefreshRef.current = false;
      void silentRefresh(false);
    }
  }, [active, silentRefresh]);

  const handleManualReload = useCallback(() => {
    void silentRefresh(true);
  }, [silentRefresh]);

  const handleToggleDir = useCallback(
    (dirPath: string) => {
      const willExpand = !expandedDirs.has(dirPath);
      setExpandedDirs((current) => {
        const next = new Set(current);
        if (willExpand) {
          next.add(dirPath);
        } else {
          next.delete(dirPath);
        }
        return next;
      });
      if (willExpand && !(dirPath in listings) && !loadingDirs.has(dirPath)) {
        void loadDirectory(repositoryId, dirPath, generationRef.current);
      }
    },
    [expandedDirs, listings, loadDirectory, loadingDirs, repositoryId],
  );

  const handleSelectFile = useCallback(
    (entry: TreeEntry) => {
      setSelectedPath(entry.path);
      void loadFile(repositoryId, entry.path, generationRef.current);
    },
    [loadFile, repositoryId],
  );

  const handleRetryFile = useCallback(() => {
    if (selectedPath) {
      void loadFile(repositoryId, selectedPath, generationRef.current);
    }
  }, [loadFile, repositoryId, selectedPath]);

  const handleCollapseAll = useCallback(() => {
    setExpandedDirs(new Set());
  }, []);

  const handleRevealSensitive = useCallback((path: string) => {
    setRevealedPaths((current) => {
      const next = new Set(current);
      next.add(path);
      return next;
    });
  }, []);

  const handleCopy = (kind: "path" | "content", value: string) => {
    void copyText(value).then((ok) => {
      if (ok) {
        setCopied(kind);
      }
    });
  };

  const rootLoading = loadingDirs.has("") && !("" in listings);
  const rootError = dirErrors[""];
  const selectedEntry = useMemo(
    () => findLoadedTreeEntry(selectedPath, listings),
    [listings, selectedPath],
  );
  const isSensitiveFile = Boolean(
    preview?.sensitive ?? selectedEntry?.sensitive,
  );
  const isSensitiveVeiled =
    preview !== null &&
    preview.sensitive &&
    !revealedPaths.has(preview.path);
  const canOpenFile = canOpenSelectedTreeFile({
    selectedPath,
    preview,
    previewLoading,
    selectedEntry,
    revealedPaths,
  });
  const previewLines = useMemo(
    () =>
      preview && !preview.binary && !isSensitiveVeiled
        ? splitPreviewLines(preview.content)
        : [],
    [isSensitiveVeiled, preview],
  );
  const highlighted = useMemo(
    () =>
      preview && !preview.binary && !isSensitiveVeiled
        ? highlightCodeLines(preview.path, preview.content)
        : null,
    [isSensitiveVeiled, preview],
  );
  const detectedLanguage = useMemo(
    () => (selectedPath ? detectSyntaxLanguage(selectedPath) : null),
    [selectedPath],
  );
  const highlightedLines =
    highlighted && highlighted.lines.length === previewLines.length
      ? highlighted.lines
      : null;
  const selectedFileName = selectedPath
    ? (selectedPath.split("/").pop() ?? selectedPath)
    : null;
  const selectedNativePath = selectedPath
    ? joinNativeRepoPath(repositoryPath, selectedPath)
    : null;

  return (
    <div className="flex min-h-0 flex-1 flex-col sm:flex-row">
      <div className="flex max-h-[45%] min-h-0 w-full shrink-0 flex-col border-b border-border/70 sm:max-h-none sm:w-[252px] sm:border-r sm:border-b-0 md:w-[300px]">
        <div className="flex shrink-0 items-center gap-1 border-b border-border/60 px-2 py-1.5">
          <div className="relative min-w-0 flex-1">
            <SearchIcon
              aria-hidden
              className="pointer-events-none absolute top-1/2 left-2 size-3 -translate-y-1/2 text-muted-foreground/70"
            />
            <input
              type="text"
              value={filterQuery}
              onChange={(event) => setFilterQuery(event.target.value)}
              placeholder="Filter loaded…"
              aria-label="Filter loaded tree entries"
              className="h-6 w-full rounded border border-border/70 bg-background/80 pr-6 pl-6 font-mono text-[10.5px] text-foreground placeholder:text-muted-foreground/60 outline-none focus:border-ring"
            />
            {filterQuery ? (
              <button
                type="button"
                aria-label="Clear filter"
                onClick={() => setFilterQuery("")}
                className="absolute top-1/2 right-1.5 -translate-y-1/2 rounded p-0.5 text-muted-foreground hover:text-foreground"
              >
                <XIcon aria-hidden className="size-2.5" />
              </button>
            ) : null}
          </div>
          <Button
            type="button"
            variant="ghost"
            size="icon-xs"
            title="Collapse all folders"
            aria-label="Collapse all folders"
            disabled={expandedDirs.size === 0}
            onClick={handleCollapseAll}
            className="size-6 shrink-0 text-muted-foreground hover:text-foreground"
          >
            <Minimize2Icon className="size-3" />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon-xs"
            title="Reload tree"
            aria-label="Reload tree"
            disabled={rootLoading || refreshing}
            onClick={handleManualReload}
            className="size-6 shrink-0 text-muted-foreground hover:text-foreground"
          >
            {rootLoading || refreshing ? (
              <Spinner className="size-3" />
            ) : (
              <RefreshCwIcon className="size-3" />
            )}
          </Button>
        </div>

        <div className="scroll-thin min-h-0 flex-1 overflow-y-auto py-1">
          {rootLoading ? (
            <div className="flex items-center justify-center gap-2 py-8 text-[11px] text-muted-foreground">
              <Spinner className="size-3.5" />
              <span>Loading files…</span>
            </div>
          ) : rootError ? (
            <div className="p-2.5">
              <Alert variant="destructive" className="py-2">
                <AlertCircleIcon />
                <AlertTitle>Tree unavailable</AlertTitle>
                <AlertDescription>{rootError}</AlertDescription>
              </Alert>
            </div>
          ) : (
            <TreeRows
              dirPath=""
              depth={0}
              listings={listings}
              expandedDirs={expandedDirs}
              loadingDirs={loadingDirs}
              dirErrors={dirErrors}
              selectedPath={selectedPath}
              filterQuery={filterQuery}
              changedIndex={changedIndex}
              onToggleDir={handleToggleDir}
              onSelectFile={handleSelectFile}
            />
          )}
        </div>
      </div>

      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/60 px-3 py-1.5">
          <div className="min-w-0">
            <div className="flex min-w-0 items-center gap-1.5">
              {selectedFileName ? (
                isSensitiveFile ? (
                  <LockIcon
                    aria-hidden
                    className="size-3.5 shrink-0 text-warning/80"
                  />
                ) : (
                  <FileGlyph name={selectedFileName} />
                )
              ) : null}
              <p
                className="truncate font-mono text-[10.5px]"
                title={selectedPath ?? undefined}
              >
                {selectedPath ?? "No file selected"}
              </p>
            </div>
            <p className="font-mono text-[9.5px] text-muted-foreground tabular">
              {preview ? (
                <>
                  {formatByteSize(preview.sizeBytes)}
                  {preview.binary
                    ? " · binary"
                    : isSensitiveVeiled
                      ? " · sensitive (veiled)"
                      : ` · ${pluralize(previewLines.length, "line")}`}
                  {!preview.binary && !isSensitiveVeiled && detectedLanguage
                    ? ` · ${detectedLanguage.label}`
                    : ""}
                  {preview.truncated ? " · truncated at 256 KB" : ""}
                </>
              ) : (
                "Read-only project tree · lazy local preview"
              )}
            </p>
          </div>

          {selectedPath && selectedNativePath ? (
            <div className="flex shrink-0 items-center gap-1">
              <Button
                type="button"
                size="xs"
                variant="ghost"
                onClick={() => handleCopy("path", selectedPath)}
              >
                {copied === "path" ? (
                  <CheckIcon className="text-success" data-icon="inline-start" />
                ) : (
                  <CopyIcon data-icon="inline-start" />
                )}
                {copied === "path" ? "Copied" : "Path"}
              </Button>
              {preview && !preview.binary && !isSensitiveVeiled ? (
                <Button
                  type="button"
                  size="xs"
                  variant="ghost"
                  onClick={() => handleCopy("content", preview.content)}
                >
                  {copied === "content" ? (
                    <CheckIcon
                      className="text-success"
                      data-icon="inline-start"
                    />
                  ) : (
                    <CopyIcon data-icon="inline-start" />
                  )}
                  {copied === "content" ? "Copied" : "Content"}
                </Button>
              ) : null}
              {canOpenFile ? (
                <>
                  <Button
                    type="button"
                    size="xs"
                    variant="outline"
                    onClick={() => onOpenEditor(selectedNativePath)}
                    title={`Open file in ${editorLabel}`}
                  >
                    <Code2Icon data-icon="inline-start" />
                    {editorLabel}
                  </Button>
                  <Button
                    type="button"
                    size="xs"
                    variant="outline"
                    onClick={() => onOpenFinder(selectedNativePath)}
                    title={`Reveal in ${FILE_MANAGER_LABEL}`}
                  >
                    <FolderOpenIcon data-icon="inline-start" />
                    {FILE_MANAGER_LABEL}
                  </Button>
                </>
              ) : null}
            </div>
          ) : null}
        </div>

        <div className="scroll-thin min-h-0 flex-1 overflow-auto">
          {selectedPath === null ? (
            <div className="flex min-h-full items-center justify-center p-6">
              <Empty className="max-w-md border-0">
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <FolderTreeIcon />
                  </EmptyMedia>
                  <EmptyTitle className="text-sm">Project tree</EmptyTitle>
                  <EmptyDescription>
                    Browse folders lazily and click any file for a bounded
                    read-only preview without leaving Repo Observatory.
                  </EmptyDescription>
                </EmptyHeader>
              </Empty>
            </div>
          ) : previewLoading ? (
            <div className="flex min-h-full items-center justify-center gap-2 p-6 text-xs text-muted-foreground">
              <Spinner className="size-4" />
              <span>Reading file…</span>
            </div>
          ) : previewError ? (
            <div className="flex min-h-full flex-col items-center justify-center gap-3 p-6 text-center">
              <p className="text-sm font-medium">Preview unavailable</p>
              <p className="max-w-md text-[11.5px] text-muted-foreground">
                {previewError}
              </p>
              <Button
                type="button"
                size="xs"
                variant="outline"
                onClick={handleRetryFile}
              >
                <RefreshCwIcon data-icon="inline-start" />
                Retry
              </Button>
            </div>
          ) : preview && isSensitiveVeiled ? (
            <div className="flex min-h-full items-center justify-center p-6">
              <Empty className="max-w-md border-0">
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <LockIcon className="text-warning" />
                  </EmptyMedia>
                  <EmptyTitle className="text-sm">
                    Sensitive file veiled
                  </EmptyTitle>
                  <EmptyDescription>
                    <span className="font-mono">{preview.path}</span> (
                    {formatByteSize(preview.sizeBytes)}) is hidden by default to
                    avoid exposing credentials during browsing or screen
                    sharing.
                  </EmptyDescription>
                </EmptyHeader>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  onClick={() => handleRevealSensitive(preview.path)}
                >
                  <EyeIcon data-icon="inline-start" />
                  Reveal locally
                </Button>
              </Empty>
            </div>
          ) : preview && preview.binary ? (
            <div className="flex min-h-full items-center justify-center p-6">
              <Empty className="max-w-md border-0">
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <BinaryIcon />
                  </EmptyMedia>
                  <EmptyTitle className="text-sm">Binary file</EmptyTitle>
                  <EmptyDescription>
                    <span className="font-mono">{preview.path}</span> (
                    {formatByteSize(preview.sizeBytes)}) cannot be displayed as
                    plain text.
                  </EmptyDescription>
                </EmptyHeader>
              </Empty>
            </div>
          ) : preview && previewLines.length === 0 ? (
            <div className="flex min-h-full items-center justify-center p-6">
              <p className="font-mono text-[11px] text-muted-foreground">
                Empty file (0 B).
              </p>
            </div>
          ) : preview ? (
            <div className="min-w-full py-2 font-mono text-[11px] leading-[1.55]">
              <table className="w-full border-collapse">
                <tbody>
                  {previewLines.map((line, index) => {
                    const tokens = highlightedLines?.[index];
                    return (
                      <tr key={index} className="hover:bg-accent/25">
                        <td className="w-12 shrink-0 border-r border-border/40 pr-2.5 pl-3 text-right align-top text-[10px] text-muted-foreground/50 select-none tabular">
                          {index + 1}
                        </td>
                        <td className="pr-4 pl-3 whitespace-pre text-foreground/90">
                          {tokens && tokens.length > 0
                            ? tokens.map((token, tokenIndex) =>
                                token.className ? (
                                  <span
                                    key={tokenIndex}
                                    className={token.className}
                                  >
                                    {token.text}
                                  </span>
                                ) : (
                                  token.text
                                ),
                              )
                            : line.length > 0
                              ? line
                              : "\u200B"}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
              {preview.truncated ? (
                <div className="mx-3 mt-2 flex items-center gap-2 rounded border border-warning/35 bg-warning/5 px-2.5 py-1.5 text-[10.5px] text-warning">
                  <Badge
                    variant="outline"
                    className="h-4 rounded border-warning/40 px-1 font-mono text-[9px] text-warning"
                  >
                    truncated
                  </Badge>
                  <span>
                    Preview capped at 256 KB (total{" "}
                    {formatByteSize(preview.sizeBytes)}). Open in {editorLabel}{" "}
                    to read the full file.
                  </span>
                </div>
              ) : null}
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
});
