import { memo, useEffect, useState } from "react";
import {
  CheckIcon,
  ChevronLeftIcon,
  CloudIcon,
  Code2Icon,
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
  SquareTerminalIcon,
  StarIcon,
  ZapIcon,
} from "lucide-react";

import { AgentSessionBadge } from "@/components/agent-session-badge";
import { StatusDot } from "@/components/status-dot";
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
import { Spinner } from "@/components/ui/spinner";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import {
  LOCAL_ESTIMATE_PARTIAL_NOTE,
  LOCAL_ESTIMATE_SOURCE_NOTE,
  repositoryDotStatus,
} from "@/lib/activity";
import { agentSessionKey } from "@/lib/agents";
import { copyText } from "@/lib/clipboard";
import type {
  ActiveAgentSession,
  InspectorTab,
  RepoGroup,
  RepoRemoteSnapshot,
  RepositorySummary,
} from "@/lib/contracts";
import {
  formatDateTime,
  formatRelativeTime,
  nestedRepositoryParent,
  pluralize,
  repositoryRelativePath,
  unstagedWithoutConflicts,
  visibleLineDelta,
} from "@/lib/format";
import { groupContainsRepo, normalizeGroupRepoPath } from "@/lib/groups";
import { FILE_MANAGER_LABEL } from "@/lib/platform";
import { remoteTabBadge } from "@/lib/remote";
import { cn } from "@/lib/utils";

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
      <TooltipContent
        side="bottom"
        className="max-w-80 text-[11px] leading-relaxed"
      >
        {hint}
      </TooltipContent>
    </Tooltip>
  );
}

export const RepositoryInspectorHeader = memo(function RepositoryInspectorHeader({
  root,
  repository,
  filesCount,
  localBranchesCount,
  inspectorTab,
  detailLoading,
  now,
  agentSessions,
  remoteRepo,
  pinned,
  pinDisabled,
  groups,
  linkedSubmoduleRelPaths,
  groupsDisabled,
  editorLabel,
  onSelectTab,
  onClose,
  onRefresh,
  onOpenEditor,
  onOpenFinder,
  onOpenTerminal,
  onTogglePin,
  onToggleGroupMembership,
  onCreateGroupWithRepos,
  onOpenPalette,
  onFocusAgentSession,
}: {
  root: string | null;
  repository: RepositorySummary;
  filesCount: number;
  localBranchesCount: number;
  inspectorTab: InspectorTab;
  detailLoading: boolean;
  now: number;
  agentSessions: readonly ActiveAgentSession[];
  remoteRepo?: RepoRemoteSnapshot;
  pinned: boolean;
  pinDisabled: boolean;
  groups: readonly RepoGroup[];
  linkedSubmoduleRelPaths: readonly string[];
  groupsDisabled: boolean;
  editorLabel: string;
  onSelectTab: (tab: InspectorTab) => void;
  onClose: () => void;
  onRefresh: () => void;
  onOpenEditor: (path: string) => void;
  onOpenFinder: (path: string) => void;
  onOpenTerminal: (path: string) => void;
  onTogglePin: (id: string) => Promise<boolean>;
  onToggleGroupMembership?: (
    groupId: string,
    relativePath: string,
  ) => Promise<boolean>;
  onCreateGroupWithRepos?: (repos: string[]) => void;
  onOpenPalette: (id: string, trigger?: HTMLElement | null) => void;
  onFocusAgentSession: (blockId: number) => void;
}) {
  const [copied, setCopied] = useState<"name" | "path" | "branch" | null>(null);

  useEffect(() => {
    if (copied === null) {
      return;
    }
    const timer = window.setTimeout(() => setCopied(null), 1_400);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const copyValue = (kind: "name" | "path" | "branch", value: string) => {
    void copyText(value).then((copiedOk) => {
      if (copiedOk) {
        setCopied(kind);
      }
    });
  };

  const remoteBadge = remoteRepo ? remoteTabBadge(remoteRepo) : null;
  const staleBranchCount =
    (repository.branches?.mergedCount ?? 0) +
    (repository.branches?.goneCount ?? 0);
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

  const modified = unstagedWithoutConflicts(repository);
  const nested = nestedRepositoryParent(root, repository.path);
  const lineDelta = visibleLineDelta(
    repository.additions,
    repository.deletions,
  );

  return (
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
          onClick={() => onSelectTab("branches")}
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
        {repository.hygiene.hasDetachedHead && repository.branch !== "HEAD" ? (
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
          onClick={() => onSelectTab("commits")}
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
          {root && onToggleGroupMembership && onCreateGroupWithRepos
            ? (() => {
                const repoRelPath = normalizeGroupRepoPath(
                  repositoryRelativePath(root, repository.path, repository.name),
                );
                const memberGroupCount = groups.filter((group) =>
                  groupContainsRepo(group, repoRelPath),
                ).length;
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
                                void onToggleGroupMembership(
                                  group.id,
                                  repoRelPath,
                                );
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
              })()
            : null}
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
          idx <span className="text-foreground/80">{repository.staged}</span>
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
          ? <span className="text-foreground/80">{repository.untracked}</span>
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
                onSelectTab(value);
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
              {filesCount > 0 ? (
                <span className="font-mono text-[9.5px] text-muted-foreground/80 tabular">
                  {filesCount}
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
                {localBranchesCount}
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
  );
});
