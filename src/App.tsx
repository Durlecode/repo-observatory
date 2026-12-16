import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircleIcon,
  FolderOpenIcon,
  LayersIcon,
  PencilIcon,
  RefreshCwIcon,
  XIcon,
} from "lucide-react";

import { CommandPalette } from "@/components/command-palette";
import { FilterRail } from "@/components/filter-rail";
import { GroupManagerDialog } from "@/components/group-manager-dialog";
import { RemoteChangesDialog } from "@/components/remote-changes-dialog";
import { RepoRadarList } from "@/components/repo-radar-list";
import { RepositoryView } from "@/components/repository-view";
import { SettingsDialog } from "@/components/settings-dialog";
import { TitleBar } from "@/components/title-bar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { TooltipProvider } from "@/components/ui/tooltip";
import {
  activityThresholdMs,
  countRadarFilters,
  filterAndSortRadarRepositories,
  matchesRadarFilter,
  togglePinnedRepo,
  type ActivityThreshold,
  type RadarFilter,
  type RadarSort,
} from "@/lib/activity";
import {
  groupAgentSessions,
  groupUnversionedAgentSessions,
  type ActiveGroupPlaybookContext,
} from "@/lib/agents";
import type {
  ActiveAgentSession,
  EditorPreference,
  InspectorTab,
  InstalledEditor,
  NonGitFolder,
  PlaybookTarget,
  RemoteEvent,
  RepoGroup,
  RepositorySummary,
  UnversionedAgentSession,
} from "@/lib/contracts";
import {
  groupsForRoot,
  normalizeGroupRepoPath,
  resolveGroupMembers,
  toggleRepoInGroup,
} from "@/lib/groups";
import { repositoryRelativePath } from "@/lib/format";
import { DEFAULT_PLAYBOOK_TARGET } from "@/lib/platform";
import { activeRemoteEventsSummary, filterRemoteEvents } from "@/lib/remote";
import {
  captureTombaughBaseline,
  compareWithTombaughBaseline,
  type TombaughBaseline,
} from "@/lib/tombaugh";
import { useDemoLaunch } from "@/hooks/use-demo-launch";
import { useNow } from "@/hooks/use-now";
import { useObservatory } from "@/hooks/use-observatory";
import { useRadarShortcuts } from "@/hooks/use-radar-shortcuts";
import { useTheme } from "@/hooks/use-theme";
import { useWindowActive } from "@/hooks/use-window-active";

