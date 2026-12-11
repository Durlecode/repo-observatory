import { useEffect, useMemo, useState } from "react";
import {
  AlertCircleIcon,
  ArrowUpRightIcon,
  CheckIcon,
  ChevronDownIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  CloudIcon,
  Code2Icon,
  Columns2Icon,
  CopyIcon,
  FileDiffIcon,
  FolderOpenIcon,
  FolderTreeIcon,
  GitBranchIcon,
  GitCommitHorizontalIcon,
  GitForkIcon,
  LayersIcon,
  PackageIcon,
  PlusIcon,
  RefreshCwIcon,
  Rows3Icon,
  SquareTerminalIcon,
  StarIcon,
  TriangleAlertIcon,
  ZapIcon,
} from "lucide-react";

import { AgentSessionBadge } from "@/components/agent-session-badge";
import { StatusDot } from "@/components/status-dot";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Spinner } from "@/components/ui/spinner";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { BranchList } from "@/components/branch-list";
import { ChangeList } from "@/components/change-list";
import { CommitGraphView } from "@/components/commit-graph-view";
import { DiffViewer } from "@/components/diff-viewer";
import { RemotePanel } from "@/components/remote-panel";
import { TreeViewer } from "@/components/tree-viewer";
import {
  LOCAL_ESTIMATE_PARTIAL_NOTE,
  LOCAL_ESTIMATE_SOURCE_NOTE,
  repositoryDotStatus,
} from "@/lib/activity";
import { agentSessionKey } from "@/lib/agents";
import { copyText } from "@/lib/clipboard";
import { FILE_MANAGER_LABEL } from "@/lib/platform";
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
  RepositorySummary,
} from "@/lib/contracts";
import {
  findRemoteSubmodule,
  remoteSourceLabel,
  remoteTabBadge,
} from "@/lib/remote";
import { summarizeDiffFiles, type DiffView } from "@/lib/diff";
import {
  filesForMode,
  formatDateTime,
  formatRelativeTime,
  nestedRepositoryParent,
  pluralize,
  repositoryRelativePath,
  unstagedWithoutConflicts,
  visibleLineDelta,
} from "@/lib/format";
import { groupContainsRepo, normalizeGroupRepoPath } from "@/lib/groups";
import { cn } from "@/lib/utils";

const MODES: readonly { value: DiffMode; label: string }[] = [
  { value: "unstaged", label: "Unstaged" },
  { value: "staged", label: "Staged" },
  { value: "untracked", label: "Untracked" },
  { value: "compare", label: "Compare" },
];

function isDiffMode(value: string): value is DiffMode {
  return MODES.some((mode) => mode.value === value);
}

function modeDescription(mode: DiffMode, ref: string | null): string {
  switch (mode) {
    case "staged":
      return "Git index contents";
    case "untracked":
      return "Untracked files";
    case "compare":
      return ref
        ? `Local changes since the merge base with ${ref}`
        : "Choose a comparison ref";
    default:
      return "Work in progress, including conflicts";
  }
}

function InspectorMeta({
  label,
  value,
  hint,
  tone,
}: {
  label: string;
  value: string;
  hint: string;
  tone?: string;
}) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          tabIndex={0}
          className="inline-flex items-baseline gap-1 rounded outline-none focus-visible:ring-1 focus-visible:ring-ring/40"
        >
          <span className="text-[9px] tracking-[0.12em] text-muted-foreground/70 uppercase">
            {label}
          </span>
          <span className={cn("font-mono text-[10px] tabular", tone)}>
            {value}
          </span>
        </span>
      </TooltipTrigger>
      <TooltipContent
        side="bottom"
        className="max-w-80 text-[11px] leading-relaxed"
      >
        {hint}
      </TooltipContent>
    </Tooltip>
  );
}

function HygieneBadge({
  label,
  hint,
  tone,
}: {
  label: string;
  hint: string;
  tone?: string;
}) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Badge
          variant="outline"
          tabIndex={0}
          className={cn(
            "h-5 shrink-0 rounded px-1.5 font-mono text-[9.5px] outline-none focus-visible:ring-2 focus-visible:ring-ring/50",
            tone,
          )}
        >
          {label}
        </Badge>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="max-w-80 text-[11px] leading-relaxed">
        {hint}
      </TooltipContent>
    </Tooltip>
  );
}

