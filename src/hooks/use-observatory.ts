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
import type { DiffView } from "@/lib/diff";
import { detectCiFailureShift, type CiFailureShift } from "@/lib/remote";
import {
  chooseDirectory,
  errorMessage,
  focusAgentSession as focusAgentSessionRequest,
  getActiveAgents,
  getAvailableEditors,
  getRemoteEvents,
  getRemoteSnapshot,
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
import { useRepositoryInspector } from "@/hooks/use-repository-inspector";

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
  ciFailureShifts: Readonly<Record<string, CiFailureShift>>;
  sessionStartedAtMs: number;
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
  const inspector = useRepositoryInspector();
  const {
    cancelScheduledDetailRefresh,
    handleRepositoryEvent,
    handleWorkspaceSnapshot,
    hasSelectedRepository,
    selectRepository,
  } = inspector;

  const [snapshot, setSnapshot] = useState<WorkspaceSnapshot | null>(null);
  const [workspaceLoading, setWorkspaceLoading] = useState(true);
  const [workspaceError, setWorkspaceError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);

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
  const [ciFailureShifts, setCiFailureShifts] = useState<
    Readonly<Record<string, CiFailureShift>>
  >({});
  const [sessionStartedAtMs] = useState<number>(() => Date.now());
  const [flashedRepos, setFlashedRepos] = useState<
    Readonly<Record<string, number>>
  >({});

  const aliveRef = useRef(true);
  const flashTimersRef = useRef(new Map<string, number>());
  const flashSequenceRef = useRef(0);
  const workspaceRequestRef = useRef(0);
  const settingsQueueRef = useRef<Promise<void>>(Promise.resolve());
  const pendingSettingsWritesRef = useRef(0);
  const settingsAppliedRef = useRef(0);
  const settingsFailureMessageRef = useRef<string | null>(null);
  const watcherEventRef = useRef(0);
  const agentsEventRef = useRef(0);
  const remoteSnapshotEventRef = useRef(0);
  const previousRemoteSnapshotRef = useRef<RemoteSnapshot | null>(null);
  const remoteEventsEventRef = useRef(0);
  const workspaceRevisionRef = useRef(Number.NEGATIVE_INFINITY);
  const acceptedSnapshotRef = useRef<WorkspaceSnapshot | null>(null);
  const manualRefreshPendingRef = useRef(false);
  const settingsRef = useRef<Settings | null>(null);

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
        accepted !== null && accepted.revision > snapshotRevisionAtStart;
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
        if (aliveRef.current && pendingSettingsWritesRef.current === 0) {
          setSettingsBusy(false);
        }
      });
    },
    [],
  );

  const reportActionError = useCallback((message: string) => {
    setActionError(message);
  }, []);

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

      const fullRescan =
        previous === null ||
        previous.root !== next.root ||
        previous.scannedAt !== next.scannedAt;
      const manualRefresh = manualRefreshPendingRef.current;
      if (fullRescan) {
        manualRefreshPendingRef.current = false;
      }
      handleWorkspaceSnapshot(previous, next, manualRefresh);

      return true;
    },
    [handleWorkspaceSnapshot, reconcileSettingsRoot],
  );

  /**
   * Native always follows affected-repository events with an authoritative
   * workspace snapshot, so this handler never mutates the repository list.
   * It only flashes radar rows when visible and coalesces selected-detail reloads.
   */
  const applyRepositoryUpdate = useCallback(
    (event: RepositoryUpdateEvent) => {
      if (!hasSelectedRepository()) {
        flashRepository(event.repository.id);
      }
      handleRepositoryEvent(event.repository.id);
    },
    [flashRepository, handleRepositoryEvent, hasSelectedRepository],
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

  const commitRemoteSnapshot = useCallback((next: RemoteSnapshot | null) => {
    const previous = previousRemoteSnapshotRef.current;
    previousRemoteSnapshotRef.current = next;
    setRemoteSnapshot(next);
    if (!next) {
      setCiFailureShifts({});
      return;
    }
    if (!previous) {
      return;
    }
    const detectedAt = next.generatedAt || new Date().toISOString();
    setCiFailureShifts((current) => {
      let mutated = false;
      const updated: Record<string, CiFailureShift> = { ...current };
      for (const [repoId, nextRepo] of Object.entries(next.repositories)) {
        const status = nextRepo.forge?.defaultBranchCi?.status;
        if (status !== "failed") {
          if (repoId in updated) {
            delete updated[repoId];
            mutated = true;
          }
          continue;
        }
        const shift = detectCiFailureShift(
          previous.repositories[repoId],
          nextRepo,
          detectedAt,
        );
        if (shift) {
          updated[repoId] = shift;
          mutated = true;
        }
      }
      for (const repoId of Object.keys(updated)) {
        if (!(repoId in next.repositories)) {
          delete updated[repoId];
          mutated = true;
        }
      }
      return mutated ? updated : current;
    });
  }, []);

  const applyRemoteSnapshot = useCallback(
    (next: RemoteSnapshot | null) => {
      remoteSnapshotEventRef.current += 1;
      commitRemoteSnapshot(next);
    },
    [commitRemoteSnapshot],
  );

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
          commitRemoteSnapshot(next);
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
    commitRemoteSnapshot,
    selectRepository,
  ]);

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
        applySettingsResponse(next, true, snapshotRevision);
        clearSettingsFailure();

        try {
          const nextSnapshot = await getWorkspace();
          if (aliveRef.current) {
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
          applySettingsResponse(next, "root" in patch, snapshotRevision);
          clearSettingsFailure();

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
    selectedId: inspector.selectedId,
    detail: inspector.detail,
    detailVersion: inspector.detailVersion,
    detailLoading: inspector.detailLoading,
    detailError: inspector.detailError,
    mode: inspector.mode,
    diffPath: inspector.diffPath,
    compareRef: inspector.compareRef,
    view: inspector.view,
    diff: inspector.diff,
    diffLoading: inspector.diffLoading,
    diffError: inspector.diffError,
    branchDiff: inspector.branchDiff,
    branchLoading: inspector.branchLoading,
    branchError: inspector.branchError,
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
    ciFailureShifts,
    sessionStartedAtMs,
    flashedRepos,
    setView: inspector.setView,
    setFilesTabActive: inspector.setFilesTabActive,
    selectRepository: inspector.selectRepository,
    reloadDetail: inspector.reloadDetail,
    chooseRoot,
    scanRoot,
    refresh,
    clearRoot,
    updateSettings,
    changeMode: inspector.changeMode,
    selectFile: inspector.selectFile,
    changeCompareRef: inspector.changeCompareRef,
    retryDiff: inspector.retryDiff,
    openFinder,
    openTerminal,
    openEditor,
    focusSession,
    launchPlaybook,
    dismissActionError,
    reportActionError,
  };
}
