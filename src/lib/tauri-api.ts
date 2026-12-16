import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";

import type {
  ActiveAgents,
  CarbonDiffResult,
  CommitDetail,
  CommitGraphPage,
  CommitGraphScope,
  DemoLaunchView,
  DemoReadyPayload,
  DiffMode,
  DiffResult,
  DirectoryListing,
  FilePreview,
  InstalledEditor,
  LaunchPlaybookRequest,
  RemoteEventsLog,
  RemoteSnapshot,
  RepositoryDetail,
  RepositoryUpdateEvent,
  SelectRepositoryEvent,
  Settings,
  SettingsPatch,
  WatcherStatus,
  WorkspaceSnapshot,
} from "@/lib/contracts";

/** Converts an IPC rejection or transport failure into a user-facing message. */
export function errorMessage(error: unknown): string {
  if (typeof error === "string" && error.trim().length > 0) {
    return error;
  }
  if (error instanceof Error && error.message.trim().length > 0) {
    return error.message;
  }
  if (typeof error === "object" && error !== null && "message" in error) {
    const message = error.message;
    if (typeof message === "string" && message.trim().length > 0) {
      return message;
    }
  }
  return "Unknown error.";
}

async function call<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw new Error(errorMessage(error));
  }
}

export function getWorkspace(): Promise<WorkspaceSnapshot> {
  return call<WorkspaceSnapshot>("get_workspace");
}

export function scanWorkspace(root: string): Promise<WorkspaceSnapshot> {
  return call<WorkspaceSnapshot>("scan_workspace", { root });
}

export function refreshWorkspace(): Promise<WorkspaceSnapshot> {
  return call<WorkspaceSnapshot>("refresh_workspace");
}

export function getRepositoryDetail(id: string): Promise<RepositoryDetail> {
  return call<RepositoryDetail>("get_repository_detail", { id });
}

export type DiffRequest = {
  id: string;
  mode: DiffMode;
  filePath?: string | null;
  compareRef?: string | null;
};

export function getRepositoryDiff({
  id,
  mode,
  filePath = null,
  compareRef = null,
}: DiffRequest): Promise<DiffResult> {
  return call<DiffResult>("get_repository_diff", {
    id,
    mode,
    filePath,
    compareRef,
  });
}

export function getCommitGraph({
  id,
  scope = "all",
  limit = 80,
}: {
  id: string;
  scope?: CommitGraphScope;
  limit?: number;
}): Promise<CommitGraphPage> {
  return call<CommitGraphPage>("get_commit_graph", {
    id,
    scope,
    limit,
  });
}

export function getCommitDetail(
  id: string,
  hash: string,
): Promise<CommitDetail> {
  return call<CommitDetail>("get_commit_detail", {
    id,
    hash,
  });
}

export function getCommitFileDiff({
  id,
  hash,
  filePath,
  previousPath = null,
}: {
  id: string;
  hash: string;
  filePath: string;
  previousPath?: string | null;
}): Promise<DiffResult> {
  return call<DiffResult>("get_commit_file_diff", {
    id,
    hash,
    filePath,
    previousPath,
  });
}

export function getStashDiff(id: string, index: number): Promise<DiffResult> {
  return call<DiffResult>("get_stash_diff", { id, index });
}

export function getCarbonDiff(
  id: string,
  filePath: string,
): Promise<CarbonDiffResult> {
  return call<CarbonDiffResult>("get_carbon_diff", { id, filePath });
}

export function listRepositoryDirectory(
  id: string,
  dirPath: string | null = null,
): Promise<DirectoryListing> {
  return call<DirectoryListing>("list_repository_directory", {
    id,
    dirPath,
  });
}

export function readRepositoryFile(
  id: string,
  filePath: string,
): Promise<FilePreview> {
  return call<FilePreview>("read_repository_file", {
    id,
    filePath,
  });
}

export function getSettings(): Promise<Settings> {
  return call<Settings>("get_settings");
}

export function updateSettings(patch: SettingsPatch): Promise<Settings> {
  return call<Settings>("update_settings", { patch });
}

/** Restores the watcher state that may predate the frontend subscription. */
export function getWatcherStatus(): Promise<WatcherStatus> {
  return call<WatcherStatus>("get_watcher_status");
}

export function openInFinder(path: string): Promise<void> {
  return call<void>("open_in_finder", { path });
}

/** Current Tern registry; restored after the agents event subscription. */
export function getActiveAgents(): Promise<ActiveAgents> {
  return call<ActiveAgents>("get_active_agents");
}

/** Optional offline companion cache (`remote-snapshot.json`), or null when unavailable. */
export function getRemoteSnapshot(): Promise<RemoteSnapshot | null> {
  return call<RemoteSnapshot | null>("get_remote_snapshot");
}

