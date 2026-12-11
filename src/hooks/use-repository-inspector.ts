import { useCallback, useEffect, useRef, useState } from "react";

import type {
  DiffMode,
  DiffResult,
  RepositoryDetail,
  WorkspaceSnapshot,
} from "@/lib/contracts";
import { summarizeDiffFiles, type DiffView } from "@/lib/diff";
import { defaultModeFor, firstPathForMode } from "@/lib/format";
import {
  defaultCompareRefFor,
  isSameDiffResult,
  reconcileSameRepoDetail,
  repositorySummaryChanged,
} from "@/lib/live-refresh";
import {
  errorMessage,
  getRepositoryDetail,
  getRepositoryDiff,
} from "@/lib/tauri-api";

export type RepositoryInspectorController = {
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
  setView: (view: DiffView) => void;
  setFilesTabActive: (active: boolean) => void;
  selectRepository: (id: string | null) => void;
  reloadDetail: () => void;
  changeMode: (mode: DiffMode) => void;
  selectFile: (path: string | null) => void;
  changeCompareRef: (ref: string) => void;
  retryDiff: () => void;
  cancelScheduledDetailRefresh: () => void;
  hasSelectedRepository: () => boolean;
  handleRepositoryEvent: (id: string) => void;
  handleWorkspaceSnapshot: (
    previous: WorkspaceSnapshot | null,
    next: WorkspaceSnapshot,
    manualRefresh: boolean,
  ) => void;
};

/**
 * Owns inspected-repository detail, diff mode/selection, stale-while-revalidate
 * diff loading, and single-flight coalesced live refreshes independently from
 * the workspace radar controller.
 */
export function useRepositoryInspector(): RepositoryInspectorController {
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

  const aliveRef = useRef(true);
  const detailRequestRef = useRef(0);
  const diffRequestRef = useRef(0);
  const branchRequestRef = useRef(0);
  const detailRefreshTimerRef = useRef<number | null>(null);
  const detailRefreshTargetIdRef = useRef<string | null>(null);
  const detailInFlightIdRef = useRef<string | null>(null);
  const detailPendingSilentRef = useRef(false);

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
  const loadDetailRef = useRef<
    (id: string, silent: boolean) => Promise<void>
  >(async () => {});

  const cancelScheduledDetailRefresh = useCallback(() => {
    if (detailRefreshTimerRef.current !== null) {
      window.clearTimeout(detailRefreshTimerRef.current);
      detailRefreshTimerRef.current = null;
    }
    detailRefreshTargetIdRef.current = null;
  }, []);

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      detailRequestRef.current += 1;
      diffRequestRef.current += 1;
      branchRequestRef.current += 1;
      cancelScheduledDetailRefresh();
    };
  }, [cancelScheduledDetailRefresh]);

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
          if (detailPendingSilentRef.current && selectedIdRef.current === id) {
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

  /** Coalesces the repo event and snapshot without starving bursts. */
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

  const hasSelectedRepository = useCallback(
    () => selectedIdRef.current !== null,
    [],
  );

  const handleRepositoryEvent = useCallback(
    (id: string) => {
      if (selectedIdRef.current === id) {
        scheduleDetailRefresh(id);
      }
    },
    [scheduleDetailRefresh],
  );

  const handleWorkspaceSnapshot = useCallback(
    (
      previous: WorkspaceSnapshot | null,
      next: WorkspaceSnapshot,
      manualRefresh: boolean,
    ) => {
      const fullRescan =
        previous === null ||
        previous.root !== next.root ||
        previous.scannedAt !== next.scannedAt;
      const activeId = selectedIdRef.current;
      if (activeId === null) {
        return;
      }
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
    },
    [cancelScheduledDetailRefresh, scheduleDetailRefresh, selectRepository],
  );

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

  return {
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
    setView,
    setFilesTabActive,
    selectRepository,
    reloadDetail,
    changeMode,
    selectFile,
    changeCompareRef,
    retryDiff,
    cancelScheduledDetailRefresh,
    hasSelectedRepository,
    handleRepositoryEvent,
    handleWorkspaceSnapshot,
  };
}