export function RepositoryView({
  root = null,
  detail,
  detailVersion = 0,
  detailLoading,
  detailError,
  now,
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
  pinned,
  pinDisabled = false,
  groups = [],
  allRepositories = [],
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
  pinned: boolean;
  pinDisabled?: boolean;
  groups?: readonly RepoGroup[];
  allRepositories?: readonly RepositorySummary[];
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
  forcedTab?: { repoId: string; tab: InspectorTab; filePath?: string | null } | null;
  preferredTab?: { repoId: string; tab: InspectorTab; token: number } | null;
}) {
  const repository = detail.repository;
  const worktrees = repository.worktrees ?? [];
  const submodules = detail.submodules ?? [];
  const outsideRootWorktreeCount = worktrees.filter(
    (worktree) => worktree.outsideRoot,
  ).length;
  const prunableWorktreeCount = worktrees.filter(
    (worktree) => worktree.prunable,
  ).length;
  const modeFiles = filesForMode(detail.files, mode);
  const modeCounts = useMemo(
    () => ({
      unstaged: filesForMode(detail.files, "unstaged").length,
      staged: filesForMode(detail.files, "staged").length,
      untracked: filesForMode(detail.files, "untracked").length,
      compare: 0,
    }),
    [detail.files],
  );
  const compareFiles = useMemo(
    () => (branchDiff ? summarizeDiffFiles(branchDiff.patch) : []),
    [branchDiff],
  );

  const [worktreesOpen, setWorktreesOpen] = useState(true);
  const [submodulesOpen, setSubmodulesOpen] = useState(true);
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
  const userSelectionMatches =
    tabSelection?.repoId === repository.id &&
    (!preferredMatches || tabSelection.preferredToken === preferredTab.token);
  const requestedTab: InspectorTab = userSelectionMatches
    ? tabSelection.tab
    : preferredMatches
      ? preferredTab.tab
      : forcedTab?.repoId === repository.id
        ? forcedTab.tab
        : defaultTab;
  const inspectorTab: InspectorTab =
    requestedTab === "remote" && !remoteRepo ? defaultTab : requestedTab;
  const setInspectorTab = (tab: InspectorTab) => {
    setTabSelection({
      repoId: repository.id,
      tab,
      preferredToken: preferredMatches ? preferredTab.token : undefined,
    });
  };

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
  const remoteBadge = remoteRepo ? remoteTabBadge(remoteRepo) : null;
  const localBranches = detail.branches ?? [];
  const staleBranchCount =
    (repository.branches?.mergedCount ?? 0) +
    (repository.branches?.goneCount ?? 0);
  const [copied, setCopied] = useState<"name" | "path" | "branch" | null>(null);
  useEffect(() => {
    if (copied === null) {
      return;
    }
    const timer = window.setTimeout(() => setCopied(null), 1_400);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const branchView = mode === "compare" && diffPath === null;
  const activeDiff = branchView ? branchDiff : diff;
  const activeLoading = branchView ? branchLoading : diffLoading;
  const activeError = branchView ? branchError : diffError;
  const noCompareRef = mode === "compare" && compareRef === null;
  const noWorktreeFile = mode !== "compare" && diffPath === null;
  const selectedFile =
    diffPath === null
      ? null
      : (detail.files.find((file) => file.path === diffPath) ?? null);
  const conflictDiff =
    mode === "unstaged" && selectedFile?.conflicted === true;
  const showWorktrees = repository.isWorktree || worktrees.length > 1;
  const dotStatus = repositoryDotStatus(repository, now);

  const activity = repository.activity;
  const estimate = repository.error
    ? null
    : repository.localModificationEstimate;
  const observedValue = activity
    ? activity.lastChangedAt
      ? formatRelativeTime(activity.lastChangedAt, now)
      : "no changes"
    : "unknown";
  const observedHint = activity
    ? `Last inspection: ${formatDateTime(activity.lastObservedAt)}. Observed change: ${activity.lastChangedAt ? formatDateTime(activity.lastChangedAt) : "none since the first inspection"}. This is not a commit date.`
    : "No reliable inspection of this repository.";
  const estimateTitle = estimate
    ? `${LOCAL_ESTIMATE_SOURCE_NOTE} Date: ${formatDateTime(estimate.at)}.${estimate.partial ? ` ${LOCAL_ESTIMATE_PARTIAL_NOTE}` : ""}`
    : "";

  const copyValue = (kind: "name" | "path" | "branch", value: string) => {
    void copyText(value).then((copiedOk) => {
      if (copiedOk) {
        setCopied(kind);
      }
    });
  };

  const modified = unstagedWithoutConflicts(repository);
  const nested = nestedRepositoryParent(root, repository.path);
  const lineDelta = visibleLineDelta(
    repository.additions,
    repository.deletions,
  );

  return (
    <section className="flex min-h-0 flex-1 flex-col">
      <div className="shrink-0 border-b border-border/60 px-4 py-2">
        <div className="flex flex-wrap items-center gap-2">
          <Button
            type="button"
            variant="ghost"
            size="xs"
            onClick={onClose}
            className="-ml-1 gap-1 px-1.5 text-[11px] text-muted-foreground"
          >
            <ChevronLeftIcon data-icon="inline-start" />
            Repositories
          </Button>
          <kbd className="rounded border border-border/60 bg-muted/40 px-1 font-mono text-[9px] text-muted-foreground">
            Esc
          </kbd>
          <span aria-hidden className="mx-1 h-3.5 w-px bg-border/60" />
          <StatusDot status={dotStatus} />
          <h2
            className="max-w-64 truncate text-[15px] font-semibold tracking-tight"
            title={repository.path}
          >
            {repository.name}
          </h2>
          {nested ? (
            <span
              className="max-w-72 truncate rounded border border-border/60 bg-muted/40 px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground"
              title={repository.path}
            >
              {nested.full}/
            </span>
          ) : null}
          <button
            type="button"
            onClick={() => setInspectorTab("branches")}
            title={`${repository.branch || "no branch"} — view local branches`}
            className="inline-flex h-5 max-w-48 items-center gap-1 rounded border border-border px-1.5 font-mono text-[10px] text-foreground transition-colors outline-none hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring/50"
          >
            <GitBranchIcon aria-hidden className="size-3 shrink-0" />
            <span className="truncate">{repository.branch || "no branch"}</span>
          </button>
          {repository.isAgentBranch ? (
            <Badge
              variant="outline"
              className="h-5 rounded border-agent/30 bg-agent/10 px-1.5 font-mono text-[10px] text-agent"
            >
              agent
            </Badge>
          ) : null}
          {agentSessions.map((session) => (
            <AgentSessionBadge
              key={agentSessionKey(session)}
              session={session}
              compact={false}
              onFocus={onFocusAgentSession}
            />
          ))}
          {repository.hygiene.usesLegacyMaster &&
          repository.branch !== "master" ? (
            <HygieneBadge
              label="master"
              hint="The observed local branch name is still master: a local historical signal, with no conclusion about the remote default branch. The Align filter flags it; the app runs no migration."
            />
          ) : null}
          {repository.hygiene.hasDetachedHead &&
          repository.branch !== "HEAD" ? (
            <HygieneBadge
              label="detached"
              hint="Detached HEAD: no branch name is tracked for this worktree."
              tone="text-info"
            />
          ) : null}
          {repository.hygiene.behindUpstream ? (
            <HygieneBadge
              label="behind"
              hint={`The branch is behind its upstream${repository.behind > 0 ? ` by ${repository.behind} commit(s)` : ""}. The app never runs fetch.`}
              tone="text-warning"
            />
          ) : null}
          {repository.hygiene.canFastForward ? (
            <HygieneBadge
              label="fast-forward"
              hint="Local hint that a fast-forward may be possible from Git status. This is not merge authorization, and the palette never runs a merge."
            />
          ) : null}
          {repository.hygiene.hasAgentsDoc ? (
            <HygieneBadge
              label="AGENTS.md"
              hint="An AGENTS.md or CLAUDE.md file exists at the repository root; its contents are not read here."
            />
          ) : null}
          {repository.isWorktree ? (
            <Badge
              variant="outline"
              className="h-5 gap-1 rounded px-1.5 font-mono text-[10px] text-muted-foreground"
            >
              <GitForkIcon data-icon="inline-start" />
              worktree
            </Badge>
          ) : null}
          <button
            type="button"
            onClick={() => setInspectorTab("commits")}
            title={`${repository.upstream ?? "No local upstream"} — view commits`}
            className="inline-flex h-5 items-center rounded border border-border px-1.5 font-mono text-[10px] text-muted-foreground transition-colors outline-none hover:bg-accent/50 hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50"
          >
            {repository.upstream ?? "no upstream"}
            {repository.ahead > 0 ? (
              <span className="ml-1 text-info">↑{repository.ahead}</span>
            ) : null}
            {repository.behind > 0 ? (
              <span className="ml-1 text-warning">↓{repository.behind}</span>
            ) : null}
          </button>

          <div className="ml-auto flex flex-wrap items-center gap-1">
            <Button
              type="button"
              size="xs"
              variant="outline"
              onClick={(event) => onOpenPalette(repository.id, event.currentTarget)}
            >
              <ZapIcon data-icon="inline-start" />
              Actions
            </Button>
            <Button
              type="button"
              size="icon-xs"
              variant="ghost"
              aria-label={pinned ? "Unpin repository" : "Pin repository"}
              aria-pressed={pinned}
              title={pinned ? "Unpin" : "Pin"}
              disabled={pinDisabled}
              onClick={() => {
                void onTogglePin(repository.id);
              }}
            >
              <StarIcon className={pinned ? "fill-current text-warning" : undefined} />
            </Button>
            {root && onToggleGroupMembership && onCreateGroupWithRepos ? (() => {
              const repoRelPath = normalizeGroupRepoPath(
                repositoryRelativePath(root, repository.path, repository.name),
              );
              const memberGroupCount = groups.filter((group) =>
                groupContainsRepo(group, repoRelPath),
              ).length;
              const linkedSubmoduleRelPaths = Array.from(
                new Set(
                  (detail.submodules ?? [])
                    .map((sub) =>
                      sub.linkedRepositoryId
                        ? allRepositories.find(
                            (candidate) => candidate.id === sub.linkedRepositoryId,
                          )
                        : undefined,
                    )
                    .filter((candidate): candidate is RepositorySummary =>
                      candidate !== undefined && candidate.id !== repository.id,
                    )
                    .map((candidate) =>
                      normalizeGroupRepoPath(
                        repositoryRelativePath(root, candidate.path, candidate.name),
                      ),
                    ),
                ),
              );
              return (
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button
                      type="button"
                      size="xs"
                      variant="ghost"
                      disabled={groupsDisabled}
                      title="Repository groups"
                    >
                      <LayersIcon data-icon="inline-start" />
                      {memberGroupCount > 0 ? (
                        <span className="font-mono text-[10px] tabular">
                          {memberGroupCount}
                        </span>
                      ) : null}
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end" className="w-60">
                    <DropdownMenuLabel>Groups</DropdownMenuLabel>
                    {groups.length === 0 ? (
                      <div className="px-2 py-1.5 text-[11px] text-muted-foreground">
                        No groups yet for this workspace.
                      </div>
                    ) : (
                      groups.map((group) => {
                        const member = groupContainsRepo(group, repoRelPath);
                        return (
                          <DropdownMenuItem
                            key={group.id}
                            disabled={groupsDisabled}
                            onSelect={() => {
                              void onToggleGroupMembership(group.id, repoRelPath);
                            }}
                            className="gap-2 text-xs"
                          >
                            <CheckIcon
                              aria-hidden
                              className={cn(
                                "size-3 shrink-0",
                                member ? "opacity-100" : "opacity-0",
                              )}
                            />
                            <span className="min-w-0 flex-1 truncate">
                              {group.name}
                            </span>
                            <span className="shrink-0 font-mono text-[10px] text-muted-foreground tabular">
                              {group.repos.length}
                            </span>
                          </DropdownMenuItem>
                        );
                      })
                    )}
                    <DropdownMenuSeparator />
                    <DropdownMenuItem
                      onSelect={() => onCreateGroupWithRepos([repoRelPath])}
                      className="text-xs"
                    >
                      <PlusIcon aria-hidden />
                      New group with this repo…
                    </DropdownMenuItem>
                    {linkedSubmoduleRelPaths.length > 0 ? (
                      <DropdownMenuItem
                        onSelect={() =>
                          onCreateGroupWithRepos([
                            ...linkedSubmoduleRelPaths,
                            repoRelPath,
                          ])
                        }
                        className="text-xs"
                      >
                        <PackageIcon aria-hidden />
                        New group with linked submodules…
                      </DropdownMenuItem>
                    ) : null}
                  </DropdownMenuContent>
                </DropdownMenu>
              );
            })() : null}
            <Button
              type="button"
              size="xs"
              variant="outline"
              onClick={onRefresh}
              disabled={detailLoading}
            >
              {detailLoading ? (
                <Spinner data-icon="inline-start" />
              ) : (
                <RefreshCwIcon data-icon="inline-start" />
              )}
              Refresh
            </Button>
            <Button
              type="button"
              size="xs"
              variant="outline"
              onClick={() => onOpenEditor(repository.path)}
              title={`Open in ${editorLabel}`}
            >
              <Code2Icon data-icon="inline-start" />
              {editorLabel}
            </Button>
            <Button
              type="button"
              size="xs"
              variant="outline"
              onClick={() => onOpenFinder(repository.path)}
            >
              <FolderOpenIcon data-icon="inline-start" />
              {FILE_MANAGER_LABEL}
            </Button>
            <Button
              type="button"
              size="xs"
              variant="outline"
              onClick={() => onOpenTerminal(repository.path)}
            >
              <SquareTerminalIcon data-icon="inline-start" />
              Terminal
            </Button>
            <Button
              type="button"
              size="xs"
              variant="ghost"
              onClick={() => copyValue("name", repository.name)}
            >
              {copied === "name" ? (
                <CheckIcon className="text-success" data-icon="inline-start" />
              ) : (
                <CopyIcon data-icon="inline-start" />
              )}
              {copied === "name" ? "Copied" : "Copy name"}
            </Button>
            <Button
              type="button"
              size="xs"
              variant="ghost"
              onClick={() => copyValue("path", repository.path)}
            >
              {copied === "path" ? (
                <CheckIcon className="text-success" data-icon="inline-start" />
              ) : (
                <CopyIcon data-icon="inline-start" />
              )}
              {copied === "path" ? "Copied" : "Copy path"}
            </Button>
            <Button
              type="button"
              size="xs"
              variant="ghost"
              disabled={!repository.branch}
              onClick={() => copyValue("branch", repository.branch)}
            >
              {copied === "branch" ? (
                <CheckIcon className="text-success" data-icon="inline-start" />
              ) : (
                <CopyIcon data-icon="inline-start" />
              )}
              {copied === "branch" ? "Copied" : "Copy branch"}
            </Button>
          </div>
        </div>

        <div className="mt-1 flex flex-wrap items-center gap-x-4 gap-y-0.5">
          <span className="font-mono text-[10px] text-muted-foreground tabular">
            idx{" "}
            <span className="text-foreground/80">{repository.staged}</span>
          </span>
          <span
            className="font-mono text-[10px] text-muted-foreground tabular"
            title="Unstaged files excluding conflicts"
          >
            mod{" "}
            <span className={modified > 0 ? "text-warning" : "text-foreground/80"}>
              {modified}
            </span>
          </span>
          <span
            className="font-mono text-[10px] text-muted-foreground tabular"
            title="Untracked files"
          >
            ?{" "}
            <span className="text-foreground/80">{repository.untracked}</span>
          </span>
          <span
            className="font-mono text-[10px] text-muted-foreground tabular"
            title={pluralize(repository.conflicts, "conflict", "conflicts")}
          >
            U{" "}
            <span
              className={
                repository.conflicts > 0 ? "text-danger" : "text-foreground/80"
              }
            >
              {repository.conflicts}
            </span>
          </span>
          {lineDelta.additions !== null || lineDelta.deletions !== null ? (
            <span className="inline-flex items-baseline gap-1 font-mono text-[10px] tabular">
              {lineDelta.additions !== null ? (
                <span className="text-success">+{lineDelta.additions}</span>
              ) : null}
              {lineDelta.deletions !== null ? (
                <span className="text-danger">−{lineDelta.deletions}</span>
              ) : null}
            </span>
          ) : null}
          <InspectorMeta
            label="observed git"
            value={observedValue}
            hint={observedHint}
            tone={activity ? undefined : "text-warning"}
          />
          {estimate ? (
            <InspectorMeta
              label="estimated mtime"
              value={`~${formatRelativeTime(estimate.at, now)}${estimate.partial ? " · partial" : ""}`}
              hint={estimateTitle}
              tone="text-warning"
            />
          ) : null}

          <div className="ml-auto flex items-center">
            <ToggleGroup
              type="single"
              value={inspectorTab}
              onValueChange={(value) => {
                if (
                  value === "files" ||
                  value === "tree" ||
                  value === "commits" ||
                  value === "branches" ||
                  (value === "remote" && remoteRepo !== undefined)
                ) {
                  setInspectorTab(value);
                }
              }}
              className="h-6"
              aria-label="Inspector view"
              rovingFocus={false}
            >
              <ToggleGroupItem
                value="files"
                className="h-6 gap-1 px-2 text-[10.5px] text-muted-foreground"
              >
                <FileDiffIcon aria-hidden className="size-3" />
                <span>Files</span>
                {detail.files.length > 0 ? (
                  <span className="font-mono text-[9.5px] text-muted-foreground/80 tabular">
                    {detail.files.length}
                  </span>
                ) : null}
              </ToggleGroupItem>
              <ToggleGroupItem
                value="tree"
                className="h-6 gap-1 px-2 text-[10.5px] text-muted-foreground"
              >
                <FolderTreeIcon aria-hidden className="size-3" />
                <span>Tree</span>
              </ToggleGroupItem>
              <ToggleGroupItem
                value="commits"
                className="h-6 gap-1 px-2 text-[10.5px] text-muted-foreground"
              >
                <GitCommitHorizontalIcon aria-hidden className="size-3" />
                <span>Commits</span>
                {repository.ahead > 0 ? (
                  <span className="font-mono text-[9.5px] text-info tabular">
                    ↑{repository.ahead}
                  </span>
                ) : null}
                {repository.behind > 0 ? (
                  <span className="font-mono text-[9.5px] text-warning tabular">
                    ↓{repository.behind}
                  </span>
                ) : null}
              </ToggleGroupItem>
              <ToggleGroupItem
                value="branches"
                className="h-6 gap-1 px-2 text-[10.5px] text-muted-foreground"
              >
                <GitBranchIcon aria-hidden className="size-3" />
                <span>Branches</span>
                <span
                  className={cn(
                    "font-mono text-[9.5px] tabular",
                    staleBranchCount > 0
                      ? "text-warning"
                      : "text-muted-foreground/80",
                  )}
                >
                  {localBranches.length}
                </span>
              </ToggleGroupItem>
              {remoteRepo ? (
                <ToggleGroupItem
                  value="remote"
                  className="h-6 gap-1 px-2 text-[10.5px] text-muted-foreground"
                >
                  <CloudIcon aria-hidden className="size-3" />
                  <span>Remote</span>
                  {remoteBadge ? (
                    <span
                      className={cn(
                        "font-mono text-[9.5px] tabular",
                        remoteBadge.toneClass,
                      )}
                    >
                      {remoteBadge.label}
                    </span>
                  ) : null}
                </ToggleGroupItem>
              ) : null}
            </ToggleGroup>
          </div>
        </div>
      </div>

      {showWorktrees ? (
        <div className="mx-4 mt-2 shrink-0 overflow-hidden rounded-md border border-border/60 bg-card/30">
          <button
            type="button"
            onClick={() => setWorktreesOpen((open) => !open)}
            aria-expanded={worktreesOpen}
            className="flex w-full items-center gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-accent/30"
          >
            {worktreesOpen ? (
              <ChevronDownIcon aria-hidden className="size-3 text-muted-foreground" />
            ) : (
              <ChevronRightIcon aria-hidden className="size-3 text-muted-foreground" />
            )}
            <LayersIcon aria-hidden className="size-3.5 text-muted-foreground" />
            <span className="font-mono text-[10px] tracking-[0.14em] text-muted-foreground uppercase">
              Worktrees
            </span>
            {outsideRootWorktreeCount > 0 ? (
              <Badge
                variant="outline"
                className="h-4 rounded border-warning/40 bg-warning/10 px-1 font-mono text-[9px] text-warning"
              >
                {outsideRootWorktreeCount} outside root
              </Badge>
            ) : null}
            {prunableWorktreeCount > 0 ? (
              <Badge
                variant="outline"
                className="h-4 rounded border-danger/40 bg-danger/10 px-1 font-mono text-[9px] text-danger"
              >
                {prunableWorktreeCount} prunable
              </Badge>
            ) : null}
            <span className="ml-auto font-mono text-[10px] text-muted-foreground tabular">
              {pluralize(worktrees.length, "worktree")}
            </span>
          </button>
          {worktreesOpen ? (
            <ul className="border-t border-border/40">
              {worktrees.map((worktree) => {
                const openBlockedReason = worktree.outsideRoot
                  ? "Outside the active workspace root — confined open actions are disabled"
                  : worktree.prunable
                    ? "Worktree directory is missing on disk (prunable)"
                    : null;
                const openDisabled = openBlockedReason !== null;
                return (
                  <li
                    key={worktree.path}
                    className="flex min-w-0 items-center gap-2 border-b border-border/30 px-2.5 py-1 last:border-b-0"
                  >
                    <span
                      className="min-w-0 flex-1 truncate font-mono text-[10.5px]"
                      title={worktree.path}
                    >
                      {worktree.path}
                    </span>
                    <span className="shrink-0 font-mono text-[10px] text-muted-foreground">
                      {worktree.branch ?? "Detached HEAD"}
                    </span>
                    <span className="shrink-0 font-mono text-[9.5px] text-muted-foreground/70">
                      {worktree.head.slice(0, 7)}
                    </span>
                    {worktree.isMain ? (
                      <Badge
                        variant="outline"
                        className="h-4 rounded px-1 font-mono text-[9px]"
                      >
                        main
                      </Badge>
                    ) : null}
                    {worktree.isBare ? (
                      <Badge
                        variant="outline"
                        className="h-4 rounded px-1 font-mono text-[9px] text-warning"
                      >
                        bare
                      </Badge>
                    ) : null}
                    {worktree.isDetached ? (
                      <Badge
                        variant="outline"
                        className="h-4 rounded px-1 font-mono text-[9px] text-info"
                      >
                        detached
                      </Badge>
                    ) : null}
                    {worktree.outsideRoot ? (
                      <Badge
                        variant="outline"
                        title="This worktree resides outside the active workspace root"
                        className="h-4 rounded border-warning/40 bg-warning/10 px-1 font-mono text-[9px] text-warning"
                      >
                        outside root
                      </Badge>
                    ) : null}
                    {worktree.prunable ? (
                      <Badge
                        variant="outline"
                        title="Git reports this worktree as prunable (working directory missing)"
                        className="h-4 rounded border-danger/40 bg-danger/10 px-1 font-mono text-[9px] text-danger"
                      >
                        prunable
                      </Badge>
                    ) : null}
                    <div className="flex shrink-0 items-center gap-0.5">
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        disabled={openDisabled}
                        aria-label={`Open worktree in ${editorLabel}`}
                        title={openBlockedReason ?? `Open in ${editorLabel}`}
                        onClick={() => onOpenEditor(worktree.path)}
                      >
                        <Code2Icon />
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        disabled={openDisabled}
                        aria-label={`Open worktree in ${FILE_MANAGER_LABEL}`}
                        title={
                          openBlockedReason ?? `Open in ${FILE_MANAGER_LABEL}`
                        }
                        onClick={() => onOpenFinder(worktree.path)}
                      >
                        <FolderOpenIcon />
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        disabled={openDisabled}
                        aria-label="Open worktree in Terminal"
                        title={openBlockedReason ?? "Open in Terminal"}
                        onClick={() => onOpenTerminal(worktree.path)}
                      >
                        <SquareTerminalIcon />
                      </Button>
                    </div>
                  </li>
                );
              })}
            </ul>
          ) : null}
        </div>
      ) : null}

      {submodules.length > 0 ? (
        <div className="mx-4 mt-2 shrink-0 overflow-hidden rounded-md border border-border/60 bg-card/30">
          <button
            type="button"
            onClick={() => setSubmodulesOpen((open) => !open)}
            aria-expanded={submodulesOpen}
            className="flex w-full items-center gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-accent/30"
          >
            {submodulesOpen ? (
              <ChevronDownIcon aria-hidden className="size-3 text-muted-foreground" />
            ) : (
              <ChevronRightIcon aria-hidden className="size-3 text-muted-foreground" />
            )}
            <PackageIcon aria-hidden className="size-3.5 text-muted-foreground" />
            <span className="font-mono text-[10px] tracking-[0.14em] text-muted-foreground uppercase">
              Submodules
            </span>
            <span className="ml-auto font-mono text-[10px] text-muted-foreground tabular">
              {pluralize(submodules.length, "submodule")}
              {detail.submodulesTruncated ? "+" : ""}
            </span>
          </button>
          {submodulesOpen ? (
            <ul className="border-t border-border/40">
              {submodules.map((submodule) => {
                const expectedShort = submodule.expectedCommit?.slice(0, 7) ?? null;
                const checkedShort = submodule.checkedOutCommit?.slice(0, 7) ?? null;
                const remoteSub = findRemoteSubmodule(
                  remoteRepo?.probe?.submodules,
                  submodule.path,
                );
                const remoteSubAttention =
                  remoteSub && (remoteSub.drifted || Boolean(remoteSub.error))
                    ? remoteSub
                    : null;
                const stateTone =
                  submodule.state === "dirty"
                    ? "border-warning/40 bg-warning/10 text-warning"
                    : submodule.state === "drifted"
                      ? "border-info/40 bg-info/10 text-info"
                      : submodule.state === "uninitialized"
                        ? "text-muted-foreground"
                        : "border-success/30 bg-success/10 text-success";
                return (
                  <li
                    key={submodule.path}
                    className="flex min-w-0 items-center gap-2 border-b border-border/30 px-2.5 py-1 last:border-b-0"
                  >
                    <span
                      className="min-w-0 flex-1 truncate font-mono text-[10.5px]"
                      title={
                        submodule.url
                          ? `${submodule.path} (${submodule.url})`
                          : submodule.path
                      }
                    >
                      {submodule.path}
                    </span>
                    {submodule.branch ? (
                      <span className="shrink-0 font-mono text-[10px] text-muted-foreground">
                        {submodule.branch}
                      </span>
                    ) : null}
                    {checkedShort || expectedShort ? (
                      <span
                        className="shrink-0 font-mono text-[9.5px] text-muted-foreground/75 tabular"
                        title={
                          submodule.state === "drifted" &&
                          checkedShort &&
                          expectedShort
                            ? `Checked out ${checkedShort} vs pinned ${expectedShort}`
                            : (submodule.checkedOutCommit ??
                              submodule.expectedCommit ??
                              undefined)
                        }
                      >
                        {submodule.state === "drifted" &&
                        checkedShort &&
                        expectedShort
                          ? `${checkedShort} ≠ ${expectedShort}`
                          : (checkedShort ?? expectedShort)}
                      </span>
                    ) : null}
                    <Badge
                      variant="outline"
                      className={cn(
                        "h-4 shrink-0 rounded px-1 font-mono text-[9px]",
                        stateTone,
                      )}
                    >
                      {submodule.state}
                    </Badge>
                    {remoteSubAttention && remoteRepo ? (
                      <Tooltip>
                        <TooltipTrigger asChild>
                          <button
                            type="button"
                            onClick={() => setInspectorTab("remote")}
                            className={cn(
                              "inline-flex h-4 shrink-0 items-center rounded border px-1 font-mono text-[9px] transition-colors outline-none focus-visible:ring-1 focus-visible:ring-ring/40",
                              remoteSubAttention.error
                                ? "border-danger/40 bg-danger/10 text-danger hover:bg-danger/15"
                                : "border-info/35 bg-info/10 text-info hover:bg-info/15",
                            )}
                          >
                            {remoteSubAttention.error
                              ? "probe error"
                              : "remote drifted"}
                          </button>
                        </TooltipTrigger>
                        <TooltipContent
                          side="bottom"
                          className="max-w-80 text-[11px] leading-relaxed"
                        >
                          {remoteSubAttention.error
                            ? `Remote submodule probe error: ${remoteSubAttention.error}`
                            : `Remote ${remoteSubAttention.targetBranch ?? "HEAD"} (${remoteSubAttention.remoteSha?.slice(0, 7) ?? "—"}) differs from pinned ${remoteSubAttention.pinnedSha?.slice(0, 7) ?? "—"}`}
                          {" · "}
                          {remoteSourceLabel(
                            remoteRepo.probe?.checkedAt ?? remoteGeneratedAt,
                            now,
                          )}
                          . Click to open Remote tab.
                        </TooltipContent>
                      </Tooltip>
                    ) : null}
                    {submodule.behindLinkedHead ? (
                      <Badge
                        variant="outline"
                        title="Submodule commit differs from the linked workspace repository HEAD"
                        className="h-4 shrink-0 rounded border-warning/40 bg-warning/10 px-1 font-mono text-[9px] text-warning"
                      >
                        ≠ root HEAD
                      </Badge>
                    ) : null}
                    {submodule.linkedRepositoryId &&
                    submodule.linkedRepositoryName &&
                    onSelectRepository ? (
                      <Button
                        type="button"
                        variant="ghost"
                        size="xs"
                        title={`Inspect linked workspace repository ${submodule.linkedRepositoryName}`}
                        onClick={() =>
                          onSelectRepository(submodule.linkedRepositoryId!)
                        }
                        className="h-5 shrink-0 gap-1 px-1.5 font-mono text-[10px] text-foreground/85"
                      >
                        <span className="max-w-28 truncate">
                          {submodule.linkedRepositoryName}
                        </span>
                        <ArrowUpRightIcon aria-hidden className="size-2.5" />
                      </Button>
                    ) : null}
                  </li>
                );
              })}
            </ul>
          ) : null}
        </div>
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
        <div className="flex max-h-[45%] min-h-0 w-full shrink-0 flex-col border-b border-border/70 sm:max-h-none sm:w-[252px] sm:border-r sm:border-b-0 md:w-[300px]">
          <div className="flex shrink-0 flex-col gap-1.5 border-b border-border/60 px-2 py-1.5">
            <ToggleGroup
              type="single"
              value={mode}
              onValueChange={(value) => {
                if (value && isDiffMode(value)) {
                  onModeChange(value);
                }
              }}
              aria-label="Diff mode"
              rovingFocus={false}
              className="grid h-6 w-full grid-cols-4 gap-0.5 rounded-md border border-border/60 bg-muted/25 p-0.5"
            >
              {MODES.map((option) => {
                const count = modeCounts[option.value];
                return (
                  <ToggleGroupItem
                    key={option.value}
                    value={option.value}
                    title={modeDescription(option.value, compareRef)}
                    className="h-full min-w-0 gap-1 rounded-sm px-1 text-[10px] text-muted-foreground data-[state=on]:bg-accent data-[state=on]:text-foreground"
                  >
                    <span className="truncate">{option.label}</span>
                    {count > 0 ? (
                      <span className="shrink-0 font-mono text-[9px] opacity-75 tabular">
                        {count}
                      </span>
                    ) : null}
                  </ToggleGroupItem>
                );
              })}
            </ToggleGroup>

            {mode === "compare" ? (
              <Select
                value={compareRef ?? undefined}
                onValueChange={onCompareRefChange}
                disabled={detail.refs.length === 0}
              >
                <SelectTrigger
                  size="sm"
                  className="h-7 w-full text-[11px]"
                  aria-label="Comparison ref"
                >
                  <SelectValue placeholder="Choose a ref" />
                </SelectTrigger>
                <SelectContent>
                  <SelectGroup>
                    {detail.refs.map((ref) => (
                      <SelectItem key={ref} value={ref}>
                        {ref}
                      </SelectItem>
                    ))}
                  </SelectGroup>
                </SelectContent>
              </Select>
            ) : null}
          </div>

          <div className="grid min-h-0 min-w-0 flex-1 grid-cols-1 grid-rows-[minmax(0,1fr)]">
            <ChangeList
              files={modeFiles}
              mode={mode}
              selectedPath={diffPath}
              onSelect={onSelectFile}
              compareRef={compareRef}
              compareFiles={compareFiles}
              compareLoading={branchLoading}
              compareError={branchError}
              compareTruncated={branchDiff?.truncated ?? false}
              onRetryCompare={onRetry}
            />
          </div>
        </div>

        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/60 px-3 py-1.5">
            <div className="min-w-0">
              <p className="truncate font-mono text-[10.5px]">
                {mode === "compare"
                  ? (diffPath ?? "Branch changes")
                  : (diffPath ?? "No file selected")}
              </p>
              <p
                className={
                  conflictDiff
                    ? "font-mono text-[9.5px] text-danger"
                    : "font-mono text-[9.5px] text-muted-foreground"
                }
              >
                {conflictDiff
                  ? "Conflict: working copy vs. ours (--ours)"
                  : mode === "compare" && compareRef
                    ? `${compareRef} → HEAD`
                    : modeDescription(mode, compareRef)}
              </p>
            </div>
            <ToggleGroup
              type="single"
              value={view}
              onValueChange={(value) => {
                if (value === "unified" || value === "split") {
                  onViewChange(value);
                }
              }}
              className="h-6 rounded-md border border-border/60 bg-muted/25 p-0.5"
              rovingFocus={false}
            >
              <ToggleGroupItem
                value="unified"
                aria-label="Unified view"
                title="Unified view"
                className="h-full rounded-sm px-1.5 text-muted-foreground data-[state=on]:bg-accent data-[state=on]:text-foreground"
              >
                <Rows3Icon className="size-3" />
              </ToggleGroupItem>
              <ToggleGroupItem
                value="split"
                aria-label="Side-by-side view"
                title="Side-by-side view"
                className="h-full rounded-sm px-1.5 text-muted-foreground data-[state=on]:bg-accent data-[state=on]:text-foreground"
              >
                <Columns2Icon className="size-3" />
              </ToggleGroupItem>
            </ToggleGroup>
          </div>

          <div className="flex min-h-0 flex-1 flex-col">
            {noCompareRef ? (
              <Empty className="m-auto max-w-md border-0">
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <GitBranchIcon />
                  </EmptyMedia>
                  <EmptyTitle className="text-sm">
                    No ref selected
                  </EmptyTitle>
                  <EmptyDescription>
                    Choose a ref to compare the branch&apos;s local changes.
                  </EmptyDescription>
                </EmptyHeader>
              </Empty>
            ) : noWorktreeFile ? (
              <Empty className="m-auto max-w-md border-0">
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <GitBranchIcon />
                  </EmptyMedia>
                  <EmptyTitle className="text-sm">
                    No file selected
                  </EmptyTitle>
                  <EmptyDescription>
                    {modeFiles.length === 0
                      ? "No files in this state."
                      : "Select a file from the list."}
                  </EmptyDescription>
                </EmptyHeader>
              </Empty>
            ) : (
              <DiffViewer
                diff={activeDiff}
                loading={activeLoading}
                error={activeError}
                view={view}
                showFileHeaders={branchView}
                onRetry={onRetry}
              />
            )}
          </div>
        </div>
        </div>
      ) : null}
    </section>
  );
}