/** Optional bounded offline companion transition log (`remote-events.json`), or null when unavailable. */
export function getRemoteEvents(): Promise<RemoteEventsLog | null> {
  return call<RemoteEventsLog | null>("get_remote_events");
}

export function focusAgentSession(blockId: number): Promise<void> {
  return call<void>("focus_agent_session", { blockId });
}

export function launchAgentPlaybook({
  repositoryId,
  playbook,
  harness = "omp",
  customPrompt,
}: LaunchPlaybookRequest): Promise<void> {
  return call<void>("launch_agent_playbook", {
    repositoryId: repositoryId ?? null,
    playbook,
    harness,
    customPrompt: customPrompt ?? null,
  });
}

export function openInTerminal(path: string): Promise<void> {
  return call<void>("open_in_terminal", { path });
}

export function openInEditor(path: string): Promise<void> {
  return call<void>("open_in_editor", { path });
}

export function getAvailableEditors(): Promise<InstalledEditor[]> {
  return call<InstalledEditor[]>("get_available_editors");
}

export function getDemoLaunch(): Promise<DemoLaunchView | null> {
  return call<DemoLaunchView | null>("get_demo_launch");
}

export function reportDemoReady(payload: DemoReadyPayload): Promise<void> {
  return call<void>("report_demo_ready", { payload });
}

/** Native directory chooser; resolves null when the user cancels. */
export async function chooseDirectory(
  defaultPath?: string | null,
): Promise<string | null> {
  try {
    const selection = await open({
      directory: true,
      multiple: false,
      title: "Choose the projects root",
      defaultPath: defaultPath ?? undefined,
    });
    return typeof selection === "string" ? selection : null;
  } catch (error) {
    throw new Error(errorMessage(error));
  }
}

export type ObservatoryEventHandlers = {
  onWorkspaceUpdated: (snapshot: WorkspaceSnapshot) => void;
  onRepositoryUpdated: (event: RepositoryUpdateEvent) => void;
  onWatcherStatus: (status: WatcherStatus) => void;
  onSelectRepository: (event: SelectRepositoryEvent) => void;
  onAgentsUpdated: (agents: ActiveAgents) => void;
  onRemoteSnapshotUpdated: (snapshot: RemoteSnapshot | null) => void;
  onRemoteEventsUpdated: (events: RemoteEventsLog | null) => void;
};

/**
 * Subscribes to every native event and resolves only once all listeners are
 * installed, so an initial snapshot cannot miss an event by racing the
 * subscription. The returned function is safe to call before or after the
 * promise settles.
 */
export async function subscribeObservatory(
  handlers: ObservatoryEventHandlers,
): Promise<() => void> {
  let disposed = false;
  const unlisteners: UnlistenFn[] = [];

  const register = async <T>(
    eventName: string,
    handle: (payload: T) => void,
  ): Promise<void> => {
    const unlisten = await listen<T>(eventName, (event) => {
      if (!disposed) {
        handle(event.payload);
      }
    });
    if (disposed) {
      unlisten();
    } else {
      unlisteners.push(unlisten);
    }
  };

  try {
    await Promise.all([
      register("observatory:workspace-updated", handlers.onWorkspaceUpdated),
      register("observatory:repo-updated", handlers.onRepositoryUpdated),
      register("observatory:watcher-status", handlers.onWatcherStatus),
      register("observatory:select-repo", handlers.onSelectRepository),
      register("observatory:agents-updated", handlers.onAgentsUpdated),
      register(
        "observatory:remote-snapshot-updated",
        handlers.onRemoteSnapshotUpdated,
      ),
      register(
        "observatory:remote-events-updated",
        handlers.onRemoteEventsUpdated,
      ),
    ]);
  } catch (error) {
    disposed = true;
    for (const unlisten of unlisteners.splice(0)) {
      unlisten();
    }
    throw new Error(errorMessage(error));
  }

  return () => {
    disposed = true;
    for (const unlisten of unlisteners.splice(0)) {
      unlisten();
    }
  };
}

/** Subscribes to native main-window visibility/minimize transitions so idle animations pause. */
export async function subscribeWindowActive(
  onActiveChange: (active: boolean) => void,
): Promise<() => void> {
  let disposed = false;
  const unlisten = await listen<boolean>(
    "observatory:window-active",
    (event) => {
      if (!disposed) {
        onActiveChange(Boolean(event.payload));
      }
    },
  );
  if (disposed) {
    unlisten();
    return () => {};
  }
  return () => {
    disposed = true;
    unlisten();
  };
}