const EMPTY_REPOSITORIES: RepositorySummary[] = [];
const EMPTY_NON_GIT_FOLDERS: readonly NonGitFolder[] = [];
const EMPTY_PINNED_REPOS: readonly string[] = [];
const EMPTY_REPO_GROUPS: readonly RepoGroup[] = [];
const EMPTY_SESSIONS: readonly ActiveAgentSession[] = [];
const EMPTY_UNVERSIONED_SESSIONS: readonly UnversionedAgentSession[] = [];
const EMPTY_REMOTE_EVENTS: readonly RemoteEvent[] = [];
const EMPTY_STRING_LIST: readonly string[] = [];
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
    case "intellij":
      return "IntelliJ IDEA";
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
  const [activeGroupId, setActiveGroupId] = useState<string | null>(null);
  const [rawTombaughBaseline, setRawTombaughBaseline] =
    useState<TombaughBaseline | null>(null);
  const [tombaughHoldPeek, setTombaughHoldPeek] = useState(false);
  const [tombaughLockedPeek, setTombaughLockedPeek] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [groupManagerOpen, setGroupManagerOpen] = useState(false);
  const [groupManagerInitialId, setGroupManagerInitialId] = useState<
    string | null
  >(null);
  const [groupManagerSeedRepos, setGroupManagerSeedRepos] = useState<
    string[] | null
  >(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteTargetId, setPaletteTargetId] = useState<string | null>(null);
  const [remoteChangesOpen, setRemoteChangesOpen] = useState(false);
  const [preferredTab, setPreferredTab] = useState<{
    repoId: string;
    tab: InspectorTab;
    token: number;
  } | null>(null);
  const preferredTabSeqRef = useRef(0);
  const [cursorId, setCursorId] = useState<string | null>(null);
  const [cursorFocusToken, setCursorFocusToken] = useState(0);
  const [pinBusy, setPinBusy] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);
  const paletteReturnFocusRef = useRef<HTMLElement | null>(null);
  const pinBusyRef = useRef(false);
  const windowActive = useWindowActive();
  const now = useNow(15_000, windowActive);

  const threshold: ActivityThreshold =
    observatory.settings?.activityThreshold ?? "24h";
  const radarSort: RadarSort = observatory.settings?.radarSort ?? "priority";
  const playbookTarget: PlaybookTarget =
    observatory.settings?.playbookTarget ?? DEFAULT_PLAYBOOK_TARGET;
  const recentRoots = observatory.settings?.recentRoots ?? EMPTY_STRING_LIST;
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
  const allGroups = observatory.settings?.repoGroups ?? EMPTY_REPO_GROUPS;
  const rootGroups = useMemo(
    () => groupsForRoot(allGroups, root),
    [allGroups, root],
  );
  const activeGroup = useMemo(
    () =>
      activeGroupId
        ? (rootGroups.find((group) => group.id === activeGroupId) ?? null)
        : null,
    [activeGroupId, rootGroups],
  );

  useEffect(() => {
    if (activeGroupId !== null && activeGroup === null) {
      setActiveGroupId(null);
    }
  }, [activeGroup, activeGroupId]);

  const resolvedActiveGroup = useMemo(
    () =>
      activeGroup && root
        ? resolveGroupMembers(activeGroup, root, repositories)
        : null,
    [activeGroup, repositories, root],
  );

  const scopedRepositories = resolvedActiveGroup
    ? resolvedActiveGroup.matched
    : repositories;

  const scopedRepositoryIdsKey = scopedRepositories
    .map((repository) => repository.id)
    .join("\0");

  const scopedRepositoryIds = useMemo(
    () =>
      new Set(
        scopedRepositoryIdsKey === ""
          ? EMPTY_STRING_LIST
          : scopedRepositoryIdsKey.split("\0"),
      ),
    [scopedRepositoryIdsKey],
  );

  const scopedRemoteEvents = useMemo(() => {
    const rawEvents = observatory.remoteEvents?.events;
    if (!rawEvents || rawEvents.length === 0) {
      return EMPTY_REMOTE_EVENTS;
    }
    return filterRemoteEvents(rawEvents, {
      repositoryIds: scopedRepositoryIds,
      window: "all",
      now,
    });
  }, [now, observatory.remoteEvents?.events, scopedRepositoryIds]);

  const remoteEventsSummary = useMemo(() => {
    if (scopedRemoteEvents.length === 0) {
      return null;
    }
    return activeRemoteEventsSummary(scopedRemoteEvents, {
      window: threshold,
      snapshot: observatory.remoteSnapshot,
      now,
    });
  }, [now, observatory.remoteSnapshot, scopedRemoteEvents, threshold]);

  const selectedRepoRemoteEvents = useMemo(() => {
    const detailId = observatory.detail?.repository.id;
    const rawEvents = observatory.remoteEvents?.events;
    if (!detailId || !rawEvents || rawEvents.length === 0) {
      return EMPTY_REMOTE_EVENTS;
    }
    return rawEvents.filter((event) => event.repositoryId === detailId);
  }, [observatory.detail?.repository.id, observatory.remoteEvents?.events]);

  // Derive a primitive key for linked submodule paths so unrelated edits in
  // other workspace repositories never invalidate `memo(RepositoryView)`.
  const selectedRepoLinkedSubmoduleKey = useMemo(() => {
    const detail = observatory.detail;
    if (!root || !detail || !detail.submodules || detail.submodules.length === 0) {
      return "";
    }
    const relPaths = Array.from(
      new Set(
        detail.submodules
          .map((sub) =>
            sub.linkedRepositoryId
              ? repositories.find(
                  (candidate) => candidate.id === sub.linkedRepositoryId,
                )
              : undefined,
          )
          .filter(
            (candidate): candidate is RepositorySummary =>
              candidate !== undefined && candidate.id !== detail.repository.id,
          )
          .map((candidate) =>
            normalizeGroupRepoPath(
              repositoryRelativePath(root, candidate.path, candidate.name),
            ),
          ),
      ),
    );
    return relPaths.join("\0");
  }, [observatory.detail, repositories, root]);

  const selectedRepoLinkedSubmoduleRelPaths = useMemo(
    () =>
      selectedRepoLinkedSubmoduleKey === ""
        ? EMPTY_STRING_LIST
        : selectedRepoLinkedSubmoduleKey.split("\0"),
    [selectedRepoLinkedSubmoduleKey],
  );

  const activeGroupContext = useMemo<ActiveGroupPlaybookContext | null>(() => {
    if (!activeGroup || !resolvedActiveGroup) {
      return null;
    }
    return {
      id: activeGroup.id,
      name: activeGroup.name,
      ...(activeGroup.note ? { note: activeGroup.note } : {}),
      configuredRepos: activeGroup.repos,
      missingRepos: resolvedActiveGroup.missingRepos,
      distinctBranches: resolvedActiveGroup.distinctBranches,
      branchesAligned: resolvedActiveGroup.branchesAligned,
    };
  }, [activeGroup, resolvedActiveGroup]);

  const repositoryIdsKey = repositories
    .map((repository) => repository.id)
    .join("\0");

  const repositoryIds = useMemo(
    () =>
      new Set(
        repositoryIdsKey === ""
          ? EMPTY_STRING_LIST
          : repositoryIdsKey.split("\0"),
      ),
    [repositoryIdsKey],
  );

  const sessionsByRepository = useMemo(
    () =>
      groupAgentSessions(
        observatory.agents?.sessions ?? EMPTY_SESSIONS,
        repositoryIds,
      ),
    [observatory.agents?.sessions, repositoryIds],
  );

  const unversionedSessionsByPath = useMemo(() => {
    const folderPaths = new Set(nonGitFolders.map((folder) => folder.path));
    return groupUnversionedAgentSessions(
      observatory.agents?.unversionedSessions ?? EMPTY_UNVERSIONED_SESSIONS,
      folderPaths,
    );
  }, [nonGitFolders, observatory.agents?.unversionedSessions]);

  const visibleNonGitFolders = useMemo(() => {
    if (activeGroup !== null) {
      return EMPTY_NON_GIT_FOLDERS;
    }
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
  }, [activeGroup, nonGitFolders, query, radarFilter, unversionedSessionsByPath]);

  const liveAgentRepositoryIds = useMemo(
    () => new Set(sessionsByRepository.keys()),
    [sessionsByRepository],
  );

  const visible = useMemo(() => {
    const ordered = activeGroup
      ? scopedRepositories.filter((repository) =>
          matchesRadarFilter(
            repository,
            radarFilter,
            thresholdMs,
            now,
            liveAgentRepositoryIds,
          ),
        )
      : filterAndSortRadarRepositories(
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
    activeGroup,
    liveAgentRepositoryIds,
    now,
    pinnedRepos,
    query,
    radarFilter,
    radarSort,
    repositories,
    scopedRepositories,
    thresholdMs,
  ]);

  const counts = useMemo(
    () =>
      countRadarFilters(
        scopedRepositories,
        thresholdMs,
        now,
        liveAgentRepositoryIds,
      ),
    [liveAgentRepositoryIds, scopedRepositories, thresholdMs, now],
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
      setPreferredTab(null);
      selectRepository(id);
    },
    [selectRepository],
  );

  const handleOpenRepositoryRemote = useCallback(
    (id: string) => {
      preferredTabSeqRef.current += 1;
      setPreferredTab({
        repoId: id,
        tab: "remote",
        token: preferredTabSeqRef.current,
      });
      setCursorId(id);
      selectRepository(id);
    },
    [selectRepository],
  );

  const handleOpenRemoteChanges = useCallback(() => {
    setRemoteChangesOpen(true);
  }, []);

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

  const handleSelectGroup = useCallback(
    (id: string | null) => {
      setActiveGroupId(id);
      if (observatory.selectedId !== null) {
        selectRepository(null);
      }
    },
    [observatory.selectedId, selectRepository],
  );

  const handleOpenGroupManager = useCallback((groupId?: string | null) => {
    setGroupManagerSeedRepos(null);
    setGroupManagerInitialId(groupId ?? null);
    setGroupManagerOpen(true);
  }, []);

  const handleCreateGroupWithRepos = useCallback((repos: string[]) => {
    setGroupManagerInitialId(null);
    setGroupManagerSeedRepos(repos);
    setGroupManagerOpen(true);
  }, []);

  const handleSaveGroups = useCallback(
    async (nextGroups: RepoGroup[]): Promise<boolean> => {
      return updateSettings({ repoGroups: nextGroups });
    },
    [updateSettings],
  );

  const handleToggleGroupMembership = useCallback(
    async (groupId: string, relativePath: string): Promise<boolean> => {
      if (!root || observatory.settings === null) {
        reportActionError("Settings unavailable: group membership was not changed.");
        return false;
      }
      const nextGroups = toggleRepoInGroup(
        observatory.settings.repoGroups,
        root,
        groupId,
        relativePath,
      );
      return updateSettings({ repoGroups: nextGroups });
    },
    [observatory.settings, reportActionError, root, updateSettings],
  );

  const handleExcludeFolderSync = useCallback(
    (folderName: string) => {
      void handleExcludeFolder(folderName);
    },
    [handleExcludeFolder],
  );

  const handleOpenActiveGroupManager = useCallback(() => {
    handleOpenGroupManager(activeGroup?.id ?? null);
  }, [activeGroup?.id, handleOpenGroupManager]);

  const handleFocusAgentSession = useCallback(
    (blockId: number) => {
      void focusSession(blockId);
    },
    [focusSession],
  );

  const demoForcedTab = useDemoLaunch({
    snapshotReady:
      observatory.snapshot !== null && !observatory.workspaceLoading,
    repositories,
    settingsBusy: observatory.settingsBusy,
    selectedId: observatory.selectedId,
    detail: observatory.detail,
    detailLoading: observatory.detailLoading,
    diffMode: observatory.mode,
    diffPath: observatory.diffPath,
    diffLoading: observatory.diffLoading,
    branchLoading: observatory.branchLoading,
    paletteOpen,
    settingsOpen,
    remoteChangesOpen,
    remoteSnapshotReady: observatory.remoteSnapshot !== null,
    remoteEventsReady: observatory.remoteEvents !== null,
    updateSettings,
    setRadarFilter,
    setActiveGroupId,
    selectRepository: handleSelect,
    changeMode: observatory.changeMode,
    selectFile: observatory.selectFile,
    openPalette,
    setSettingsOpen,
    setRemoteChangesOpen,
  });

  const activeTombaughBaseline =
    rawTombaughBaseline !== null && rawTombaughBaseline.root === root
      ? rawTombaughBaseline
      : null;

  const remoteById = useMemo(() => {
    const map = new Map(
      Object.entries(observatory.remoteSnapshot?.repositories ?? {}),
    );
    return map;
  }, [observatory.remoteSnapshot]);

  const tombaughComparison = useMemo(
    () =>
      activeTombaughBaseline
        ? compareWithTombaughBaseline(
            activeTombaughBaseline,
            visible,
            remoteById,
            sessionsByRepository,
          )
        : null,
    [activeTombaughBaseline, remoteById, sessionsByRepository, visible],
  );

  const tombaughPeeking =
    activeTombaughBaseline !== null && (tombaughHoldPeek || tombaughLockedPeek);

  const handleCaptureBaseline = useCallback(() => {
    if (visible.length === 0) {
      return;
    }
    setRawTombaughBaseline(
      captureTombaughBaseline(visible, remoteById, sessionsByRepository, root),
    );
    setTombaughHoldPeek(false);
    setTombaughLockedPeek(false);
  }, [remoteById, root, sessionsByRepository, visible]);

  const handleClearBaseline = useCallback(() => {
    setRawTombaughBaseline(null);
    setTombaughHoldPeek(false);
    setTombaughLockedPeek(false);
  }, []);

  const handleToggleBaselinePeekLock = useCallback(() => {
    setTombaughLockedPeek((locked) => !locked);
  }, []);

  useRadarShortcuts({
    settingsOpen: settingsOpen || groupManagerOpen || remoteChangesOpen,
    paletteOpen,
    selectedId: observatory.selectedId,
    cursorId,
    query,
    canRefresh,
    hasBaseline: activeTombaughBaseline !== null,
    onCaptureBaseline: handleCaptureBaseline,
    onBaselinePeekChange: setTombaughHoldPeek,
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
          groups={rootGroups}
          activeGroupId={activeGroup?.id ?? null}
          busy={observatory.busy}
          settingsBusy={observatory.settingsBusy}
          canRefresh={canRefresh}
          liveStatus={observatory.liveStatus}
          watcher={observatory.watcher}
          query={query}
          selectedId={observatory.selectedId}
          cursorId={cursorId}
          searchRef={searchRef}
          remoteEventsSummary={remoteEventsSummary}
          onSelectRecentRoot={handleSelectRecentRoot}
          onSelectGroup={handleSelectGroup}
          onOpenGroupManager={handleOpenGroupManager}
          onChooseRoot={handleChooseRoot}
          onClearRoot={handleClearRoot}
          onQueryChange={handleQueryChange}
          onSelectRepository={handleSelect}
          onOpenPalette={openPalette}
          onOpenRemoteChanges={handleOpenRemoteChanges}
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
          <>
            <FilterRail
              radarFilter={radarFilter}
              counts={counts}
              radarSort={radarSort}
              threshold={threshold}
              settingsBusy={observatory.settingsBusy}
              visibleCount={visible.length}
              totalCount={scopedRepositories.length}
              baselineCapturedAt={activeTombaughBaseline?.capturedAt ?? null}
              baselineChangedCount={
                (tombaughComparison?.changedCount ?? 0) +
                (tombaughComparison?.addedCount ?? 0) +
                (tombaughComparison?.removedIds.length ?? 0)
              }
              baselinePeeking={tombaughPeeking}
              onCaptureBaseline={handleCaptureBaseline}
              onClearBaseline={handleClearBaseline}
              onBaselinePeekChange={setTombaughHoldPeek}
              onToggleBaselinePeekLock={handleToggleBaselinePeekLock}
              onFilterChange={setRadarFilter}
              onSortChange={handleSortChange}
              onThresholdChange={handleThresholdChange}
            />
            {activeGroup && resolvedActiveGroup ? (
              <div className="flex h-8 shrink-0 items-center gap-2 border-b border-border/60 bg-muted/25 px-3 text-[11px]">
                <LayersIcon
                  aria-hidden
                  className="size-3 shrink-0 text-muted-foreground"
                />
                <span className="shrink-0 font-medium">{activeGroup.name}</span>
                <span className="shrink-0 rounded border border-border/60 bg-background/70 px-1.5 font-mono text-[9.5px] text-muted-foreground">
                  {activeGroup.id}
                </span>
                {activeGroup.note ? (
                  <span
                    className="min-w-0 flex-1 truncate text-[10.5px] text-muted-foreground"
                    title={activeGroup.note}
                  >
                    {activeGroup.note}
                  </span>
                ) : (
                  <span className="min-w-0 flex-1" />
                )}
                {!resolvedActiveGroup.branchesAligned &&
                resolvedActiveGroup.matched.length > 0 ? (
                  <Badge
                    variant="outline"
                    title={
                      resolvedActiveGroup.distinctBranches.length > 0
                        ? `Branches in group: ${resolvedActiveGroup.distinctBranches.join(", ")}`
                        : "Detached HEAD or read error in group"
                    }
                    className="h-4 shrink-0 border-warning/40 bg-warning/10 px-1.5 font-mono text-[9.5px] font-normal text-warning"
                  >
                    {resolvedActiveGroup.distinctBranches.length > 1
                      ? `${resolvedActiveGroup.distinctBranches.length} branches`
                      : "branch mismatch"}
                  </Badge>
                ) : null}
                {resolvedActiveGroup.missingRepos.length > 0 ? (
                  <Badge
                    variant="outline"
                    title={`Missing configured paths: ${resolvedActiveGroup.missingRepos.join(", ")}`}
                    className="h-4 shrink-0 border-warning/40 bg-warning/10 px-1.5 font-mono text-[9.5px] font-normal text-warning"
                  >
                    {resolvedActiveGroup.missingRepos.length} missing
                  </Badge>
                ) : null}
                <Button
                  type="button"
                  size="xs"
                  variant="ghost"
                  className="h-5 shrink-0 px-1.5 text-[10px]"
                  onClick={() => handleOpenGroupManager(activeGroup.id)}
                >
                  <PencilIcon className="size-2.5" />
                  Edit
                </Button>
                <Button
                  type="button"
                  size="icon-xs"
                  variant="ghost"
                  aria-label="Clear active group filter"
                  className="size-5 shrink-0"
                  onClick={() => handleSelectGroup(null)}
                >
                  <XIcon className="size-3" />
                </Button>
              </div>
            ) : null}
          </>
        ) : null}

        <main className="flex min-h-0 flex-1 flex-col">
          {observatory.selectedId !== null ? (
            observatory.detail ? (
              <RepositoryView
                root={root}
                detail={observatory.detail}
                detailVersion={observatory.detailVersion}
                detailLoading={observatory.detailLoading}
                detailError={observatory.detailError}
                now={now}
                sessionStartedAtMs={observatory.sessionStartedAtMs}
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
                onFilesTabActiveChange={observatory.setFilesTabActive}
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
                remoteRepo={
                  observatory.remoteSnapshot?.repositories[
                    observatory.detail.repository.id
                  ]
                }
                remoteHostHealth={(() => {
                  const host =
                    observatory.remoteSnapshot?.repositories[
                      observatory.detail.repository.id
                    ]?.remoteHost;
                  return host
                    ? observatory.remoteSnapshot?.hosts[host]
                    : undefined;
                })()}
                remoteGeneratedAt={observatory.remoteSnapshot?.generatedAt}
                remoteEvents={selectedRepoRemoteEvents}
                ciFailureShift={
                  observatory.ciFailureShifts[observatory.detail.repository.id] ??
                  null
                }
                pinned={pinnedRepos.includes(observatory.detail.repository.id)}
                pinDisabled={pinBusy || observatory.settingsBusy}
                groups={rootGroups}
                linkedSubmoduleRelPaths={selectedRepoLinkedSubmoduleRelPaths}
                groupsDisabled={observatory.settingsBusy}
                onTogglePin={handleTogglePin}
                onToggleGroupMembership={handleToggleGroupMembership}
                onCreateGroupWithRepos={handleCreateGroupWithRepos}
                onOpenPalette={openPalette}
                onFocusAgentSession={handleFocusAgentSession}
                onSelectRepository={handleSelect}
                forcedTab={demoForcedTab}
                preferredTab={preferredTab}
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
              remoteSnapshot={observatory.remoteSnapshot}
              ciFailureShifts={observatory.ciFailureShifts}
              tombaughBaseline={activeTombaughBaseline}
              tombaughComparison={tombaughComparison}
              tombaughPeeking={tombaughPeeking}
              sessionStartedAtMs={observatory.sessionStartedAtMs}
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
              onExcludeFolder={handleExcludeFolderSync}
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
          groupsCount={rootGroups.length}
          onOpenGroupManager={handleOpenActiveGroupManager}
        />

        <GroupManagerDialog
          open={groupManagerOpen}
          onOpenChange={setGroupManagerOpen}
          root={root}
          allGroups={allGroups}
          repositories={repositories}
          initialGroupId={groupManagerInitialId}
          initialSeedRepos={groupManagerSeedRepos}
          activeGroupId={activeGroup?.id ?? null}
          busy={observatory.busy || observatory.settingsBusy}
          onSaveGroups={handleSaveGroups}
          onSelectActiveGroup={handleSelectGroup}
        />

        <CommandPalette
          open={paletteOpen}
          onOpenChange={handlePaletteOpenChange}
          root={root}
          repositories={repositories}
          scopedRepositories={scopedRepositories}
          nonGitFolders={nonGitFolders}
          groups={rootGroups}
          activeGroupId={activeGroup?.id ?? null}
          activeGroupContext={activeGroupContext}
          initialRepositoryId={paletteTargetId}
          selectedRepoId={observatory.detail?.repository.id ?? null}
          selectedRepoStack={observatory.detail?.stack}
          pinnedRepos={pinnedRepos}
          agents={observatory.agents}
          agentsError={observatory.agentsError}
          remoteEventsCount={scopedRemoteEvents.length}
          onSelectRepository={handleSelect}
          onSelectGroup={handleSelectGroup}
          onOpenGroupManager={handleOpenGroupManager}
          onOpenRemoteChanges={handleOpenRemoteChanges}
          onTogglePin={handleTogglePin}
          onOpenFinder={handleOpenFinder}
          onOpenTerminal={handleOpenTerminal}
          onOpenEditor={handleOpenEditor}
          editorLabel={editorLabel}
          playbookTarget={playbookTarget}
          onLaunchPlaybook={launchPlaybook}
          onCloseAutoFocus={handlePaletteCloseAutoFocus}
        />

        <RemoteChangesDialog
          open={remoteChangesOpen}
          onOpenChange={setRemoteChangesOpen}
          events={scopedRemoteEvents}
          updatedAt={observatory.remoteEvents?.updatedAt ?? null}
          remoteSnapshot={observatory.remoteSnapshot}
          activeGroupName={activeGroup?.name ?? null}
          defaultWindow={threshold}
          now={now}
          onOpenRepositoryRemote={handleOpenRepositoryRemote}
        />
      </div>
    </TooltipProvider>
  );
}
