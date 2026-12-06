import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircleIcon,
  ArrowUpDownIcon,
  CheckIcon,
  ChevronDownIcon,
  FolderOpenIcon,
  RefreshCwIcon,
  SearchIcon,
  Settings2Icon,
  Trash2Icon,
  XIcon,
  ZapIcon,
} from "lucide-react";

import { CommandPalette } from "@/components/command-palette";
import { RepoRadarList } from "@/components/repo-radar-list";
import { RepositoryView } from "@/components/repository-view";
import { SettingsDialog } from "@/components/settings-dialog";
import { WatcherLiveDot } from "@/components/status-dot";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Spinner } from "@/components/ui/spinner";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import {
  ACTIVITY_THRESHOLD_OPTIONS,
  RADAR_FILTER_OPTIONS,
  RADAR_SORT_OPTIONS,
  activityThresholdMs,
  countRadarFilters,
  filterAndSortRadarRepositories,
  togglePinnedRepo,
  type ActivityThreshold,
  type RadarFilter,
  type RadarSort,
} from "@/lib/activity";
import {
  groupAgentSessions,
  groupUnversionedAgentSessions,
} from "@/lib/agents";
import type {
  ActiveAgentSession,
  EditorPreference,
  InstalledEditor,
  NonGitFolder,
  PlaybookTarget,
  RepositorySummary,
  UnversionedAgentSession,
} from "@/lib/contracts";
import { useNow } from "@/hooks/use-now";
import { useObservatory } from "@/hooks/use-observatory";
import { useTheme } from "@/hooks/use-theme";
import { cn } from "@/lib/utils";

const EMPTY_REPOSITORIES: RepositorySummary[] = [];
const EMPTY_NON_GIT_FOLDERS: readonly NonGitFolder[] = [];
const EMPTY_PINNED_REPOS: readonly string[] = [];
const EMPTY_SESSIONS: readonly ActiveAgentSession[] = [];
const EMPTY_UNVERSIONED_SESSIONS: readonly UnversionedAgentSession[] = [];
const MAX_PINNED_REPOS = 100;

const RADAR_DOTS: Record<RadarFilter, string> = {
  all: "bg-muted-foreground/40",
  active: "bg-success",
  modified: "bg-warning",
  agents: "bg-agent",
  needsAlignment: "bg-info",
  conflicts: "bg-danger",
};

function isActivityThreshold(value: string): value is ActivityThreshold {
  return ACTIVITY_THRESHOLD_OPTIONS.some((option) => option.value === value);
}

function isRadarSort(value: string): value is RadarSort {
  return RADAR_SORT_OPTIONS.some((option) => option.value === value);
}

function resolveEditorLabel(
  preference: EditorPreference,
  availableEditors: readonly InstalledEditor[],
): string {
  switch (preference) {
    case "antigravity":
      return "Antigravity";
    case "cursor":
      return "Cursor";
    case "zed":
      return "Zed";
    case "vscode":
      return "VS Code";
    case "auto": {
      const detected = availableEditors.find((editor) => editor.installed);
      if (!detected) {
        return "Editor";
      }
      return detected.id === "vscode" ? "VS Code" : detected.name;
    }
  }
}

function abbreviateRoot(path: string): string {
  const match = /^\/Users\/[^/]+/.exec(path);
  return match ? `~${path.slice(match[0].length)}` : path;
}

function RadarLoading() {
  return (
    <div
      className="flex flex-col gap-0"
      role="status"
      aria-label="Loading repositories"
    >
      {Array.from({ length: 9 }).map((_, index) => (
        <div
          key={index}
          className="flex h-[45px] items-center gap-3 border-b border-border/50 px-3"
        >
          <Skeleton className="size-1.5 rounded-full" />
          <Skeleton className="h-3 w-32" />
          <Skeleton className="ml-auto h-3 w-16" />
        </div>
      ))}
    </div>
  );
}

function DetailLoading() {
  return (
    <div
      className="flex flex-1 flex-col gap-3 p-4"
      role="status"
      aria-label="Loading repository"
    >
      <Skeleton className="h-3 w-24" />
      <Skeleton className="h-6 w-64" />
      <Skeleton className="h-3 w-96 max-w-full" />
      <div className="mt-3 flex min-h-0 flex-1 gap-3">
        <Skeleton className="h-full w-[320px] shrink-0" />
        <Skeleton className="h-full flex-1" />
      </div>
    </div>
  );
}

