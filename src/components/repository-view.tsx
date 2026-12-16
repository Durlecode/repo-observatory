import { memo, useCallback, useEffect, useState } from "react";
import { AlertCircleIcon, TriangleAlertIcon } from "lucide-react";

import { BranchList } from "@/components/branch-list";
import { CommitGraphView } from "@/components/commit-graph-view";
import { RemotePanel } from "@/components/remote-panel";
import {
  StashesSection,
  SubmodulesSection,
  WorktreesSection,
} from "@/components/repository-collapsible-sections";
import { RepositoryFilesPane } from "@/components/repository-files-pane";
import { RepositoryInspectorHeader } from "@/components/repository-inspector-header";
import { TreeViewer } from "@/components/tree-viewer";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import type {
  ActiveAgentSession,
  DiffMode,
  DiffResult,
  HostHealth,
  InspectorTab,
  RemoteEvent,
  RepoGroup,
  RepoRemoteSnapshot,
  RepositoryDetail,
} from "@/lib/contracts";
import type { DiffView } from "@/lib/diff";
import type { CiFailureShift } from "@/lib/remote";

const EMPTY_STRING_LIST: readonly string[] = [];

export const RepositoryView = memo(function RepositoryView({
  root = null,
  detail,
  detailVersion = 0,
  detailLoading,
  detailError,
  now,
  sessionStartedAtMs,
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
  onFilesTabActiveChange,
  onRetry,
  onClose,
  onRefresh,
  onOpenFinder,
  onOpenTerminal,
  onOpenEditor,
  editorLabel,
  agentSessions,
  remoteRepo,
  remoteHostHealth,
  remoteGeneratedAt,
  remoteEvents = [],
  ciFailureShift = null,
  pinned,
  pinDisabled = false,
  groups = [],
  linkedSubmoduleRelPaths = EMPTY_STRING_LIST,
  groupsDisabled = false,
  onTogglePin,
  onToggleGroupMembership,
  onCreateGroupWithRepos,
  onOpenPalette,
  onFocusAgentSession,
  onSelectRepository,
  forcedTab = null,
  preferredTab = null,
}: {
  root?: string | null;
  detail: RepositoryDetail;
  detailVersion?: number;
  detailLoading: boolean;
  detailError: string | null;
  now: number;
  sessionStartedAtMs: number;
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
  onFilesTabActiveChange?: (active: boolean) => void;
  onRetry: () => void;
  onClose: () => void;
  onRefresh: () => void;
  onOpenFinder: (path: string) => void;
  onOpenTerminal: (path: string) => void;
  onOpenEditor: (path: string) => void;
  editorLabel: string;
  agentSessions: readonly ActiveAgentSession[];
  remoteRepo?: RepoRemoteSnapshot;
  remoteHostHealth?: HostHealth;
  remoteGeneratedAt?: string;
  remoteEvents?: readonly RemoteEvent[];
  ciFailureShift?: CiFailureShift | null;
  pinned: boolean;
  pinDisabled?: boolean;
  groups?: readonly RepoGroup[];
  linkedSubmoduleRelPaths?: readonly string[];
  groupsDisabled?: boolean;
  onTogglePin: (id: string) => Promise<boolean>;
  onToggleGroupMembership?: (
    groupId: string,
    relativePath: string,
  ) => Promise<boolean>;
  onCreateGroupWithRepos?: (repos: string[]) => void;
  onOpenPalette: (id: string, trigger?: HTMLElement | null) => void;
  onFocusAgentSession: (blockId: number) => void;
  onSelectRepository?: (id: string) => void;
  forcedTab?: {
    repoId: string;
    tab: InspectorTab;
    filePath?: string | null;
  } | null;
  preferredTab?: { repoId: string; tab: InspectorTab; token: number } | null;
}) {
  const repository = detail.repository;
  const worktrees = repository.worktrees ?? [];
  const submodules = detail.submodules ?? [];
  const localBranches = detail.branches ?? [];

  const [tabSelection, setTabSelection] = useState<{
    repoId: string;
    tab: InspectorTab;
    preferredToken?: number;
  } | null>(null);
  const [lockedDefaultTab, setLockedDefaultTab] = useState<{
    repoId: string;
    tab: InspectorTab;
  } | null>(null);
  const [mountedTabsState, setMountedTabsState] = useState<{
    repoId: string;
    tabs: InspectorTab[];
  }>({ repoId: repository.id, tabs: [] });

  const computedDefaultTab: InspectorTab =
    detail.files.length === 0 && (repository.ahead > 0 || repository.behind > 0)
      ? "commits"
      : "files";
  // Lock the initial default tab once per repository so subsequent live edits
  // or commits never yank the user between Commits and Files involuntarily.
  const defaultTab: InspectorTab =
    lockedDefaultTab?.repoId === repository.id
      ? lockedDefaultTab.tab
      : computedDefaultTab;
  useEffect(() => {
    setLockedDefaultTab((current) =>
      current?.repoId === repository.id
        ? current
        : { repoId: repository.id, tab: computedDefaultTab },
    );
  }, [computedDefaultTab, repository.id]);

  const preferredMatches =
    preferredTab !== null && preferredTab.repoId === repository.id;
  const preferredToken = preferredMatches ? preferredTab.token : undefined;
  const userSelectionMatches =
    tabSelection?.repoId === repository.id &&
    (!preferredMatches || tabSelection.preferredToken === preferredToken);
  const requestedTab: InspectorTab = userSelectionMatches
    ? tabSelection.tab
    : preferredMatches
      ? preferredTab.tab
      : forcedTab?.repoId === repository.id
        ? forcedTab.tab
        : defaultTab;
  const inspectorTab: InspectorTab =
    requestedTab === "remote" && !remoteRepo ? defaultTab : requestedTab;

  const setInspectorTab = useCallback(
    (tab: InspectorTab) => {
      setTabSelection({
        repoId: repository.id,
        tab,
        preferredToken,
      });
    },
    [preferredToken, repository.id],
  );

  const handleOpenRemoteTab = useCallback(() => {
    setInspectorTab("remote");
  }, [setInspectorTab]);

  const handleSelectOverlapFile = useCallback(
    (path: string) => {
      const match = detail.files.find(
        (file) => file.path === path || file.previousPath === path,
      );
      if (match) {
        if (match.unstaged || match.conflicted) {
          onModeChange("unstaged");
        } else if (match.staged) {
          onModeChange("staged");
        } else if (match.untracked) {
          onModeChange("untracked");
        }
        onSelectFile(match.path);
      } else {
        onSelectFile(path);
      }
      setInspectorTab("files");
    },
    [detail.files, onModeChange, onSelectFile, setInspectorTab],
  );

  useEffect(() => {
    setMountedTabsState((current) => {
      if (current.repoId !== repository.id) {
        return { repoId: repository.id, tabs: [inspectorTab] };
      }
      if (current.tabs.includes(inspectorTab)) {
        return current;
      }
      return {
        repoId: repository.id,
        tabs: [...current.tabs, inspectorTab],
      };
    });
  }, [inspectorTab, repository.id]);

  useEffect(() => {
    onFilesTabActiveChange?.(inspectorTab === "files");
  }, [inspectorTab, onFilesTabActiveChange]);

  const isTabMounted = (tab: InspectorTab) =>
    tab === inspectorTab ||
    (mountedTabsState.repoId === repository.id &&
      mountedTabsState.tabs.includes(tab));

  const showWorktrees = repository.isWorktree || worktrees.length > 1;

  return (
    <section className="flex min-h-0 flex-1 flex-col">
      <RepositoryInspectorHeader
        root={root}
        repository={repository}
        stack={detail.stack}
        filesCount={detail.files.length}
        localBranchesCount={localBranches.length}
        inspectorTab={inspectorTab}
        detailLoading={detailLoading}
        now={now}
        sessionStartedAtMs={sessionStartedAtMs}
        agentSessions={agentSessions}
        remoteRepo={remoteRepo}
        pinned={pinned}
        pinDisabled={pinDisabled}
        groups={groups}
        linkedSubmoduleRelPaths={linkedSubmoduleRelPaths}
        groupsDisabled={groupsDisabled}
        editorLabel={editorLabel}
        onSelectTab={setInspectorTab}
        onClose={onClose}
        onRefresh={onRefresh}
        onOpenEditor={onOpenEditor}
        onOpenFinder={onOpenFinder}
        onOpenTerminal={onOpenTerminal}
        onTogglePin={onTogglePin}
        onToggleGroupMembership={onToggleGroupMembership}
        onCreateGroupWithRepos={onCreateGroupWithRepos}
        onOpenPalette={onOpenPalette}
        onFocusAgentSession={onFocusAgentSession}
      />

      {showWorktrees ? (
        <WorktreesSection
          key={`worktrees-${repository.id}`}
          worktrees={worktrees}
          overlaps={repository.worktreeOverlaps ?? []}
          editorLabel={editorLabel}
          onOpenEditor={onOpenEditor}
          onOpenFinder={onOpenFinder}
          onOpenTerminal={onOpenTerminal}
          onSelectRepository={onSelectRepository}
          onSelectOverlapFile={handleSelectOverlapFile}
        />
      ) : null}

      {submodules.length > 0 &&
      !(
        inspectorTab === "remote" &&
        (remoteRepo?.probe?.submodules?.length ?? 0) > 0
      ) ? (
        <SubmodulesSection
          key={`submodules-${repository.id}`}
          submodules={submodules}
          truncated={detail.submodulesTruncated ?? false}
          remoteRepo={remoteRepo}
          remoteGeneratedAt={remoteGeneratedAt}
          now={now}
          onOpenRemoteTab={handleOpenRemoteTab}
          onSelectRepository={onSelectRepository}
        />
      ) : null}

      {(detail.stashes?.length ?? 0) > 0 ? (
        <StashesSection
          key={`stashes-${repository.id}`}
          repositoryId={repository.id}
          stashes={detail.stashes ?? []}
          truncated={detail.stashesTruncated ?? false}
          now={now}
          view={view}
        />
      ) : null}

      {repository.error ? (
        <Alert variant="destructive" className="mx-3 mt-2 shrink-0 py-2">
          <AlertCircleIcon />
          <AlertTitle>Incomplete inspection</AlertTitle>
          <AlertDescription>{repository.error}</AlertDescription>
        </Alert>
      ) : null}

      {detailError ? (
        <Alert className="mx-3 mt-2 shrink-0 border-warning/40 bg-warning/5 py-2">
          <AlertCircleIcon className="text-warning" />
          <AlertTitle>Refresh failed</AlertTitle>
          <AlertDescription>
            {detailError} Displayed data may be stale.
          </AlertDescription>
        </Alert>
      ) : null}

      {repository.warnings && repository.warnings.length > 0 ? (
        <Alert className="mx-3 mt-2 shrink-0 border-warning/30 bg-warning/5 py-2">
          <TriangleAlertIcon className="text-warning" />
          <AlertTitle>Read limits</AlertTitle>
          <AlertDescription>{repository.warnings.join(" · ")}</AlertDescription>
        </Alert>
      ) : null}

      {isTabMounted("tree") ? (
        <div
          key={`tree-${repository.id}`}
          className={
            inspectorTab === "tree"
              ? "flex min-h-0 flex-1 flex-col"
              : "hidden"
          }
        >
          <TreeViewer
            repositoryId={repository.id}
            repositoryPath={repository.path}
            changedFiles={detail.files}
            refreshVersion={detailVersion}
            active={inspectorTab === "tree"}
            editorLabel={editorLabel}
            onOpenEditor={onOpenEditor}
            onOpenFinder={onOpenFinder}
            initialSelectedPath={
              forcedTab?.repoId === repository.id && forcedTab.tab === "tree"
                ? (forcedTab.filePath ?? null)
                : null
            }
          />
        </div>
      ) : null}

      {isTabMounted("commits") ? (
        <div
          key={`commits-${repository.id}`}
          className={
            inspectorTab === "commits"
              ? "flex min-h-0 flex-1 flex-col"
              : "hidden"
          }
        >
          <CommitGraphView
            repositoryId={repository.id}
            commits={detail.commits}
            branches={localBranches}
            branch={repository.branch}
            upstream={repository.upstream}
            ahead={repository.ahead}
            behind={repository.behind}
            refsCount={detail.refs.length}
            worktrees={worktrees}
            remoteRepo={remoteRepo ?? null}
            remoteGeneratedAt={remoteGeneratedAt ?? null}
            now={now}
            view={view}
            active={inspectorTab === "commits"}
            onViewChange={onViewChange}
          />
        </div>
      ) : null}

      {isTabMounted("branches") ? (
        <div
          key={`branches-${repository.id}`}
          className={
            inspectorTab === "branches"
              ? "flex min-h-0 flex-1 flex-col"
              : "hidden"
          }
        >
          <BranchList
            branches={localBranches}
            baseRef={detail.branchesBaseRef ?? null}
            truncated={detail.branchesTruncated ?? false}
            summary={repository.branches}
            now={now}
          />
        </div>
      ) : null}

      {isTabMounted("remote") && remoteRepo ? (
        <div
          key={`remote-${repository.id}`}
          className={
            inspectorTab === "remote"
              ? "flex min-h-0 flex-1 flex-col"
              : "hidden"
          }
        >
          <RemotePanel
            remote={remoteRepo}
            hostHealth={remoteHostHealth}
            snapshotGeneratedAt={remoteGeneratedAt ?? ""}
            localBranch={repository.branch}
            events={remoteEvents}
            ciFailureShift={ciFailureShift}
            now={now}
          />
        </div>
      ) : null}

      {isTabMounted("files") ? (
        <div
          key={`files-${repository.id}`}
          className={
            inspectorTab === "files"
              ? "flex min-h-0 flex-1 flex-col sm:flex-row"
              : "hidden"
          }
        >
          <RepositoryFilesPane
            repositoryId={repository.id}
            detailVersion={detailVersion}
            files={detail.files}
            refs={detail.refs}
            mode={mode}
            diffPath={diffPath}
            compareRef={compareRef}
            branchDiff={branchDiff}
            branchLoading={branchLoading}
            branchError={branchError}
            diff={diff}
            diffLoading={diffLoading}
            diffError={diffError}
            view={view}
            onModeChange={onModeChange}
            onSelectFile={onSelectFile}
            onCompareRefChange={onCompareRefChange}
            onViewChange={onViewChange}
            onRetry={onRetry}
          />
        </div>
      ) : null}
    </section>
  );
});
