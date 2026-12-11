import { useCallback, useEffect, useRef, useState } from "react";

import type {
  ActiveAgents,
  DiffMode,
  DiffResult,
  InstalledEditor,
  LaunchPlaybookRequest,
  RemoteEventsLog,
  RemoteSnapshot,
  RepositoryDetail,
  RepositoryUpdateEvent,
  Settings,
  SettingsPatch,
  WatcherStatus,
  WorkspaceSnapshot,
} from "@/lib/contracts";
import { summarizeDiffFiles, type DiffView } from "@/lib/diff";
import {
  defaultModeFor,
  firstPathForMode,
} from "@/lib/format";
import {
  defaultCompareRefFor,
  isSameDiffResult,
  reconcileSameRepoDetail,
  repositorySummaryChanged,
} from "@/lib/live-refresh";
import {
  chooseDirectory,
  errorMessage,
  focusAgentSession as focusAgentSessionRequest,
  getActiveAgents,
  getAvailableEditors,
  getRemoteEvents,
  getRemoteSnapshot,
  getRepositoryDetail,
  getRepositoryDiff,
  getSettings,
  getWatcherStatus,
  getWorkspace,
  launchAgentPlaybook,
  openInEditor,
  openInFinder,
  openInTerminal,
  refreshWorkspace,
  scanWorkspace,
  subscribeObservatory,
  updateSettings as updateSettingsRequest,
} from "@/lib/tauri-api";

export type LiveStatus = "starting" | "live" | "paused" | "error";

function watcherLiveStatus(status: WatcherStatus): LiveStatus {
  if (status.error) {
    return "error";
  }
  return status.active ? "live" : "starting";
}

const EMPTY_WATCHER: WatcherStatus = {
  active: false,
  watchingRoot: null,
  lastEventAt: null,
  error: null,
};

export type ObservatoryController = {
  snapshot: WorkspaceSnapshot | null;
  workspaceLoading: boolean;
  workspaceError: string | null;
  busy: boolean;
  actionError: string | null;
  selectedId: string | null;
  detail: RepositoryDetail | null;
  detailVersion: number;
  detailLoading: boolean;
  detailError: string | null;
  mode: DiffMode;
  diffPath: string | null;
  compareRef: string | null;
  view: DiffView;
  diff: DiffResult | null;
  diffLoading: boolean;
  diffError: string | null;
  branchDiff: DiffResult | null;
  branchLoading: boolean;
  branchError: string | null;
  settings: Settings | null;
  settingsLoading: boolean;
  settingsError: string | null;
  settingsBusy: boolean;
  availableEditors: readonly InstalledEditor[];
  watcher: WatcherStatus;
  liveStatus: LiveStatus;
  agents: ActiveAgents | null;
  agentsError: string | null;
  remoteSnapshot: RemoteSnapshot | null;
  remoteEvents: RemoteEventsLog | null;
  flashedRepos: Readonly<Record<string, number>>;
  setView: (view: DiffView) => void;
  setFilesTabActive: (active: boolean) => void;
  selectRepository: (id: string | null) => void;
  reloadDetail: () => void;
  chooseRoot: () => Promise<boolean>;
  scanRoot: (root: string) => Promise<boolean>;
  refresh: () => Promise<boolean>;
  clearRoot: () => Promise<boolean>;
  updateSettings: (patch: SettingsPatch) => Promise<boolean>;
  changeMode: (mode: DiffMode) => void;
  selectFile: (path: string | null) => void;
  changeCompareRef: (ref: string) => void;
  retryDiff: () => void;
  openFinder: (path: string) => Promise<void>;
  openTerminal: (path: string) => Promise<boolean>;
  openEditor: (path: string) => Promise<void>;
  focusSession: (blockId: number) => Promise<boolean>;
  launchPlaybook: (request: LaunchPlaybookRequest) => Promise<void>;
  dismissActionError: () => void;
  reportActionError: (message: string) => void;
};

