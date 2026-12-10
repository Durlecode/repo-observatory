import { useEffect, useRef, useState } from "react";

import type { RadarFilter } from "@/lib/activity";
import type {
  DemoLaunchView,
  DiffMode,
  InspectorTab,
  RepositoryDetail,
  RepositorySummary,
  SettingsPatch,
} from "@/lib/contracts";
import { getDemoLaunch, reportDemoReady } from "@/lib/tauri-api";

const RADAR_FILTERS = new Set<RadarFilter>([
  "all",
  "active",
  "modified",
  "agents",
  "needsAlignment",
  "conflicts",
]);

function isRadarFilter(value: string | null): value is RadarFilter {
  return value !== null && RADAR_FILTERS.has(value as RadarFilter);
}

function findRepositoryByName(
  repositories: readonly RepositorySummary[],
  name: string,
): RepositorySummary | null {
  const needle = name.trim().toLowerCase();
  return (
    repositories.find((repo) => repo.name.toLowerCase() === needle) ?? null
  );
}

export type DemoTabOverride = {
  repoId: string;
  tab: InspectorTab;
  filePath?: string | null;
};

type DemoPhase =
  | "idle"
  | "workspace_applied"
  | "detail_applied"
  | "modal_applied"
  | "ready";

type UseDemoLaunchArgs = {
  snapshotReady: boolean;
  repositories: readonly RepositorySummary[];
  settingsBusy: boolean;
  selectedId: string | null;
  detail: RepositoryDetail | null;
  detailLoading: boolean;
  diffMode: DiffMode;
  diffPath: string | null;
  diffLoading: boolean;
  branchLoading: boolean;
  paletteOpen: boolean;
  settingsOpen: boolean;
  remoteChangesOpen: boolean;
  remoteSnapshotReady: boolean;
  remoteEventsReady: boolean;
  updateSettings: (patch: SettingsPatch) => Promise<boolean>;
  setRadarFilter: (filter: RadarFilter) => void;
  setActiveGroupId: (id: string | null) => void;
  selectRepository: (id: string) => void;
  changeMode: (mode: DiffMode) => void;
  selectFile: (path: string | null) => void;
  openPalette: (targetId?: string | null) => void;
  setSettingsOpen: (open: boolean) => void;
  setRemoteChangesOpen: (open: boolean) => void;
};

/**
 * Applies an opt-in isolated demo launch (`REPO_OBSERVATORY_DEMO_*`) once the
 * initial workspace scan settles, then signals readiness to the native backend.
 * Inactive during normal launches.
 */