export function App() {
  const observatory = useObservatory();
  const {
    chooseRoot,
    clearRoot,
    focusSession,
    launchPlaybook,
    openEditor,
    openFinder,
    openTerminal,
    refresh,
    reloadDetail,
    reportActionError,
    scanRoot,
    selectRepository,
    updateSettings,
  } = observatory;
  const [query, setQuery] = useState("");
  const [radarFilter, setRadarFilter] = useState<RadarFilter>("all");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteTargetId, setPaletteTargetId] = useState<string | null>(null);
  const [cursorId, setCursorId] = useState<string | null>(null);
  const [cursorFocusToken, setCursorFocusToken] = useState(0);
  const [pinBusy, setPinBusy] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);
  const paletteReturnFocusRef = useRef<HTMLElement | null>(null);
  const pinBusyRef = useRef(false);
  const now = useNow();

  const threshold: ActivityThreshold =
    observatory.settings?.activityThreshold ?? "24h";
  const radarSort: RadarSort = observatory.settings?.radarSort ?? "priority";
  const playbookTarget: PlaybookTarget =
    observatory.settings?.playbookTarget ?? "tern";
  const recentRoots = observatory.settings?.recentRoots ?? [];
  const editorLabel = useMemo(
    () =>
      resolveEditorLabel(
        observatory.settings?.preferredEditor ?? "auto",
        observatory.availableEditors,
      ),
    [observatory.availableEditors, observatory.settings?.preferredEditor],
  );
  useTheme(observatory.settings?.theme ?? "system");

  // An accepted snapshot is authoritative even when its root is null; do not
  // fall back to settings, which could still carry the previous root.
  const root =
    observatory.snapshot !== null
      ? observatory.snapshot.root
      : (observatory.settings?.root ?? null);
  const canRefresh = root !== null && !observatory.busy;
  const repositories = observatory.snapshot?.repositories ?? EMPTY_REPOSITORIES;
  const nonGitFolders =
    observatory.snapshot?.nonGitFolders ?? EMPTY_NON_GIT_FOLDERS;
  const thresholdMs = activityThresholdMs(threshold);
  const pinnedRepos =
    observatory.settings?.pinnedRepos ?? EMPTY_PINNED_REPOS;

  const sessionsByRepository = useMemo(() => {
    const repositoryIds = new Set(
      repositories.map((repository) => repository.id),
    );
    return groupAgentSessions(
      observatory.agents?.sessions ?? EMPTY_SESSIONS,
      repositoryIds,
    );
  }, [observatory.agents?.sessions, repositories]);

  const unversionedSessionsByPath = useMemo(() => {
    const folderPaths = new Set(nonGitFolders.map((folder) => folder.path));
    return groupUnversionedAgentSessions(
      observatory.agents?.unversionedSessions ?? EMPTY_UNVERSIONED_SESSIONS,
      folderPaths,
    );
  }, [nonGitFolders, observatory.agents?.unversionedSessions]);

  const visibleNonGitFolders = useMemo(() => {
    if (radarFilter !== "all" && radarFilter !== "agents") {
      return EMPTY_NON_GIT_FOLDERS;
    }
    const needle = query.trim().toLowerCase();
    return nonGitFolders.filter((folder) => {
      if (
        radarFilter === "agents" &&
        (unversionedSessionsByPath.get(folder.path)?.length ?? 0) === 0
      ) {
        return false;
      }
      if (!needle) {
        return true;
      }
      return (
        folder.name.toLowerCase().includes(needle) ||
        folder.path.toLowerCase().includes(needle)
      );
    });
  }, [nonGitFolders, query, radarFilter, unversionedSessionsByPath]);

  const liveAgentRepositoryIds = useMemo(
    () => new Set(sessionsByRepository.keys()),
    [sessionsByRepository],
  );

  const visible = useMemo(() => {
    const ordered = filterAndSortRadarRepositories(
      repositories,
      radarFilter,
      thresholdMs,
      now,
      pinnedRepos,
      liveAgentRepositoryIds,
      radarSort,
    );
    const needle = query.trim().toLowerCase();
    if (!needle) {
      return ordered;
    }
    return ordered.filter(
      (repository) =>
        repository.name.toLowerCase().includes(needle) ||
        repository.path.toLowerCase().includes(needle) ||
        repository.branch.toLowerCase().includes(needle) ||
        (repository.upstream ?? "").toLowerCase().includes(needle) ||
        repository.worktrees.some(
          (worktree) =>
            (worktree.branch ?? "").toLowerCase().includes(needle) ||
            worktree.path.toLowerCase().includes(needle),
        ),
    );
  }, [
    liveAgentRepositoryIds,
    now,
    pinnedRepos,
    query,
    radarFilter,
    radarSort,
    repositories,
    thresholdMs,
  ]);

  const counts = useMemo(
    () =>
      countRadarFilters(
        repositories,
        thresholdMs,
        now,
        liveAgentRepositoryIds,
      ),
    [liveAgentRepositoryIds, repositories, thresholdMs, now],
  );

  useEffect(() => {
    if (visible.length === 0) {
      setCursorId((current) => (current === null ? current : null));
      return;
    }
    if (!visible.some((repository) => repository.id === cursorId)) {
      setCursorId(visible[0]?.id ?? null);
    }
  }, [cursorId, visible]);

  const moveCursor = useCallback(
    (delta: number) => {
      if (visible.length === 0) {
        return;
      }
      const index = visible.findIndex(
        (repository) => repository.id === cursorId,
      );
      const base = index === -1 ? 0 : index;
      const nextIndex = Math.min(
        Math.max(base + delta, 0),
        visible.length - 1,
      );
      const next = visible[nextIndex];
      if (next) {
        setCursorId(next.id);
        setCursorFocusToken((token) => token + 1);
      }
    },
    [cursorId, visible],
  );

  const handleThresholdChange = useCallback(
    (next: ActivityThreshold) => {
      void updateSettings({ activityThreshold: next });
    },
    [updateSettings],
  );

  const handleSortChange = useCallback(
    (next: RadarSort) => {
      void updateSettings({ radarSort: next });
    },
    [updateSettings],
  );

  const handleSelectRecentRoot = useCallback(
    (nextRoot: string) => {
      if (nextRoot === root) {
        return;
      }
      void scanRoot(nextRoot);
    },
    [root, scanRoot],
  );

  const handleChooseRoot = useCallback(() => {
    void chooseRoot();
  }, [chooseRoot]);

  const handleRetryWorkspace = useCallback(() => {
    if (root !== null) {
      void refresh();
    } else {
      void chooseRoot();
    }
  }, [chooseRoot, refresh, root]);

  const handleSelect = useCallback(
    (id: string) => {
      setCursorId(id);
      selectRepository(id);
    },
    [selectRepository],
  );

  const handleCursorChange = useCallback((id: string) => {
    setCursorId(id);
  }, []);

  const handleCloseInspector = useCallback(() => {
    selectRepository(null);
  }, [selectRepository]);

  const handleOpenFinder = useCallback(
    (path: string) => {
      void openFinder(path);
    },
    [openFinder],
  );

  const handleOpenTerminal = useCallback(
    (path: string) => openTerminal(path),
    [openTerminal],
  );

  const handleOpenEditor = useCallback(
    (path: string) => {
      void openEditor(path);
    },
    [openEditor],
  );

  const focusSearch = useCallback(() => {
    searchRef.current?.focus();
    searchRef.current?.select();
  }, []);

  const openPalette = useCallback(
    (targetId?: string | null, trigger?: HTMLElement | null) => {
      paletteReturnFocusRef.current =
        trigger ??
        (document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null);
      setPaletteTargetId(
        targetId ?? observatory.selectedId ?? cursorId ?? null,
      );
      setPaletteOpen(true);
    },
    [cursorId, observatory.selectedId],
  );

  const handlePaletteOpenChange = useCallback((open: boolean) => {
    setPaletteOpen(open);
  }, []);

  const handlePaletteCloseAutoFocus = useCallback((event: Event) => {
    event.preventDefault();
    const focusTarget = paletteReturnFocusRef.current;
    paletteReturnFocusRef.current = null;
    if (
      focusTarget !== null &&
      focusTarget !== document.body &&
      focusTarget.isConnected
    ) {
      focusTarget.focus({ preventScroll: true });
      return;
    }
    // The trigger was removed by a filter or a snapshot: fall back to search.
    searchRef.current?.focus();
  }, []);

  const handleTogglePin = useCallback(
    async (id: string): Promise<boolean> => {
      const current = observatory.settings?.pinnedRepos;
      if (current === undefined) {
        reportActionError(
          "Settings unavailable: the pin was not changed.",
        );
        return false;
      }
      if (pinBusyRef.current) {
        reportActionError("A pin change is already in progress.");
        return false;
      }
      if (!current.includes(id) && current.length >= MAX_PINNED_REPOS) {
        reportActionError(
          `Pin limit of ${MAX_PINNED_REPOS} reached. Unpin a repository before adding another.`,
        );
        return false;
      }
      pinBusyRef.current = true;
      setPinBusy(true);
      try {
        return await updateSettings({
          pinnedRepos: togglePinnedRepo(current, id, MAX_PINNED_REPOS),
        });
      } finally {
        pinBusyRef.current = false;
        setPinBusy(false);
      }
    },
    [
      observatory.settings?.pinnedRepos,
      reportActionError,
      updateSettings,
    ],
  );

  const handleExcludeFolder = useCallback(
    async (folderName: string): Promise<boolean> => {
      const current = observatory.settings?.excludedFolders;
      if (current === undefined) {
        reportActionError(
          "Settings unavailable: the folder was not excluded.",
        );
        return false;
      }
      if (current.includes(folderName)) {
        return true;
      }
      return updateSettings({
        excludedFolders: [...current, folderName],
      });
    },
    [observatory.settings?.excludedFolders, reportActionError, updateSettings],
  );

  const handleFocusAgentSession = useCallback(
    (blockId: number) => {
      void focusSession(blockId);
    },
    [focusSession],
  );

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
      if (settingsOpen || paletteOpen) {
        return;
      }

      const target = event.target;
      const typing =
        target instanceof HTMLElement &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable);
      const inRadixOverlay =
        target instanceof HTMLElement &&
        target.closest("[role='listbox'], [role='menu'], [role='dialog']") !==
          null;
      const modifier = event.metaKey || event.ctrlKey;
      const key = event.key.toLowerCase();

      if (inRadixOverlay) {
        return;
      }

      if (modifier && key === "k") {
        event.preventDefault();
        openPalette();
        return;
      }
      if (modifier && key === ",") {
        event.preventDefault();
        setSettingsOpen(true);
        return;
      }
      if (modifier && key === "r") {
        event.preventDefault();
        if (canRefresh) {
          void refresh();
        }
        return;
      }

      if (event.key === "Escape") {
        // The palette handles its own Escape and never reaches this handler.
        // Elsewhere: close the inspector, then clear search, then defocus.
        if (observatory.selectedId !== null) {
          selectRepository(null);
          return;
        }
        if (query !== "") {
          setQuery("");
          return;
        }
        if (typing) {
          (target as HTMLElement).blur();
          return;
        }
        return;
      }

      if (typing || modifier || event.altKey || event.shiftKey) {
        return;
      }

      if (event.key === "/") {
        event.preventDefault();
        if (observatory.selectedId !== null) {
          selectRepository(null);
          window.requestAnimationFrame(focusSearch);
        } else {
          focusSearch();
        }
        return;
      }

      if (observatory.selectedId !== null) {
        return;
      }

      const onControl =
        target instanceof HTMLElement && target.closest("button, a") !== null;

      if (event.key === "ArrowDown" || key === "j") {
        event.preventDefault();
        moveCursor(1);
        return;
      }
      if (event.key === "ArrowUp" || key === "k") {
        event.preventDefault();
        moveCursor(-1);
        return;
      }
      if (event.key === "Enter") {
        if (!onControl && cursorId !== null) {
          event.preventDefault();
          handleSelect(cursorId);
        }
        return;
      }
      if (event.key >= "1" && event.key <= "6") {
        const option = RADAR_FILTER_OPTIONS[Number(event.key) - 1];
        if (option) {
          event.preventDefault();
          setRadarFilter(option.value);
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    canRefresh,
    cursorId,
    focusSearch,
    handleSelect,
    moveCursor,
    openPalette,
    paletteOpen,
    query,
    refresh,
    selectRepository,
    settingsOpen,
    observatory.selectedId,
  ]);

  const rootLabel = root ? abbreviateRoot(root) : "Choose a root…";

  return (
    <TooltipProvider delayDuration={250}>
      <div className="flex h-screen flex-col overflow-hidden bg-background supports-[height:100dvh]:h-dvh">
        <header
          data-tauri-drag-region="deep"
          className="flex h-11 shrink-0 items-center gap-2 border-b border-border/70 pr-2 pl-[78px] select-none"
        >
          <div className="flex min-w-0 items-center gap-1.5">
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <button
                  type="button"
                  title={root ?? "Choose the projects root"}
                  className="flex h-7 min-w-0 max-w-60 items-center gap-1.5 rounded-md border border-transparent px-1.5 text-muted-foreground transition-colors outline-none hover:border-border/60 hover:bg-accent/50 hover:text-foreground focus-visible:border-ring focus-visible:ring-1 focus-visible:ring-ring/40"
                >
                  <FolderOpenIcon aria-hidden className="size-3.5 shrink-0" />
                  <span className="truncate font-mono text-[11px]">
                    {rootLabel}
                  </span>
                  <ChevronDownIcon
                    aria-hidden
                    className="size-3 shrink-0 opacity-50"
                  />
                </button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start" className="w-72">
                {recentRoots.length > 0 ? (
                  <>
                    <DropdownMenuLabel>Recent roots</DropdownMenuLabel>
                    {recentRoots.map((entry) => {
                      const active = entry === root;
                      return (
                        <DropdownMenuItem
                          key={entry}
                          disabled={observatory.busy}
                          title={entry}
                          onSelect={() => handleSelectRecentRoot(entry)}
                          className="gap-2 font-mono text-[11px]"
                        >
                          <CheckIcon
                            aria-hidden
                            className={cn(
                              "size-3 shrink-0",
                              active ? "opacity-100" : "opacity-0",
                            )}
                          />
                          <span className="min-w-0 flex-1 truncate">
                            {abbreviateRoot(entry)}
                          </span>
                        </DropdownMenuItem>
                      );
                    })}
                    <DropdownMenuSeparator />
                  </>
                ) : null}
                <DropdownMenuItem
                  disabled={observatory.busy}
                  onSelect={handleChooseRoot}
                >
                  <FolderOpenIcon aria-hidden />
                  Choose folder…
                </DropdownMenuItem>
                {root !== null ? (
                  <DropdownMenuItem
                    disabled={observatory.busy || observatory.settingsBusy}
                    onSelect={() => {
                      void clearRoot();
                    }}
                  >
                    <Trash2Icon aria-hidden />
                    Clear root
                  </DropdownMenuItem>
                ) : null}
              </DropdownMenuContent>
            </DropdownMenu>
            <WatcherLiveDot
              status={observatory.liveStatus}
              watcher={observatory.watcher}
            />
          </div>

          <div className="ml-auto flex min-w-0 items-center justify-end gap-1">
            <div className="relative w-44 min-w-0 sm:w-64">
              <SearchIcon
                aria-hidden
                className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground"
              />
              <Input
                ref={searchRef}
                value={query}
                onChange={(event) => {
                  setQuery(event.target.value);
                  if (observatory.selectedId !== null) {
                    selectRepository(null);
                  }
                }}
                onKeyDown={(event) => {
                  if (event.nativeEvent.isComposing) {
                    return;
                  }
                  if (
                    event.metaKey ||
                    event.ctrlKey ||
                    event.altKey ||
                    event.shiftKey
                  ) {
                    return;
                  }
                  if (
                    event.key === "Enter" &&
                    observatory.selectedId === null &&
                    cursorId !== null
                  ) {
                    event.preventDefault();
                    handleSelect(cursorId);
                  }
                }}
                placeholder="Search repositories…"
                aria-label="Search repositories"
                autoComplete="off"
                spellCheck={false}
                className="h-7 rounded-md border-border/60 bg-muted/30 pr-7 pl-7 text-[11.5px] shadow-none focus-visible:border-border focus-visible:ring-1 focus-visible:ring-ring/40 md:text-[11.5px] dark:bg-muted/30"
              />
              <kbd className="pointer-events-none absolute top-1/2 right-1.5 -translate-y-1/2 rounded border border-border/50 bg-background/70 px-1 font-mono text-[9px] text-muted-foreground">
                /
              </kbd>
            </div>

            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label="Command palette (⌘K)"
                  onClick={(event) =>
                    openPalette(undefined, event.currentTarget)
                  }
                >
                  <ZapIcon />
                </Button>
              </TooltipTrigger>
              <TooltipContent side="bottom" className="text-[11px]">
                Actions and playbooks · ⌘K
              </TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label="Rescan the root (⌘R)"
                  disabled={!canRefresh}
                  onClick={() => {
                    void refresh();
                  }}
                >
                  {observatory.busy ? (
                    <Spinner className="size-3" />
                  ) : (
                    <RefreshCwIcon />
                  )}
                </Button>
              </TooltipTrigger>
              <TooltipContent side="bottom" className="text-[11px]">
                Rescan · ⌘R
              </TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label="Settings (⌘,)"
                  onClick={() => setSettingsOpen(true)}
                >
                  <Settings2Icon />
                </Button>
              </TooltipTrigger>
              <TooltipContent side="bottom" className="text-[11px]">
                Settings · ⌘,
              </TooltipContent>
            </Tooltip>
          </div>
        </header>

        {observatory.actionError ? (
          <div
            role="alert"
            className="flex shrink-0 items-center gap-2 border-b border-danger/30 bg-danger/5 px-3 py-1 text-[11px] text-danger"
          >
            <AlertCircleIcon aria-hidden className="size-3.5 shrink-0" />
            <p className="min-w-0 flex-1 truncate">{observatory.actionError}</p>
            <Button
              type="button"
              size="icon-xs"
              variant="ghost"
              aria-label="Dismiss error"
              onClick={observatory.dismissActionError}
            >
              <XIcon />
            </Button>
          </div>
        ) : null}

        {observatory.watcher.error ? (
          <div
            role="alert"
            className="flex shrink-0 items-center gap-2 border-b border-warning/30 bg-warning/5 px-3 py-1 text-[11px] text-warning"
          >
            <AlertCircleIcon aria-hidden className="size-3.5 shrink-0" />
            <p className="min-w-0 flex-1 truncate">
              FSEvents watcher unavailable: {observatory.watcher.error}
            </p>
            <Button
              type="button"
              size="xs"
              variant="outline"
              disabled={!canRefresh}
              onClick={() => {
                void refresh();
              }}
            >
              Rescan
            </Button>
          </div>
        ) : null}

        {observatory.workspaceError && observatory.snapshot ? (
          <div
            role="alert"
            className="flex shrink-0 items-center gap-2 border-b border-danger/30 bg-danger/5 px-3 py-1 text-[11px] text-danger"
          >
            <AlertCircleIcon aria-hidden className="size-3.5 shrink-0" />
            <p className="min-w-0 flex-1 truncate">
              Sync failed: {observatory.workspaceError}
            </p>
            <Button
              type="button"
              size="xs"
              variant="outline"
              onClick={handleRetryWorkspace}
            >
              Reload
            </Button>
          </div>
        ) : null}

        {observatory.selectedId === null ? (
          <div className="flex h-10 shrink-0 items-center gap-2 border-b border-border/60 px-3">
            <ToggleGroup
              type="single"
              value={radarFilter}
              onValueChange={(value) => {
                const option = RADAR_FILTER_OPTIONS.find(
                  (candidate) => candidate.value === value,
                );
                if (option) {
                  setRadarFilter(option.value);
                }
              }}
              className="h-7"
              aria-label="Radar filters"
              rovingFocus={false}
            >
              {RADAR_FILTER_OPTIONS.map((option) => (
                <ToggleGroupItem
                  key={option.value}
                  value={option.value}
                  className={cn(
                    "h-7 gap-1.5 px-2 text-[11px] text-muted-foreground",
                    option.value === "conflicts" &&
                      counts.conflicts > 0 &&
                      "text-danger data-[state=on]:bg-danger/10 data-[state=on]:text-danger",
                  )}
                >
                  <span
                    aria-hidden
                    className={cn(
                      "size-1.5 rounded-full",
                      RADAR_DOTS[option.value],
                    )}
                  />
                  <span className="whitespace-nowrap">{option.label}</span>
                  <span className="shrink-0 font-mono text-[10px] whitespace-nowrap text-muted-foreground/70 tabular">
                    {counts[option.value]}
                  </span>
                </ToggleGroupItem>
              ))}
            </ToggleGroup>

            <div className="ml-auto flex shrink-0 items-center gap-1.5">
              <Select
                value={radarSort}
                onValueChange={(value) => {
                  if (isRadarSort(value)) {
                    handleSortChange(value);
                  }
                }}
                disabled={observatory.settingsBusy}
              >
                <SelectTrigger
                  size="sm"
                  aria-label="Sort repositories"
                  className="h-6 gap-1 border-border/60 bg-transparent px-1.5 font-mono text-[10px] text-muted-foreground shadow-none hover:bg-accent/50 hover:text-foreground data-[size=sm]:h-6 [&_svg:not([class*='size-'])]:size-3"
                >
                  <ArrowUpDownIcon aria-hidden className="size-2.5 opacity-70" />
                  <SelectValue />
                </SelectTrigger>
                <SelectContent align="end">
                  <SelectGroup>
                    {RADAR_SORT_OPTIONS.map((option) => (
                      <SelectItem
                        key={option.value}
                        value={option.value}
                        className="text-xs"
                      >
                        {option.label}
                      </SelectItem>
                    ))}
                  </SelectGroup>
                </SelectContent>
              </Select>
              <ToggleGroup
                type="single"
                value={threshold}
                onValueChange={(value) => {
                  if (isActivityThreshold(value)) {
                    handleThresholdChange(value);
                  }
                }}
                className="h-6"
                aria-label="Activity threshold"
                rovingFocus={false}
                disabled={observatory.settingsBusy}
              >
                {ACTIVITY_THRESHOLD_OPTIONS.map((option) => (
                  <ToggleGroupItem
                    key={option.value}
                    value={option.value}
                    className="h-6 min-w-0 px-1.5 font-mono text-[10px] text-muted-foreground tabular"
                  >
                    {option.label.replace(/\s/g, "")}
                  </ToggleGroupItem>
                ))}
              </ToggleGroup>
              <span className="shrink-0 font-mono text-[10px] whitespace-nowrap text-muted-foreground tabular">
                {visible.length}/{repositories.length}
                <span className="hidden min-[760px]:inline"> repos</span>
              </span>
            </div>
          </div>
        ) : null}

        <main className="flex min-h-0 flex-1 flex-col">
          {observatory.selectedId !== null ? (
            observatory.detail ? (
              <RepositoryView
                root={root}
                detail={observatory.detail}
                detailLoading={observatory.detailLoading}
                detailError={observatory.detailError}
                mode={observatory.mode}
                diffPath={observatory.diffPath}
                compareRef={observatory.compareRef}
                branchDiff={observatory.branchDiff}
                branchLoading={observatory.branchLoading}
                branchError={observatory.branchError}
                diff={observatory.diff}
                diffLoading={observatory.diffLoading}
                diffError={observatory.diffError}
                view={observatory.view}
                onModeChange={observatory.changeMode}
                onSelectFile={observatory.selectFile}
                onCompareRefChange={observatory.changeCompareRef}
                onViewChange={observatory.setView}
                onRetry={observatory.retryDiff}
                onClose={handleCloseInspector}
                onRefresh={reloadDetail}
                onOpenFinder={handleOpenFinder}
                onOpenTerminal={handleOpenTerminal}
                onOpenEditor={handleOpenEditor}
                editorLabel={editorLabel}
                agentSessions={sessionsByRepository.get(
                  observatory.detail.repository.id,
                ) ?? EMPTY_SESSIONS}
                pinned={pinnedRepos.includes(
                  observatory.detail.repository.id,
                )}
                pinDisabled={pinBusy || observatory.settingsBusy}
                onTogglePin={handleTogglePin}
                onOpenPalette={openPalette}
                onFocusAgentSession={handleFocusAgentSession}
              />
            ) : observatory.detailLoading ? (
              <DetailLoading />
            ) : observatory.detailError ? (
              <div className="flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center">
                <p className="text-sm font-medium">Details unavailable</p>
                <p className="max-w-md text-[11.5px] text-muted-foreground">
                  {observatory.detailError}
                </p>
                <div className="flex items-center gap-2">
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    onClick={reloadDetail}
                  >
                    <RefreshCwIcon data-icon="inline-start" />
                    Retry
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onClick={handleCloseInspector}
                  >
                    Back
                  </Button>
                </div>
              </div>
            ) : (
              <DetailLoading />
            )
          ) : observatory.workspaceLoading && !observatory.snapshot ? (
            <RadarLoading />
          ) : observatory.workspaceError && !observatory.snapshot ? (
            <div className="flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center">
              <p className="text-sm font-medium">
                Workspace unavailable
              </p>
              <p className="max-w-md text-[11.5px] text-muted-foreground">
                {observatory.workspaceError}
              </p>
              <Button
                type="button"
                size="sm"
                variant="outline"
                onClick={handleRetryWorkspace}
              >
                <RefreshCwIcon data-icon="inline-start" />
                Retry
              </Button>
            </div>
          ) : repositories.length === 0 && nonGitFolders.length === 0 ? (
            <div className="flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center">
              <FolderOpenIcon
                aria-hidden
                className="size-6 text-muted-foreground/50"
              />
              <p className="text-sm font-medium">
                {root ? "No Git repositories" : "No root selected"}
              </p>
              <p className="max-w-sm text-[11.5px] leading-relaxed text-muted-foreground">
                {root
                  ? "No repositories were found under this root. Choose another folder or check the scan depth."
                  : "Choose a projects folder to discover and track Git repositories read-only."}
              </p>
              <Button
                type="button"
                size="sm"
                onClick={handleChooseRoot}
              >
                <FolderOpenIcon data-icon="inline-start" />
                Choose folder
              </Button>
            </div>
          ) : (
            <RepoRadarList
              root={root}
              repositories={visible}
              nonGitFolders={visibleNonGitFolders}
              unversionedSessionsByPath={unversionedSessionsByPath}
              selectedId={observatory.selectedId}
              cursorId={cursorId}
              cursorFocusToken={cursorFocusToken}
              flashedRepos={observatory.flashedRepos}
              sessionsByRepository={sessionsByRepository}
              pinnedRepos={pinnedRepos}
              pinDisabled={pinBusy || observatory.settingsBusy}
              excludeDisabled={observatory.busy || observatory.settingsBusy}
              now={now}
              onCursorChange={handleCursorChange}
              onSelect={handleSelect}
              onOpenFinder={handleOpenFinder}
              onOpenTerminal={handleOpenTerminal}
              onOpenEditor={handleOpenEditor}
              editorLabel={editorLabel}
              onTogglePin={handleTogglePin}
              onExcludeFolder={(folderName) => {
                void handleExcludeFolder(folderName);
              }}
              onOpenPalette={openPalette}
              onFocusAgentSession={handleFocusAgentSession}
            />
          )}
        </main>

        <SettingsDialog
          open={settingsOpen}
          onOpenChange={setSettingsOpen}
          settings={observatory.settings}
          availableEditors={observatory.availableEditors}
          nonGitFolders={nonGitFolders}
          unversionedSessionsByPath={unversionedSessionsByPath}
          loading={observatory.settingsLoading}
          error={observatory.settingsError}
          busy={observatory.busy || observatory.settingsBusy}
          onUpdate={updateSettings}
          onExcludeFolder={handleExcludeFolder}
          onChooseRoot={chooseRoot}
          onClearRoot={clearRoot}
        />

        <CommandPalette
          open={paletteOpen}
          onOpenChange={handlePaletteOpenChange}
          root={root}
          repositories={repositories}
          nonGitFolders={nonGitFolders}
          initialRepositoryId={paletteTargetId}
          pinnedRepos={pinnedRepos}
          agents={observatory.agents}
          agentsError={observatory.agentsError}
          onSelectRepository={handleSelect}
          onTogglePin={handleTogglePin}
          onOpenFinder={handleOpenFinder}
          onOpenTerminal={handleOpenTerminal}
          onOpenEditor={handleOpenEditor}
          editorLabel={editorLabel}
          playbookTarget={playbookTarget}
          onLaunchPlaybook={launchPlaybook}
          onCloseAutoFocus={handlePaletteCloseAutoFocus}
        />
      </div>
    </TooltipProvider>
  );
}