export function useObservatory(): ObservatoryController {
  const [snapshot, setSnapshot] = useState<WorkspaceSnapshot | null>(null);
  const [workspaceLoading, setWorkspaceLoading] = useState(true);
  const [workspaceError, setWorkspaceError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);

  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detail, setDetail] = useState<RepositoryDetail | null>(null);
  const [detailVersion, setDetailVersion] = useState(0);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);

  const [mode, setMode] = useState<DiffMode>("unstaged");
  const [diffPath, setDiffPath] = useState<string | null>(null);
  const [compareRef, setCompareRef] = useState<string | null>(null);
  const [view, setView] = useState<DiffView>("unified");
  const [diff, setDiff] = useState<DiffResult | null>(null);
  const [diffLoading, setDiffLoading] = useState(false);
  const [diffError, setDiffError] = useState<string | null>(null);
  const [branchDiff, setBranchDiff] = useState<DiffResult | null>(null);
  const [branchLoading, setBranchLoading] = useState(false);
  const [branchError, setBranchError] = useState<string | null>(null);
  const [diffRevision, setDiffRevision] = useState(0);
  const [branchDiffRevision, setBranchDiffRevision] = useState(0);

  const [settings, setSettings] = useState<Settings | null>(null);
  const [settingsLoading, setSettingsLoading] = useState(true);
  const [settingsError, setSettingsError] = useState<string | null>(null);
  const [settingsBusy, setSettingsBusy] = useState(false);
  const [availableEditors, setAvailableEditors] = useState<InstalledEditor[]>(
    [],
  );

  const [watcher, setWatcher] = useState<WatcherStatus>(EMPTY_WATCHER);
  const [liveStatus, setLiveStatus] = useState<LiveStatus>("starting");
  const [agents, setAgents] = useState<ActiveAgents | null>(null);
  const [agentsError, setAgentsError] = useState<string | null>(null);
  const [remoteSnapshot, setRemoteSnapshot] = useState<RemoteSnapshot | null>(
    null,
  );
  const [remoteEvents, setRemoteEvents] = useState<RemoteEventsLog | null>(
    null,
  );
  const [flashedRepos, setFlashedRepos] = useState<
    Readonly<Record<string, number>>
  >({});

  const aliveRef = useRef(true);
  const flashTimersRef = useRef(new Map<string, number>());
  const flashSequenceRef = useRef(0);
  const workspaceRequestRef = useRef(0);
  const detailRequestRef = useRef(0);
  const diffRequestRef = useRef(0);
  const branchRequestRef = useRef(0);
  const settingsQueueRef = useRef<Promise<void>>(Promise.resolve());
  const pendingSettingsWritesRef = useRef(0);
  const settingsAppliedRef = useRef(0);
  const settingsFailureMessageRef = useRef<string | null>(null);
  const watcherEventRef = useRef(0);
  const agentsEventRef = useRef(0);
  const remoteSnapshotEventRef = useRef(0);
  const remoteEventsEventRef = useRef(0);
  const workspaceRevisionRef = useRef(Number.NEGATIVE_INFINITY);
  const acceptedSnapshotRef = useRef<WorkspaceSnapshot | null>(null);
  const detailRefreshTimerRef = useRef<number | null>(null);
  const detailRefreshTargetIdRef = useRef<string | null>(null);
  const detailInFlightIdRef = useRef<string | null>(null);
  const detailPendingSilentRef = useRef(false);
  const manualRefreshPendingRef = useRef(false);

  const selectedIdRef = useRef<string | null>(null);
  const detailIdRef = useRef<string | null>(null);
  const detailRef = useRef<RepositoryDetail | null>(null);
  const modeRef = useRef<DiffMode>("unstaged");
  const diffPathRef = useRef<string | null>(null);
  const compareRefRef = useRef<string | null>(null);
  const diffRef = useRef<DiffResult | null>(null);
  const branchDiffRef = useRef<DiffResult | null>(null);
  const filesTabActiveRef = useRef(true);
  const pendingDiffReloadRef = useRef(false);
  const pendingBranchDiffReloadRef = useRef(false);
  const settingsRef = useRef<Settings | null>(null);
  const loadDetailRef = useRef<
    (id: string, silent: boolean) => Promise<void>
  >(async () => {});

  const clearSettingsFailure = useCallback(() => {
    const message = settingsFailureMessageRef.current;
    if (message === null) {
      return;
    }
    settingsFailureMessageRef.current = null;
    setActionError((current) => (current === message ? null : current));
    setSettingsError(null);
  }, []);

  /** Applies a settings reply while keeping the ref and React state in lockstep. */
  const applySettingsResponse = useCallback(
    (
      next: Settings,
      acceptRoot: boolean,
      snapshotRevisionAtStart: number,
    ) => {
      const accepted = acceptedSnapshotRef.current;
      // Only a snapshot accepted *during* this request can outrank its reply.
      // Otherwise the reply is newer than the last snapshot and its root wins,
      // including an explicit null: a stale snapshot must not resurrect it.
      const acceptedDuringRequest =
        accepted !== null &&
        accepted.revision > snapshotRevisionAtStart;
      const reconciled =
        accepted && acceptedDuringRequest && !acceptRoot
          ? { ...next, root: accepted.root }
          : next;
      settingsAppliedRef.current += 1;
      settingsRef.current = reconciled;
      setSettings(reconciled);
      setSettingsError(null);
    },
    [],
  );

  /** A newer snapshot is authoritative for the root and updates the ref at once. */
  const reconcileSettingsRoot = useCallback((root: string | null) => {
    const current = settingsRef.current;
    if (!current || current.root === root) {
      return;
    }
    const recentRoots =
      root !== null
        ? [root, ...current.recentRoots.filter((entry) => entry !== root)].slice(
            0,
            5,
          )
        : current.recentRoots;
    const next = { ...current, root, recentRoots };
    settingsAppliedRef.current += 1;
    settingsRef.current = next;
    setSettings(next);
  }, []);

  /** Serializes settings writes so a later action cannot discard an earlier success. */
  const enqueueSettingsWrite = useCallback(
    (task: () => Promise<boolean>): Promise<boolean> => {
      pendingSettingsWritesRef.current += 1;
      setSettingsBusy(true);
      const run = settingsQueueRef.current.then(task, task);
      settingsQueueRef.current = run.then(
        () => undefined,
        () => undefined,
      );
      return run.finally(() => {
        pendingSettingsWritesRef.current = Math.max(
          0,
          pendingSettingsWritesRef.current - 1,
        );
        if (
          aliveRef.current &&
          pendingSettingsWritesRef.current === 0
        ) {
          setSettingsBusy(false);
        }
      });
    },
    [],
  );

  const reportActionError = useCallback((message: string) => {
    setActionError(message);
  }, []);

  const setFilesTabActive = useCallback((active: boolean) => {
    const wasActive = filesTabActiveRef.current;
    filesTabActiveRef.current = active;
    if (!active || wasActive) {
      return;
    }
    if (pendingBranchDiffReloadRef.current) {
      pendingBranchDiffReloadRef.current = false;
      setBranchDiffRevision((revision) => revision + 1);
    }
    if (pendingDiffReloadRef.current) {
      pendingDiffReloadRef.current = false;
      setDiffRevision((revision) => revision + 1);
    }
  }, []);

  const loadDetail = useCallback(async (id: string, silent: boolean) => {
    // Coalesce bursty silent watcher refreshes behind the active in-flight
    // read instead of cancelling it and starving live updates.
    if (silent && detailInFlightIdRef.current === id) {
      detailPendingSilentRef.current = true;
      return;
    }

    const request = detailRequestRef.current + 1;
    detailRequestRef.current = request;
    detailInFlightIdRef.current = id;
    detailPendingSilentRef.current = false;

    if (!silent || detailRef.current === null) {
      setDetailLoading(true);
      setDetailError(null);
    }

    try {
      const data = await getRepositoryDetail(id);
      if (
        !aliveRef.current ||
        detailRequestRef.current !== request ||
        selectedIdRef.current !== id
      ) {
        return;
      }

      const previousId = detailIdRef.current;
      const previousDetail = previousId === id ? detailRef.current : null;
      detailIdRef.current = id;
      detailRef.current = data;
      setDetail(data);
      setDetailError(null);
      setDetailVersion((version) => version + 1);

      if (previousId !== id) {
        const nextMode = defaultModeFor(data.repository);
        const nextPath = firstPathForMode(data.files, nextMode);
        const nextRef = defaultCompareRefFor(
          data.refs,
          data.repository.branch,
          data.repository.upstream,
        );

        diffRequestRef.current += 1;
        branchRequestRef.current += 1;
        modeRef.current = nextMode;
        setMode(nextMode);
        diffPathRef.current = nextPath;
        setDiffPath(nextPath);
        compareRefRef.current = nextRef;
        setCompareRef(nextRef);
        diffRef.current = null;
        branchDiffRef.current = null;
        pendingDiffReloadRef.current = false;
        pendingBranchDiffReloadRef.current = false;
        setDiff(null);
        setDiffError(null);
        setDiffLoading(filesTabActiveRef.current && nextPath !== null);
        setBranchDiff(null);
        setBranchError(null);
        setBranchLoading(false);
        return;
      }

      const currentMode = modeRef.current;
      const currentPath = diffPathRef.current;
      const currentCompareRef = compareRefRef.current;
      const reconciled = reconcileSameRepoDetail({
        previousDetail,
        nextDetail: data,
        mode: currentMode,
        diffPath: currentPath,
        compareRef: currentCompareRef,
      });

      const modeChanged = reconciled.nextMode !== currentMode;
      const pathChanged = reconciled.nextPath !== currentPath;
      const refChanged = reconciled.nextCompareRef !== currentCompareRef;

      if (modeChanged) {
        modeRef.current = reconciled.nextMode;
        setMode(reconciled.nextMode);
      }
      if (refChanged) {
        compareRefRef.current = reconciled.nextCompareRef;
        setCompareRef(reconciled.nextCompareRef);
      }
      if (pathChanged) {
        diffPathRef.current = reconciled.nextPath;
        setDiffPath(reconciled.nextPath);
      }

      if (reconciled.resetDiff) {
        diffRequestRef.current += 1;
        diffRef.current = null;
        setDiff(null);
        setDiffError(null);
        setDiffLoading(
          filesTabActiveRef.current && reconciled.nextPath !== null,
        );
      }
      if (reconciled.resetBranchDiff) {
        branchRequestRef.current += 1;
        branchDiffRef.current = null;
        setBranchDiff(null);
        setBranchError(null);
        setBranchLoading(
          filesTabActiveRef.current &&
            reconciled.nextMode === "compare" &&
            reconciled.nextCompareRef !== null,
        );
      }

      if (reconciled.reloadBranchDiff) {
        if (!filesTabActiveRef.current) {
          pendingBranchDiffReloadRef.current = true;
        } else if (!modeChanged && !refChanged) {
          setBranchDiffRevision((revision) => revision + 1);
        }
      }
      if (reconciled.reloadDiff) {
        if (!filesTabActiveRef.current) {
          pendingDiffReloadRef.current = true;
        } else if (!modeChanged && !pathChanged && !refChanged) {
          setDiffRevision((revision) => revision + 1);
        }
      }
    } catch (error) {
      if (
        !aliveRef.current ||
        detailRequestRef.current !== request ||
        selectedIdRef.current !== id
      ) {
        return;
      }
      setDetailError(errorMessage(error));
      if (!silent) {
        detailIdRef.current = null;
        detailRef.current = null;
        setDetail(null);
      }
    } finally {
      if (detailRequestRef.current === request) {
        detailInFlightIdRef.current = null;
        if (aliveRef.current) {
          setDetailLoading(false);
          if (
            detailPendingSilentRef.current &&
            selectedIdRef.current === id
          ) {
            detailPendingSilentRef.current = false;
            void loadDetailRef.current(id, true);
          }
        }
      }
    }
  }, []);

  useEffect(() => {
    loadDetailRef.current = loadDetail;
  }, [loadDetail]);

  const cancelScheduledDetailRefresh = useCallback(() => {
    if (detailRefreshTimerRef.current !== null) {
      window.clearTimeout(detailRefreshTimerRef.current);
      detailRefreshTimerRef.current = null;
    }
    detailRefreshTargetIdRef.current = null;
  }, []);

  /** Coalesces the repo event and the snapshot that follows one watcher batch without starving bursts. */
  const scheduleDetailRefresh = useCallback(
    (id: string) => {
      if (detailInFlightIdRef.current === id) {
        detailPendingSilentRef.current = true;
        return;
      }
      if (
        detailRefreshTimerRef.current !== null &&
        detailRefreshTargetIdRef.current === id
      ) {
        return;
      }
      cancelScheduledDetailRefresh();
      detailRefreshTargetIdRef.current = id;
      detailRefreshTimerRef.current = window.setTimeout(() => {
        detailRefreshTimerRef.current = null;
        detailRefreshTargetIdRef.current = null;
        if (aliveRef.current && selectedIdRef.current === id) {
          void loadDetailRef.current(id, true);
        }
      }, 120);
    },
    [cancelScheduledDetailRefresh],
  );

  /** Restarts a short-lived row highlight for one repository update. */
  const flashRepository = useCallback((id: string) => {
    const previousTimer = flashTimersRef.current.get(id);
    if (previousTimer !== undefined) {
      window.clearTimeout(previousTimer);
    }

    flashSequenceRef.current += 1;
    const token = flashSequenceRef.current;
    setFlashedRepos((current) => ({ ...current, [id]: token }));

    const timer = window.setTimeout(() => {
      flashTimersRef.current.delete(id);
      setFlashedRepos((current) => {
        if (current[id] !== token) {
          return current;
        }
        const next = { ...current };
        delete next[id];
        return next;
      });
    }, 1_350);
    flashTimersRef.current.set(id, timer);
  }, []);

  const selectRepository = useCallback(
    (id: string | null) => {
      cancelScheduledDetailRefresh();

      if (id === selectedIdRef.current) {
        if (id !== null) {
          void loadDetail(id, true);
        }
        return;
      }

      detailRequestRef.current += 1;
      diffRequestRef.current += 1;
      branchRequestRef.current += 1;
      detailInFlightIdRef.current = null;
      detailPendingSilentRef.current = false;
      pendingDiffReloadRef.current = false;
      pendingBranchDiffReloadRef.current = false;

      selectedIdRef.current = id;
      detailIdRef.current = null;
      detailRef.current = null;
      diffRef.current = null;
      branchDiffRef.current = null;
      if (id === null) {
        filesTabActiveRef.current = true;
      }
      setSelectedId(id);
      setDetail(null);
      setDetailError(null);
      setDetailLoading(false);
      setDiff(null);
      setDiffError(null);
      setDiffLoading(false);
      setBranchDiff(null);
      setBranchError(null);
      setBranchLoading(false);
      modeRef.current = "unstaged";
      setMode("unstaged");
      diffPathRef.current = null;
      setDiffPath(null);
      compareRefRef.current = null;
      setCompareRef(null);

      if (id !== null) {
        void loadDetail(id, false);
      }
    },
    [cancelScheduledDetailRefresh, loadDetail],
  );

  const reloadDetail = useCallback(() => {
    cancelScheduledDetailRefresh();
    const id = selectedIdRef.current;
    if (id !== null) {
      void loadDetail(id, false);
    }
  }, [cancelScheduledDetailRefresh, loadDetail]);

  const applyWorkspaceSnapshot = useCallback(
    (next: WorkspaceSnapshot): boolean => {
      if (next.revision <= workspaceRevisionRef.current) {
        return false;
      }

      workspaceRevisionRef.current = next.revision;
      const previous = acceptedSnapshotRef.current;
      acceptedSnapshotRef.current = next;

      setSnapshot(next);
      setWorkspaceLoading(false);
      setWorkspaceError(null);

      reconcileSettingsRoot(next.root);

      // Authoritative snapshot ordering: command replies and events share one
      // revision. Partial watcher updates keep scannedAt stable and must not
      // reload the selected detail; the repo event already did it.
      const fullRescan =
        previous === null ||
        previous.root !== next.root ||
        previous.scannedAt !== next.scannedAt;
      const activeId = selectedIdRef.current;
      const manualRefresh = manualRefreshPendingRef.current;
      if (fullRescan) {
        manualRefreshPendingRef.current = false;
      }
      if (activeId !== null) {
        const nextRepo = next.repositories.find(
          (repository) => repository.id === activeId,
        );
        if (!nextRepo) {
          cancelScheduledDetailRefresh();
          selectRepository(null);
        } else if (fullRescan) {
          const previousRepo = previous?.repositories.find(
            (repository) => repository.id === activeId,
          );
          if (
            manualRefresh ||
            previous === null ||
            previous.root !== next.root ||
            repositorySummaryChanged(previousRepo, nextRepo)
          ) {
            scheduleDetailRefresh(activeId);
          }
        }
      }

      return true;
    },
    [
      cancelScheduledDetailRefresh,
      reconcileSettingsRoot,
      scheduleDetailRefresh,
      selectRepository,
    ],
  );

  /**
   * Native always follows affected-repository events with an authoritative
   * workspace snapshot, so this handler never mutates the repository list.
   * It only coalesces detail reloads for the selected repository.
   */
  const applyRepositoryUpdate = useCallback(
    (event: RepositoryUpdateEvent) => {
      // Skip radar flash timers while the repository inspector is open so
      // background edits do not trigger extra root re-renders for an unmounted list.
      if (selectedIdRef.current === null) {
        flashRepository(event.repository.id);
      }
      if (selectedIdRef.current === event.repository.id) {
        scheduleDetailRefresh(event.repository.id);
      }
    },
    [flashRepository, scheduleDetailRefresh],
  );

  const applyWatcherStatus = useCallback((status: WatcherStatus) => {
    watcherEventRef.current += 1;
    setWatcher(status);
    setLiveStatus(watcherLiveStatus(status));
  }, []);

  const applyAgents = useCallback((next: ActiveAgents) => {
    agentsEventRef.current += 1;
    setAgents(next);
    setAgentsError(null);
  }, []);

  const applyRemoteSnapshot = useCallback((next: RemoteSnapshot | null) => {
    remoteSnapshotEventRef.current += 1;
    setRemoteSnapshot(next);
  }, []);

  const applyRemoteEvents = useCallback((next: RemoteEventsLog | null) => {
    remoteEventsEventRef.current += 1;
    setRemoteEvents(next);
  }, []);

  useEffect(() => {
    aliveRef.current = true;
    const flashTimers = flashTimersRef.current;
    let disposed = false;
    let unsubscribe: (() => void) | null = null;

    const start = async () => {
      let subscriptionError: string | null = null;
      const settingsEpoch = settingsAppliedRef.current;
      const watcherEpoch = watcherEventRef.current;
      const agentsEpoch = agentsEventRef.current;
      const remoteSnapshotEpoch = remoteSnapshotEventRef.current;
      const remoteEventsEpoch = remoteEventsEventRef.current;

      try {
        const cleanup = await subscribeObservatory({
          onWorkspaceUpdated: (next) => {
            if (!disposed) {
              applyWorkspaceSnapshot(next);
            }
          },
          onRepositoryUpdated: (event) => {
            if (!disposed) {
              applyRepositoryUpdate(event);
            }
          },
          onWatcherStatus: (status) => {
            if (!disposed) {
              applyWatcherStatus(status);
            }
          },
          onSelectRepository: ({ id }) => {
            if (!disposed) {
              selectRepository(id);
            }
          },
          onAgentsUpdated: (next) => {
            if (!disposed) {
              applyAgents(next);
            }
          },
          onRemoteSnapshotUpdated: (next) => {
            if (!disposed) {
              applyRemoteSnapshot(next);
            }
          },
          onRemoteEventsUpdated: (next) => {
            if (!disposed) {
              applyRemoteEvents(next);
            }
          },
        });

        if (disposed) {
          cleanup();
          return;
        }
        unsubscribe = cleanup;
      } catch (error) {
        subscriptionError = errorMessage(error);
        if (disposed) {
          return;
        }
        setLiveStatus("error");
        setActionError(
          `Native event stream unavailable: ${subscriptionError}`,
        );
      }

      void getWorkspace()
        .then((workspace) => {
          if (!disposed) {
            applyWorkspaceSnapshot(workspace);
          }
        })
        .catch((error: unknown) => {
          if (!disposed && acceptedSnapshotRef.current === null) {
            setWorkspaceError(errorMessage(error));
          }
        })
        .finally(() => {
          if (!disposed) {
            setWorkspaceLoading(false);
          }
        });

      const settingsSnapshotRevision =
        acceptedSnapshotRef.current?.revision ?? Number.NEGATIVE_INFINITY;
      void getSettings()
        .then((loadedSettings) => {
          if (disposed || settingsAppliedRef.current !== settingsEpoch) {
            return;
          }
          applySettingsResponse(
            loadedSettings,
            false,
            settingsSnapshotRevision,
          );
        })
        .catch((error: unknown) => {
          if (!disposed && settingsAppliedRef.current === settingsEpoch) {
            setSettingsError(errorMessage(error));
          }
        })
        .finally(() => {
          if (!disposed) {
            setSettingsLoading(false);
          }
        });

      void getAvailableEditors()
        .then((editors) => {
          if (!disposed) {
            setAvailableEditors(editors);
          }
        })
        .catch(() => {
          // Optional native capability; keep empty list on failure.
        });

      void getWatcherStatus()
        .then((status) => {
          if (disposed || watcherEventRef.current !== watcherEpoch) {
            return;
          }
          setWatcher(status);
          if (subscriptionError === null) {
            setLiveStatus(watcherLiveStatus(status));
          }
        })
        .catch(() => {
          if (
            !disposed &&
            watcherEventRef.current === watcherEpoch &&
            subscriptionError === null
          ) {
            setLiveStatus("error");
          }
        });

      // The event subscription is installed first. A newer event always wins
      // over this initial reply, even if the reply resolves later.
      void getActiveAgents()
        .then((next) => {
          if (disposed || agentsEventRef.current !== agentsEpoch) {
            return;
          }
          setAgents(next);
          setAgentsError(null);
        })
        .catch((error: unknown) => {
          if (!disposed && agentsEventRef.current === agentsEpoch) {
            setAgentsError(errorMessage(error));
          }
        });

      void getRemoteSnapshot()
        .then((next) => {
          if (
            disposed ||
            remoteSnapshotEventRef.current !== remoteSnapshotEpoch
          ) {
            return;
          }
          setRemoteSnapshot(next);
        })
        .catch(() => {
          // Optional offline companion cache: keep null silently on failure.
        });

      void getRemoteEvents()
        .then((next) => {
          if (
            disposed ||
            remoteEventsEventRef.current !== remoteEventsEpoch
          ) {
            return;
          }
          setRemoteEvents(next);
        })
        .catch(() => {
          // Optional offline companion journal: keep null silently on failure.
        });
    };

    void start();

    return () => {
      disposed = true;
      aliveRef.current = false;
      workspaceRequestRef.current += 1;
      detailRequestRef.current += 1;
      diffRequestRef.current += 1;
      branchRequestRef.current += 1;
      cancelScheduledDetailRefresh();
      for (const timer of flashTimers.values()) {
        window.clearTimeout(timer);
      }
      flashTimers.clear();
      unsubscribe?.();
    };
  }, [
    applyAgents,
    applyRemoteEvents,
    applyRemoteSnapshot,
    applyRepositoryUpdate,
    applySettingsResponse,
    applyWatcherStatus,
    applyWorkspaceSnapshot,
    cancelScheduledDetailRefresh,
    selectRepository,
  ]);

  const detailRepositoryId = detail?.repository.id ?? null;

  useEffect(() => {
    if (
      selectedId === null ||
      detailRepositoryId === null ||
      mode !== "compare" ||
      compareRef === null
    ) {
      branchRequestRef.current += 1;
      branchDiffRef.current = null;
      pendingBranchDiffReloadRef.current = false;
      setBranchDiff(null);
      setBranchError(null);
      setBranchLoading(false);
      return;
    }

    if (!filesTabActiveRef.current) {
      pendingBranchDiffReloadRef.current = true;
      setBranchLoading(false);
      return;
    }

    const request = branchRequestRef.current + 1;
    branchRequestRef.current = request;
    let cancelled = false;
    if (branchDiffRef.current === null) {
      setBranchLoading(true);
    }
    setBranchError(null);

    void getRepositoryDiff({ id: selectedId, mode: "compare", compareRef })
      .then((result) => {
        if (
          cancelled ||
          !aliveRef.current ||
          branchRequestRef.current !== request
        ) {
          return;
        }
        setBranchDiff((current) => {
          const next = isSameDiffResult(current, result) ? current : result;
          branchDiffRef.current = next;
          return next;
        });
        setBranchLoading(false);
      })
      .catch((error: unknown) => {
        if (
          cancelled ||
          !aliveRef.current ||
          branchRequestRef.current !== request
        ) {
          return;
        }
        setBranchError(errorMessage(error));
        setBranchLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [compareRef, detailRepositoryId, branchDiffRevision, mode, selectedId]);

  useEffect(() => {
    if (
      selectedId === null ||
      detailRepositoryId === null ||
      diffPath === null ||
      (mode === "compare" && compareRef === null)
    ) {
      diffRequestRef.current += 1;
      diffRef.current = null;
      pendingDiffReloadRef.current = false;
      setDiff(null);
      setDiffError(null);
      setDiffLoading(false);
      return;
    }

    if (!filesTabActiveRef.current) {
      pendingDiffReloadRef.current = true;
      setDiffLoading(false);
      return;
    }

    const request = diffRequestRef.current + 1;
    diffRequestRef.current = request;
    let cancelled = false;
    // Stale-while-revalidate: keep the existing diff mounted during background
    // refreshes so scroll position and text selection stay intact.
    if (diffRef.current === null) {
      setDiffLoading(true);
    }
    setDiffError(null);

    void getRepositoryDiff({
      id: selectedId,
      mode,
      filePath: diffPath,
      compareRef: mode === "compare" ? compareRef : null,
    })
      .then((result) => {
        if (
          cancelled ||
          !aliveRef.current ||
          diffRequestRef.current !== request
        ) {
          return;
        }
        setDiff((current) => {
          const next = isSameDiffResult(current, result) ? current : result;
          diffRef.current = next;
          return next;
        });
        setDiffLoading(false);
      })
      .catch((error: unknown) => {
        if (
          cancelled ||
          !aliveRef.current ||
          diffRequestRef.current !== request
        ) {
          return;
        }
        setDiffError(errorMessage(error));
        setDiffLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [compareRef, detailRepositoryId, diffPath, diffRevision, mode, selectedId]);

  useEffect(() => {
    if (
      mode !== "compare" ||
      diffPath === null ||
      branchDiff === null ||
      branchDiff.truncated
    ) {
      return;
    }
    const files = summarizeDiffFiles(branchDiff.patch);
    if (!files.some((file) => file.path === diffPath)) {
      diffPathRef.current = null;
      diffRef.current = null;
      setDiffPath(null);
      setDiff(null);
      setDiffError(null);
      setDiffLoading(false);
    }
  }, [branchDiff, diffPath, mode]);

  const scanRoot = useCallback(
    async (root: string): Promise<boolean> => {
      const trimmed = root.trim();
      if (!trimmed) {
        const message = "Choose a folder to scan.";
        settingsFailureMessageRef.current = message;
        setActionError(message);
        setSettingsError(message);
        return false;
      }

      const request = workspaceRequestRef.current + 1;
      workspaceRequestRef.current = request;
      cancelScheduledDetailRefresh();
      setBusy(true);
      setActionError(null);
      setSettingsError(null);

      try {
        const next = await scanWorkspace(trimmed);
        if (!aliveRef.current) {
          return false;
        }
        applyWorkspaceSnapshot(next);
        return true;
      } catch (error) {
        if (!aliveRef.current || workspaceRequestRef.current !== request) {
          return false;
        }
        const message = errorMessage(error);
        settingsFailureMessageRef.current = message;
        setActionError(message);
        setSettingsError(message);
        return false;
      } finally {
        if (aliveRef.current && workspaceRequestRef.current === request) {
          setBusy(false);
        }
      }
    },
    [applyWorkspaceSnapshot, cancelScheduledDetailRefresh],
  );

  const refresh = useCallback(async (): Promise<boolean> => {
    const request = workspaceRequestRef.current + 1;
    workspaceRequestRef.current = request;
    manualRefreshPendingRef.current = true;
    cancelScheduledDetailRefresh();
    setBusy(true);
    setActionError(null);

    try {
      const next = await refreshWorkspace();
      if (!aliveRef.current) {
        return false;
      }
      applyWorkspaceSnapshot(next);
      return true;
    } catch (error) {
      if (!aliveRef.current || workspaceRequestRef.current !== request) {
        return false;
      }
      setActionError(errorMessage(error));
      manualRefreshPendingRef.current = false;
      return false;
    } finally {
      if (aliveRef.current && workspaceRequestRef.current === request) {
        setBusy(false);
      }
    }
  }, [applyWorkspaceSnapshot, cancelScheduledDetailRefresh]);

  const chooseRoot = useCallback(async (): Promise<boolean> => {
    setActionError(null);
    setSettingsError(null);
    try {
      const root = await chooseDirectory(settingsRef.current?.root ?? null);
      if (!root) {
        return false;
      }
      return await scanRoot(root);
    } catch (error) {
      const message = errorMessage(error);
      settingsFailureMessageRef.current = message;
      setActionError(message);
      setSettingsError(message);
      return false;
    }
  }, [scanRoot]);

  const clearRoot = useCallback((): Promise<boolean> => {
    return enqueueSettingsWrite(async () => {
      cancelScheduledDetailRefresh();
      setSettingsError(null);
      const snapshotRevision =
        acceptedSnapshotRef.current?.revision ?? Number.NEGATIVE_INFINITY;
      try {
        const next = await updateSettingsRequest({ root: null });
        if (!aliveRef.current) {
          return false;
        }
        // The explicit root patch is authoritative for this reply.
        applySettingsResponse(next, true, snapshotRevision);
        clearSettingsFailure();

        try {
          const nextSnapshot = await getWorkspace();
          if (aliveRef.current) {
            // Selection is reconciled only by an accepted snapshot. A stale
            // reply cannot deselect anything; revision ordering decides.
            applyWorkspaceSnapshot(nextSnapshot);
          }
        } catch {
          // The watcher event remains the fallback; the root was persisted.
        }
        return true;
      } catch (error) {
        if (!aliveRef.current) {
          return false;
        }
        const message = errorMessage(error);
        settingsFailureMessageRef.current = message;
        setSettingsError(message);
        setActionError(message);
        return false;
      }
    });
  }, [
    applySettingsResponse,
    applyWorkspaceSnapshot,
    cancelScheduledDetailRefresh,
    clearSettingsFailure,
    enqueueSettingsWrite,
  ]);

  const updateSettings = useCallback(
    (patch: SettingsPatch): Promise<boolean> => {
      return enqueueSettingsWrite(async () => {
        setSettingsError(null);
        const snapshotRevision =
          acceptedSnapshotRef.current?.revision ?? Number.NEGATIVE_INFINITY;
        try {
          const next = await updateSettingsRequest(patch);
          if (!aliveRef.current) {
            return false;
          }
          // Only a snapshot accepted during this request or an explicit root
          // patch may override the reply root.
          applySettingsResponse(next, "root" in patch, snapshotRevision);
          clearSettingsFailure();

          // The backend rescans authoritatively when exclusions change. Its
          // event may arrive after this reply, so recover the committed
          // snapshot explicitly; revision ordering still rejects stale data.
          if (patch.excludedFolders !== undefined) {
            void getWorkspace()
              .then((workspace) => {
                if (aliveRef.current) {
                  applyWorkspaceSnapshot(workspace);
                }
              })
              .catch(() => {
                // The watcher event remains the fallback; settings are saved.
              });
          }
          return true;
        } catch (error) {
          if (!aliveRef.current) {
            return false;
          }
          const message = errorMessage(error);
          settingsFailureMessageRef.current = message;
          setSettingsError(message);
          setActionError(message);
          return false;
        }
      });
    },
    [
      applySettingsResponse,
      applyWorkspaceSnapshot,
      clearSettingsFailure,
      enqueueSettingsWrite,
    ],
  );

  const changeMode = useCallback((next: DiffMode) => {
    if (next === modeRef.current) {
      return;
    }
    modeRef.current = next;
    setMode(next);
    diffRequestRef.current += 1;
    branchRequestRef.current += 1;
    diffRef.current = null;
    branchDiffRef.current = null;
    pendingDiffReloadRef.current = false;
    pendingBranchDiffReloadRef.current = false;
    setDiff(null);
    setDiffError(null);
    setDiffLoading(false);
    setBranchDiff(null);
    setBranchError(null);
    setBranchLoading(false);

    if (next === "compare") {
      const currentDetail = detailRef.current;
      const refs = currentDetail?.refs ?? [];
      const currentRef = compareRefRef.current;
      const nextRef =
        currentRef !== null && refs.includes(currentRef)
          ? currentRef
          : defaultCompareRefFor(
              refs,
              currentDetail?.repository.branch ?? "",
              currentDetail?.repository.upstream ?? null,
            );

      compareRefRef.current = nextRef;
      setCompareRef(nextRef);
      diffPathRef.current = null;
      setDiffPath(null);
      setBranchLoading(filesTabActiveRef.current && nextRef !== null);
      return;
    }

    const nextPath = firstPathForMode(detailRef.current?.files ?? [], next);
    diffPathRef.current = nextPath;
    setDiffPath(nextPath);
    setDiffLoading(filesTabActiveRef.current && nextPath !== null);
  }, []);

  const selectFile = useCallback((path: string | null) => {
    if (path === diffPathRef.current) {
      return;
    }
    diffRequestRef.current += 1;
    diffPathRef.current = path;
    diffRef.current = null;
    pendingDiffReloadRef.current = false;
    setDiffPath(path);
    setDiff(null);
    setDiffError(null);
    setDiffLoading(filesTabActiveRef.current && path !== null);
  }, []);

  const changeCompareRef = useCallback((ref: string) => {
    if (ref === compareRefRef.current) {
      return;
    }
    compareRefRef.current = ref;
    setCompareRef(ref);
    if (modeRef.current === "compare") {
      diffRequestRef.current += 1;
      branchRequestRef.current += 1;
      diffPathRef.current = null;
      diffRef.current = null;
      branchDiffRef.current = null;
      pendingDiffReloadRef.current = false;
      pendingBranchDiffReloadRef.current = false;
      setDiffPath(null);
      setDiff(null);
      setDiffError(null);
      setDiffLoading(false);
      setBranchDiff(null);
      setBranchError(null);
      setBranchLoading(filesTabActiveRef.current);
    }
  }, []);

  const retryDiff = useCallback(() => {
    if (modeRef.current === "compare") {
      setBranchDiffRevision((revision) => revision + 1);
    }
    if (diffPathRef.current !== null) {
      setDiffRevision((revision) => revision + 1);
    }
  }, []);

  const openFinder = useCallback(async (path: string) => {
    setActionError(null);
    try {
      await openInFinder(path);
    } catch (error) {
      setActionError(errorMessage(error));
    }
  }, []);

  const openTerminal = useCallback(async (path: string): Promise<boolean> => {
    setActionError(null);
    try {
      await openInTerminal(path);
      return true;
    } catch (error) {
      setActionError(errorMessage(error));
      return false;
    }
  }, []);

  const openEditor = useCallback(async (path: string) => {
    setActionError(null);
    try {
      await openInEditor(path);
    } catch (error) {
      setActionError(errorMessage(error));
    }
  }, []);

  const focusSession = useCallback(async (blockId: number): Promise<boolean> => {
    setActionError(null);
    try {
      await focusAgentSessionRequest(blockId);
      return true;
    } catch (error) {
      setActionError(errorMessage(error));
      return false;
    }
  }, []);

  /** Palette-owned failures are surfaced there, not in the global banner. */
  const launchPlaybook = useCallback(
    (request: LaunchPlaybookRequest): Promise<void> =>
      launchAgentPlaybook(request),
    [],
  );

  const dismissActionError = useCallback(() => {
    setActionError(null);
  }, []);

  return {
    snapshot,
    workspaceLoading,
    workspaceError,
    busy,
    actionError,
    selectedId,
    detail,
    detailVersion,
    detailLoading,
    detailError,
    mode,
    diffPath,
    compareRef,
    view,
    diff,
    diffLoading,
    diffError,
    branchDiff,
    branchLoading,
    branchError,
    settings,
    settingsLoading,
    settingsError,
    settingsBusy,
    availableEditors,
    watcher,
    liveStatus:
      liveStatus === "error"
        ? "error"
        : settings?.watchWorkspace === false
          ? "paused"
          : liveStatus,
    agents,
    agentsError,
    remoteSnapshot,
    remoteEvents,
    flashedRepos,
    setView,
    setFilesTabActive,
    selectRepository,
    reloadDetail,
    chooseRoot,
    scanRoot,
    refresh,
    clearRoot,
    updateSettings,
    changeMode,
    selectFile,
    changeCompareRef,
    retryDiff,
    openFinder,
    openTerminal,
    openEditor,
    focusSession,
    launchPlaybook,
    dismissActionError,
    reportActionError,
  };
}