export function useDemoLaunch({
  snapshotReady,
  repositories,
  settingsBusy,
  selectedId,
  detail,
  detailLoading,
  diffMode,
  diffPath,
  diffLoading,
  branchLoading,
  paletteOpen,
  settingsOpen,
  remoteChangesOpen,
  remoteSnapshotReady,
  remoteEventsReady,
  updateSettings,
  setRadarFilter,
  setActiveGroupId,
  selectRepository,
  changeMode,
  selectFile,
  openPalette,
  setSettingsOpen,
  setRemoteChangesOpen,
}: UseDemoLaunchArgs): DemoTabOverride | null {
  const [demo, setDemo] = useState<DemoLaunchView | null>(null);
  const [phase, setPhase] = useState<DemoPhase>("idle");
  const [forcedTab, setForcedTab] = useState<DemoTabOverride | null>(null);
  const [pinPending, setPinPending] = useState(false);
  const reportedRef = useRef(false);

  useEffect(() => {
    let cancelled = false;
    void getDemoLaunch()
      .then((loaded) => {
        if (!cancelled && loaded !== null) {
          setDemo(loaded);
        }
      })
      .catch(() => {
        // Normal launches do not require demo launch metadata.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const targetRepo =
    demo && demo.repo ? findRepositoryByName(repositories, demo.repo) : null;

  useEffect(() => {
    if (!demo || !snapshotReady || phase !== "idle") {
      return;
    }
    setPhase("workspace_applied");

    if (isRadarFilter(demo.radarFilter)) {
      setRadarFilter(demo.radarFilter);
    }

    if (demo.group) {
      setActiveGroupId(demo.group);
    }

    if (demo.pinRepos.length > 0) {
      const pinnedIds = demo.pinRepos
        .map((name) => findRepositoryByName(repositories, name)?.id ?? null)
        .filter((id): id is string => id !== null);
      if (pinnedIds.length > 0) {
        setPinPending(true);
        void updateSettings({ pinnedRepos: pinnedIds }).finally(() => {
          setPinPending(false);
        });
      }
    }

    if (targetRepo) {
      if (demo.tab) {
        setForcedTab({
          repoId: targetRepo.id,
          tab: demo.tab,
          filePath: demo.tab === "tree" ? demo.filePath : null,
        });
      }
      selectRepository(targetRepo.id);
    }
  }, [
    demo,
    phase,
    repositories,
    selectRepository,
    setActiveGroupId,
    setRadarFilter,
    snapshotReady,
    targetRepo,
    updateSettings,
  ]);

  const detailMatchesTarget =
    targetRepo === null ||
    (selectedId === targetRepo.id &&
      detail !== null &&
      detail.repository.id === targetRepo.id &&
      !detailLoading);

  useEffect(() => {
    if (
      !demo ||
      phase !== "workspace_applied" ||
      pinPending ||
      settingsBusy ||
      !detailMatchesTarget
    ) {
      return;
    }
    setPhase("detail_applied");

    if (targetRepo !== null) {
      if (demo.diffMode && demo.diffMode !== diffMode) {
        changeMode(demo.diffMode);
      }
      if (demo.tab !== "tree" && demo.filePath && demo.filePath !== diffPath) {
        selectFile(demo.filePath);
      }
    }
  }, [
    changeMode,
    demo,
    detailMatchesTarget,
    diffMode,
    diffPath,
    phase,
    pinPending,
    selectFile,
    settingsBusy,
    targetRepo,
  ]);

  useEffect(() => {
    if (
      !demo ||
      phase !== "detail_applied" ||
      pinPending ||
      settingsBusy ||
      !detailMatchesTarget ||
      diffLoading ||
      branchLoading
    ) {
      return;
    }
    setPhase("modal_applied");

    if (demo.openPalette && !paletteOpen) {
      openPalette(targetRepo?.id ?? null);
    } else if (demo.openSettings && !settingsOpen) {
      setSettingsOpen(true);
    } else if (demo.openRemoteChanges && !remoteChangesOpen) {
      setRemoteChangesOpen(true);
    }
  }, [
    branchLoading,
    demo,
    detailMatchesTarget,
    diffLoading,
    openPalette,
    paletteOpen,
    phase,
    pinPending,
    remoteChangesOpen,
    setRemoteChangesOpen,
    setSettingsOpen,
    settingsBusy,
    settingsOpen,
    targetRepo,
  ]);

  useEffect(() => {
    if (
      !demo ||
      phase !== "modal_applied" ||
      reportedRef.current ||
      pinPending ||
      settingsBusy ||
      !detailMatchesTarget ||
      diffLoading ||
      branchLoading
    ) {
      return;
    }
    if (demo.openPalette && !paletteOpen) {
      return;
    }
    if (demo.openSettings && !settingsOpen) {
      return;
    }
    if (demo.openRemoteChanges && (!remoteChangesOpen || !remoteEventsReady)) {
      return;
    }
    if (demo.tab === "remote" && !remoteSnapshotReady) {
      return;
    }

    // Use a short timer rather than requestAnimationFrame so background
    // macOS WebViews do not stall readiness under App Nap throttling.
    const timer = window.setTimeout(() => {
      if (reportedRef.current) {
        return;
      }
      reportedRef.current = true;
      setPhase("ready");
      void reportDemoReady({
        ready: true,
        preset: demo.preset,
        windowTitle: demo.windowTitle,
        repoCount: repositories.length,
        selectedRepo: targetRepo?.name ?? null,
        activeTab: forcedTab?.tab ?? demo.tab,
        paletteOpen,
        settingsOpen,
        remoteChangesOpen,
      }).catch(() => {
        // Non-fatal in interactive sessions without a ready file.
      });
    }, 150);

    return () => {
      window.clearTimeout(timer);
    };
  }, [
    branchLoading,
    demo,
    detailMatchesTarget,
    diffLoading,
    forcedTab,
    paletteOpen,
    phase,
    pinPending,
    remoteChangesOpen,
    remoteEventsReady,
    remoteSnapshotReady,
    repositories.length,
    settingsBusy,
    settingsOpen,
    targetRepo,
  ]);

  return forcedTab;
}
