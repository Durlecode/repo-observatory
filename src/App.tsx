import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircleIcon,
  FolderOpenIcon,
  RefreshCwIcon,
  XIcon,
} from "lucide-react";

import { CommandPalette } from "@/components/command-palette";
import { FilterRail } from "@/components/filter-rail";
import { RepoRadarList } from "@/components/repo-radar-list";
import { RepositoryView } from "@/components/repository-view";
import { SettingsDialog } from "@/components/settings-dialog";
import { TitleBar } from "@/components/title-bar";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { TooltipProvider } from "@/components/ui/tooltip";
import {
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
import { DEFAULT_PLAYBOOK_TARGET } from "@/lib/platform";
import { useNow } from "@/hooks/use-now";
import { useObservatory } from "@/hooks/use-observatory";
import { useRadarShortcuts } from "@/hooks/use-radar-shortcuts";
import { useTheme } from "@/hooks/use-theme";

const EMPTY_REPOSITORIES: RepositorySummary[] = [];
const EMPTY_NON_GIT_FOLDERS: readonly NonGitFolder[] = [];
const EMPTY_PINNED_REPOS: readonly string[] = [];
const EMPTY_SESSIONS: readonly ActiveAgentSession[] = [];
const EMPTY_UNVERSIONED_SESSIONS: readonly UnversionedAgentSession[] = [];
const MAX_PINNED_REPOS = 100;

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
    observatory.settings?.playbookTarget ?? DEFAULT_PLAYBOOK_TARGET;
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

  const handleClearRoot = useCallback(() => {
    void clearRoot();
  }, [clearRoot]);

  const handleRefresh = useCallback(() => {
    void refresh();
  }, [refresh]);

  const handleOpenSettings = useCallback(() => {
    setSettingsOpen(true);
  }, []);

  const handleQueryChange = useCallback(
    (value: string) => {
      setQuery(value);
      if (observatory.selectedId !== null) {
        selectRepository(null);
      }
    },
    [observatory.selectedId, selectRepository],
  );

  const handleClearQuery = useCallback(() => {
    setQuery("");
  }, []);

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

  useRadarShortcuts({
    settingsOpen,
    paletteOpen,
    selectedId: observatory.selectedId,
    cursorId,
    query,
    canRefresh,
    onOpenPalette: openPalette,
    onOpenSettings: handleOpenSettings,
    onRefresh: handleRefresh,
    onCloseInspector: handleCloseInspector,
    onClearQuery: handleClearQuery,
    onFocusSearch: focusSearch,
    onMoveCursor: moveCursor,
    onSelectRepository: handleSelect,
    onSelectFilter: setRadarFilter,
  });

  return (
    <TooltipProvider delayDuration={250}>
      <div className="flex h-screen flex-col overflow-hidden bg-background supports-[height:100dvh]:h-dvh">
        <TitleBar
          root={root}
          recentRoots={recentRoots}
          busy={observatory.busy}
          settingsBusy={observatory.settingsBusy}
          canRefresh={canRefresh}
          liveStatus={observatory.liveStatus}
          watcher={observatory.watcher}
          query={query}
          selectedId={observatory.selectedId}
          cursorId={cursorId}
          searchRef={searchRef}
          onSelectRecentRoot={handleSelectRecentRoot}
          onChooseRoot={handleChooseRoot}
          onClearRoot={handleClearRoot}
          onQueryChange={handleQueryChange}
          onSelectRepository={handleSelect}
          onOpenPalette={openPalette}
          onRefresh={handleRefresh}
          onOpenSettings={handleOpenSettings}
        />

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
              onClick={handleRefresh}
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
          <FilterRail
            radarFilter={radarFilter}
            counts={counts}
            radarSort={radarSort}
            threshold={threshold}
            settingsBusy={observatory.settingsBusy}
            visibleCount={visible.length}
            totalCount={repositories.length}
            onFilterChange={setRadarFilter}
            onSortChange={handleSortChange}
            onThresholdChange={handleThresholdChange}
          />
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
                agentSessions={
                  sessionsByRepository.get(observatory.detail.repository.id) ??
                  EMPTY_SESSIONS
                }
                pinned={pinnedRepos.includes(observatory.detail.repository.id)}
                pinDisabled={pinBusy || observatory.settingsBusy}
                onTogglePin={handleTogglePin}
                onOpenPalette={openPalette}
                onFocusAgentSession={handleFocusAgentSession}
                onSelectRepository={handleSelect}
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
              <p className="text-sm font-medium">Workspace unavailable</p>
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
              <Button type="button" size="sm" onClick={handleChooseRoot}>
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
