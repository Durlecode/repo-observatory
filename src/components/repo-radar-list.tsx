import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
} from "react";
import {
  CheckIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  Code2Icon,
  CopyIcon,
  CrosshairIcon,
  EyeOffIcon,
  FolderIcon,
  FolderOpenIcon,
  GitForkIcon,
  ScissorsIcon,
  SquareTerminalIcon,
  StarIcon,
  TagIcon,
  ZapIcon,
} from "lucide-react";

import { AgentSessionBadge } from "@/components/agent-session-badge";
import { StatusDot } from "@/components/status-dot";
import { ThreeClockTooltipContent } from "@/components/three-clock-popover";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import {
  repositoryDotStatus,
  selectedActivity,
} from "@/lib/activity";
import { agentSessionKey, preferredAgentSession } from "@/lib/agents";
import { copyText } from "@/lib/clipboard";
import { FILE_MANAGER_LABEL, formatShortcut } from "@/lib/platform";
import type {
  ActiveAgentSession,
  NonGitFolder,
  RemoteSnapshot,
  RepoRemoteSnapshot,
  RepositorySummary,
  UnversionedAgentSession,
  WorktreeOverlap,
} from "@/lib/contracts";
import { remoteRadarSignals, type CiFailureShift } from "@/lib/remote";
import type {
  TombaughBaseline,
  TombaughComparison,
  TombaughDelta,
} from "@/lib/tombaugh";
import {
  formatActivityAge,
  nestedRepositoryParent,
  pluralize,
  staleBranchBadge,
  submoduleBadge,
  unstagedWithoutConflicts,
  visibleLineDelta,
} from "@/lib/format";
import { cn } from "@/lib/utils";

const EMPTY_FLASH_TOKENS: Readonly<Record<string, number>> = {};
const NO_SESSIONS: readonly ActiveAgentSession[] = [];
const NO_NON_GIT_FOLDERS: readonly NonGitFolder[] = [];
const EMPTY_UNVERSIONED_SESSIONS: ReadonlyMap<string, UnversionedAgentSession[]> =
  new Map();

function AgentPill() {
  return (
    <span className="inline-flex h-4 shrink-0 items-center rounded border border-agent/30 bg-agent/10 px-1 font-mono text-[9px] uppercase tracking-[0.08em] text-agent">
      agent
    </span>
  );
}

function WorktreePill({ worktrees }: { worktrees: RepositorySummary["worktrees"] }) {
  const label = worktrees.length > 1 ? `${worktrees.length} wt` : "wt";

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          tabIndex={0}
          className="inline-flex h-4 shrink-0 items-center gap-1 rounded border border-border/70 bg-muted/40 px-1 font-mono text-[9px] text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
        >
          <GitForkIcon aria-hidden className="size-2.5" />
          {label}
        </span>
      </TooltipTrigger>
      <TooltipContent
        side="bottom"
        className="max-w-80 space-y-1 text-[11px] leading-relaxed"
      >
        <p className="font-medium">Linked worktrees</p>
        <ul className="space-y-0.5">
          {worktrees.map((worktree) => (
            <li key={worktree.path} className="flex min-w-0 gap-1.5">
              <span className="shrink-0 font-mono opacity-80">
                {worktree.branch ?? "Detached HEAD"}
              </span>
              <span className="truncate font-mono opacity-60">
                {worktree.path}
              </span>
            </li>
          ))}
        </ul>
      </TooltipContent>
    </Tooltip>
  );
}

function WorktreeOverlapPill({
  overlaps,
}: {
  overlaps: readonly WorktreeOverlap[];
}) {
  const totalPaths = overlaps.reduce((sum, item) => sum + item.totalPaths, 0);
  if (totalPaths === 0) {
    return null;
  }
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          tabIndex={0}
          className="inline-flex h-4 shrink-0 items-center gap-0.5 rounded border border-warning/45 bg-warning/10 px-1 font-mono text-[9px] text-warning tabular outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
        >
          <ScissorsIcon aria-hidden className="size-2.5" />
          {totalPaths}
        </span>
      </TooltipTrigger>
      <TooltipContent
        side="bottom"
        className="max-w-80 space-y-1.5 text-[11px] leading-relaxed"
      >
        <p className="font-medium text-warning">
          Overlapping edits across sibling worktrees
        </p>
        <ul className="space-y-1">
          {overlaps.map((overlap) => (
            <li key={overlap.siblingId} className="space-y-0.5">
              <p className="font-mono text-[10px]">
                <span className="text-foreground">{overlap.siblingName}</span>{" "}
                <span className="opacity-70">({overlap.siblingBranch})</span>
              </p>
              <p className="truncate font-mono text-[10px] opacity-80">
                {overlap.paths.slice(0, 3).join(", ")}
                {overlap.totalPaths > 3
                  ? ` (+${overlap.totalPaths - 3} more)`
                  : ""}
              </p>
            </li>
          ))}
        </ul>
      </TooltipContent>
    </Tooltip>
  );
}

function HygienePill({
  label,
  hint,
  tone,
  shifted = false,
}: {
  label: string;
  hint: string;
  tone?: string;
  shifted?: boolean;
}) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          tabIndex={0}
          className={cn(
            "inline-flex h-4 shrink-0 items-center gap-1 rounded border border-border/60 bg-muted/30 px-1 font-mono text-[9px] text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/50",
            tone,
          )}
        >
          {shifted ? (
            <span
              aria-hidden
              className="size-1.5 rounded-full bg-background ring-1 ring-current"
            />
          ) : null}
          {label}
        </span>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="max-w-72 text-[11px] leading-relaxed">
        {hint}
      </TooltipContent>
    </Tooltip>
  );
}

function Metric({
  label,
  value,
  hint,
  tone,
}: {
  label: string;
  value: number | string;
  hint: string;
  tone?: string;
}) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          tabIndex={0}
          className={cn(
            "inline-flex shrink-0 items-baseline gap-1 rounded font-mono text-[10px] tabular outline-none focus-visible:ring-1 focus-visible:ring-ring/40",
            tone,
          )}
        >
          <span className="text-muted-foreground/55">{label}</span>
          <span>{value}</span>
        </span>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="text-[11px]">
        {hint}
      </TooltipContent>
    </Tooltip>
  );
}

function RowAction({
  label,
  onClick,
  children,
  showLabel = false,
  pressed,
  disabled = false,
}: {
  label: string;
  onClick: (event: MouseEvent<HTMLButtonElement>) => void;
  children: ReactNode;
  showLabel?: boolean;
  pressed?: boolean;
  disabled?: boolean;
}) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size={showLabel ? "xs" : "icon-xs"}
          aria-label={label}
          aria-pressed={pressed}
          disabled={disabled}
          className={cn(
            "size-6 text-muted-foreground hover:text-foreground disabled:opacity-40",
            showLabel && "h-6 w-auto gap-1 px-1.5 text-[10px]",
          )}
          onClick={onClick}
        >
          {children}
          {showLabel ? <span>{label}</span> : null}
        </Button>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="text-[11px]">
        {label}
      </TooltipContent>
    </Tooltip>
  );
}

function BranchCell({
  repository,
  displayBranch,
}: {
  repository: RepositorySummary;
  displayBranch: string;
}) {
  const hygiene = repository.hygiene;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          tabIndex={0}
          className="block min-w-0 truncate font-mono text-[11.5px] text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
        >
          {displayBranch || "no branch"}
        </span>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="max-w-80 space-y-0.5 text-[11px] leading-relaxed">
        <p className="font-mono font-medium">{repository.branch || "no branch"}</p>
        <p className="opacity-75">
          {repository.upstream
            ? `Upstream ${repository.upstream}`
            : "No local upstream"}
          {repository.behind > 0
            ? ` · ${pluralize(repository.behind, "commit behind", "commits behind")}`
            : ""}
        </p>
        {hygiene.behindUpstream ? (
          <p className="text-warning">Signal: branch behind its upstream.</p>
        ) : null}
        {hygiene.hasDetachedHead ? (
          <p className="text-info">Signal: detached HEAD (no tracked branch).</p>
        ) : null}
        {hygiene.usesLegacyMaster ? (
          <p className="opacity-75">
            Observed local branch name is still master. Local signal only, with
            no conclusion about the remote default branch.
          </p>
        ) : null}
        {hygiene.canFastForward ? (
          <p className="opacity-75">
            Local fast-forward hint, with no merge authorization.
          </p>
        ) : null}
        {hygiene.hasAgentsDoc ? (
          <p className="opacity-75">AGENTS.md or CLAUDE.md present at the root.</p>
        ) : null}
      </TooltipContent>
    </Tooltip>
  );
}

function RepositoryRow({
  root,
  repository,
  remoteRepo,
  remoteGeneratedAt,
  ciFailureShift,
  tombaughDelta,
  sessionStartedAtMs,
  sessions,
  now,
  cursor,
  inspected,
  pinned,
  pinDisabled,
  flashToken,
  onCursorChange,
  onSelect,
  onOpenFinder,
  onOpenTerminal,
  onOpenEditor,
  editorLabel,
  onTogglePin,
  onOpenPalette,
  onFocusAgentSession,
  registerRow,
}: {
  root: string | null;
  repository: RepositorySummary;
  remoteRepo?: RepoRemoteSnapshot;
  remoteGeneratedAt?: string;
  ciFailureShift?: CiFailureShift | null;
  tombaughDelta?: TombaughDelta | null;
  sessionStartedAtMs: number;
  sessions: readonly ActiveAgentSession[];
  now: number;
  cursor: boolean;
  inspected: boolean;
  pinned: boolean;
  pinDisabled: boolean;
  flashToken: number | undefined;
  onCursorChange: (id: string) => void;
  onSelect: (id: string) => void;
  onOpenFinder: (path: string) => void;
  onOpenTerminal: (path: string) => void;
  onOpenEditor: (path: string) => void;
  editorLabel: string;
  onTogglePin: (id: string) => void;
  onOpenPalette: (id: string, trigger?: HTMLElement | null) => void;
  onFocusAgentSession: (blockId: number) => void;
  registerRow: (id: string, node: HTMLLIElement | null) => void;
}) {
  const [copied, setCopied] = useState<"name" | "path" | null>(null);
  useEffect(() => {
    if (copied === null) {
      return;
    }
    const timer = window.setTimeout(() => setCopied(null), 1_200);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const dotStatus = repositoryDotStatus(repository, now);
  const activity = selectedActivity(repository);
  const activityLabel = activity
    ? activity.source === "estimated"
      ? `~${formatActivityAge(activity.at, now)}`
      : formatActivityAge(activity.at, now)
    : "—";

  const modified = unstagedWithoutConflicts(repository);
  const delta = visibleLineDelta(repository.additions, repository.deletions);
  const nested = nestedRepositoryParent(root, repository.path);
  const preferredSession = preferredAgentSession(sessions, repository.id);
  const agentBranch = repository.branch.startsWith("agent/")
    ? repository.branch.slice("agent/".length)
    : repository.branch;
  const showLegacyMaster =
    repository.hygiene.usesLegacyMaster && agentBranch !== "master";
  const staleBranches = staleBranchBadge(repository.branches);
  const submodulePill = submoduleBadge(
    repository.submodules,
    repository.submoduleCount,
    remoteRepo?.probe?.submodules,
    remoteRepo?.probe?.checkedAt ?? remoteGeneratedAt,
    now,
  );
  const remoteSignals = remoteRadarSignals(
    remoteRepo,
    remoteGeneratedAt,
    now,
    repository.branch,
  );

  const handleCopy = (
    kind: "name" | "path",
    value: string,
    event: MouseEvent<HTMLButtonElement>,
  ) => {
    event.stopPropagation();
    void copyText(value).then((copiedOk) => {
      if (copiedOk) {
        setCopied(kind);
      }
    });
  };

  return (
    <li
      data-inspected={inspected ? "true" : undefined}
      data-cursor={cursor ? "true" : undefined}
      ref={(node) => registerRow(repository.id, node)}
      onFocusCapture={() => onCursorChange(repository.id)}
      onClick={() => onSelect(repository.id)}
      className={cn(
        "radar-row group relative h-[45px] cursor-default border-b border-border/50 transition-colors",
        cursor
          ? "bg-accent/70"
          : inspected
            ? "bg-accent/30"
            : "hover:bg-accent/30 focus-within:bg-accent/30",
      )}
    >
      {flashToken !== undefined ? (
        <span
          key={flashToken}
          aria-hidden
          className="row-flash pointer-events-none absolute inset-0"
        />
      ) : null}
      {inspected ? (
        <span aria-hidden className="absolute inset-y-0 left-0 w-[2px] bg-agent" />
      ) : null}

      <div className="flex min-w-0 items-center gap-2">
        <StatusDot status={dotStatus} />
        {pinned ? (
          <StarIcon
            aria-label="Pinned repository"
            className="size-2.5 shrink-0 fill-current text-warning/80"
          />
        ) : null}
        <button
          type="button"
          data-repo-trigger={repository.id}
          aria-current={inspected ? "true" : undefined}
          onClick={(event) => {
            event.stopPropagation();
            onSelect(repository.id);
          }}
          className="min-w-0 flex-1 rounded-sm text-left outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
        >
          <span className="flex max-w-full min-w-0 items-center gap-1.5">
            <span className="min-w-0 truncate text-[13px] font-medium tracking-[-0.01em]">
              {repository.name}
            </span>
            {nested ? (
              <Tooltip>
                <TooltipTrigger asChild>
                  <span className="max-w-28 shrink-0 truncate rounded border border-border/50 bg-muted/35 px-1 font-mono text-[9.5px] leading-4 text-muted-foreground">
                    {nested.compact}
                  </span>
                </TooltipTrigger>
                <TooltipContent
                  side="bottom"
                  className="max-w-96 space-y-0.5 text-[11px] leading-relaxed"
                >
                  <p className="font-mono font-medium">{nested.relativePath}</p>
                  <p className="opacity-75">
                    Nested inside {nested.full}. Exclude a parent folder in
                    Settings ({formatShortcut(",")}) to hide archived copies.
                  </p>
                </TooltipContent>
              </Tooltip>
            ) : null}
          </span>
        </button>
        {repository.isAgentBranch ? <AgentPill /> : null}
        {preferredSession ? (
          <AgentSessionBadge
            session={preferredSession}
            onFocus={onFocusAgentSession}
          />
        ) : null}
        {repository.isWorktree || repository.worktrees.length > 1 ? (
          <WorktreePill worktrees={repository.worktrees} />
        ) : null}
        {showLegacyMaster ? (
          <HygienePill
            label="master"
            hint="The observed local branch name is still master: a local historical signal, with no conclusion about the remote default branch. The Align filter flags it; the app runs no migration."
          />
        ) : null}
        {repository.hygiene.hasDetachedHead && repository.branch !== "HEAD" ? (
          <HygienePill
            label="detached"
            hint="The main worktree is on a detached HEAD; no branch name is tracked."
          />
        ) : null}
        {repository.worktreeOverlaps &&
        repository.worktreeOverlaps.length > 0 ? (
          <WorktreeOverlapPill overlaps={repository.worktreeOverlaps} />
        ) : null}
        {staleBranches ? (
          <HygienePill
            label={staleBranches.label}
            hint={staleBranches.hint}
            tone={
              staleBranches.hasGone
                ? "border-warning/35 bg-warning/10 text-warning"
                : undefined
            }
          />
        ) : null}
        {submodulePill ? (
          <HygienePill
            label={submodulePill.label}
            hint={submodulePill.hint}
            tone={
              submodulePill.severity === "warning"
                ? "border-warning/35 bg-warning/10 text-warning"
                : submodulePill.severity === "info"
                  ? "border-info/35 bg-info/10 text-info"
                  : undefined
            }
          />
        ) : null}
        {remoteSignals.map((signal) => {
          const ciShifted =
            signal.kind === "ci_failed" && ciFailureShift != null;
          const shiftHint = ciShifted
            ? `${signal.hint} Failure composition shifted${
                ciFailureShift.addedJobs.length > 0
                  ? ` (+${ciFailureShift.addedJobs.join(", ")})`
                  : ""
              }${
                ciFailureShift.removedJobs.length > 0
                  ? ` (−${ciFailureShift.removedJobs.join(", ")})`
                  : ""
              }.`
            : signal.hint;
          return (
            <HygienePill
              key={signal.kind}
              label={signal.label}
              hint={shiftHint}
              shifted={ciShifted}
              tone={
                signal.tone === "danger"
                  ? "border-danger/35 bg-danger/10 text-danger"
                  : signal.tone === "warning"
                    ? "border-warning/35 bg-warning/10 text-warning"
                    : signal.tone === "info"
                      ? "border-info/35 bg-info/10 text-info"
                      : undefined
              }
            />
          );
        })}
        {tombaughDelta && tombaughDelta.chips.length > 0
          ? tombaughDelta.chips.slice(0, 2).map((chip) => (
              <span
                key={chip}
                className="inline-flex h-4 shrink-0 items-center rounded border border-info/35 bg-info/10 px-1 font-mono text-[9px] text-info tabular"
              >
                {chip}
              </span>
            ))
          : null}
      </div>

      <BranchCell repository={repository} displayBranch={agentBranch} />

      <div className="flex min-w-0 items-center justify-end gap-2 overflow-hidden">
        {repository.conflicts > 0 ? (
          <span className="shrink-0 rounded border border-danger/30 bg-danger/10 px-1 font-mono text-[9.5px] tabular text-danger">
            {repository.conflicts} U
          </span>
        ) : null}
        {delta.additions !== null || delta.deletions !== null ? (
          <span className="inline-flex shrink-0 items-baseline gap-1 font-mono text-[10px] tabular">
            {delta.additions !== null ? (
              <span className="text-success">+{delta.additions}</span>
            ) : null}
            {delta.deletions !== null ? (
              <span className="text-danger">−{delta.deletions}</span>
            ) : null}
          </span>
        ) : null}
        {repository.staged > 0 ? (
          <Metric
            label="idx"
            value={repository.staged}
            hint={pluralize(repository.staged, "staged file", "staged files")}
          />
        ) : null}
        {modified > 0 ? (
          <Metric
            label="mod"
            value={modified}
            hint={`${pluralize(modified, "unstaged file", "unstaged files")} outside conflicts`}
            tone="text-warning"
          />
        ) : null}
        {repository.untracked > 0 ? (
          <Metric
            label="?"
            value={repository.untracked}
            hint={pluralize(repository.untracked, "untracked file", "untracked files")}
          />
        ) : null}
        {repository.ahead > 0 ? (
          <Metric
            label="↑"
            value={repository.ahead}
            hint={pluralize(repository.ahead, "commit ahead", "commits ahead")}
            tone="text-info"
          />
        ) : null}
        {repository.behind > 0 ? (
          <Metric
            label="↓"
            value={repository.behind}
            hint={pluralize(repository.behind, "commit behind", "commits behind")}
            tone="text-info"
          />
        ) : null}
      </div>

      <Tooltip>
        <TooltipTrigger asChild>
          <span
            tabIndex={0}
            className="block shrink-0 whitespace-nowrap text-right font-mono text-[11px] text-muted-foreground tabular outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
          >
            {activityLabel}
          </span>
        </TooltipTrigger>
        <TooltipContent
          side="bottom"
          className="max-w-80 text-[11px] leading-relaxed"
        >
          <ThreeClockTooltipContent
            activity={repository.activity}
            estimate={repository.localModificationEstimate}
            remote={remoteRepo}
            sessionStartedAtMs={sessionStartedAtMs}
            now={now}
          />
        </TooltipContent>
      </Tooltip>

      <div className="radar-actions pointer-events-none z-10 opacity-0 transition-opacity group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:pointer-events-auto group-focus-within:opacity-100">
        <RowAction
          label="Actions"
          showLabel
          onClick={(event) => {
            event.stopPropagation();
            onOpenPalette(repository.id, event.currentTarget);
          }}
        >
          <ZapIcon />
        </RowAction>
        <RowAction
          label={pinned ? "Unpin" : "Pin"}
          pressed={pinned}
          disabled={pinDisabled}
          onClick={(event) => {
            event.stopPropagation();
            onTogglePin(repository.id);
          }}
        >
          <StarIcon className={pinned ? "fill-current text-warning" : undefined} />
        </RowAction>
        <RowAction
          label={`Open in ${editorLabel}`}
          onClick={(event) => {
            event.stopPropagation();
            onOpenEditor(repository.path);
          }}
        >
          <Code2Icon />
        </RowAction>
        <RowAction
          label={`Open in ${FILE_MANAGER_LABEL}`}
          onClick={(event) => {
            event.stopPropagation();
            onOpenFinder(repository.path);
          }}
        >
          <FolderOpenIcon />
        </RowAction>
        <RowAction
          label="Open in Terminal"
          onClick={(event) => {
            event.stopPropagation();
            onOpenTerminal(repository.path);
          }}
        >
          <SquareTerminalIcon />
        </RowAction>
        <RowAction
          label={copied === "name" ? "Name copied" : "Copy name"}
          onClick={(event) => handleCopy("name", repository.name, event)}
        >
          {copied === "name" ? (
            <CheckIcon className="text-success" />
          ) : (
            <TagIcon />
          )}
        </RowAction>
        <RowAction
          label={copied === "path" ? "Path copied" : "Copy path"}
          onClick={(event) => handleCopy("path", repository.path, event)}
        >
          {copied === "path" ? (
            <CheckIcon className="text-success" />
          ) : (
            <CopyIcon />
          )}
        </RowAction>
      </div>
    </li>
  );
}

function NonGitFolderRow({
  folder,
  sessions,
  editorLabel,
  excludeDisabled,
  onOpenFinder,
  onOpenTerminal,
  onOpenEditor,
  onExcludeFolder,
  onFocusAgentSession,
}: {
  folder: NonGitFolder;
  sessions: readonly UnversionedAgentSession[];
  editorLabel: string;
  excludeDisabled: boolean;
  onOpenFinder: (path: string) => void;
  onOpenTerminal: (path: string) => void;
  onOpenEditor: (path: string) => void;
  onExcludeFolder?: (folderName: string) => void;
  onFocusAgentSession: (blockId: number) => void;
}) {
  const hasLiveAgents = sessions.length > 0;
  return (
    <li
      className={cn(
        "group flex h-9 items-center gap-2 border-b border-border/50 px-3 transition-colors",
        hasLiveAgents
          ? "border-agent/20 bg-agent/[0.06] hover:bg-agent/[0.1]"
          : "hover:bg-accent/30",
      )}
    >
      <FolderIcon
        aria-hidden
        className={cn(
          "size-3.5 shrink-0",
          hasLiveAgents ? "text-agent" : "text-muted-foreground/70",
        )}
      />
      <span
        className="min-w-0 truncate text-[12px] font-medium"
        title={folder.path}
      >
        {folder.name}
      </span>
      <span className="inline-flex h-4 shrink-0 items-center rounded border border-border/60 bg-muted/40 px-1 font-mono text-[9px] text-muted-foreground">
        no .git
      </span>
      {sessions.map((session) => (
        <AgentSessionBadge
          key={agentSessionKey(session)}
          session={session}
          onFocus={onFocusAgentSession}
        />
      ))}
      <div className="ml-auto flex shrink-0 items-center gap-0.5">
        <RowAction
          label={`Open in ${editorLabel}`}
          onClick={(event) => {
            event.stopPropagation();
            onOpenEditor(folder.path);
          }}
        >
          <Code2Icon />
        </RowAction>
        <RowAction
          label={`Open in ${FILE_MANAGER_LABEL}`}
          onClick={(event) => {
            event.stopPropagation();
            onOpenFinder(folder.path);
          }}
        >
          <FolderOpenIcon />
        </RowAction>
        <RowAction
          label="Open in Terminal"
          onClick={(event) => {
            event.stopPropagation();
            onOpenTerminal(folder.path);
          }}
        >
          <SquareTerminalIcon />
        </RowAction>
        {onExcludeFolder ? (
          <RowAction
            label={`Exclude ${folder.name}`}
            disabled={excludeDisabled}
            onClick={(event) => {
              event.stopPropagation();
              onExcludeFolder(folder.name);
            }}
          >
            <EyeOffIcon />
          </RowAction>
        ) : null}
      </div>
    </li>
  );
}

export const RepoRadarList = memo(function RepoRadarList({
  root = null,
  repositories,
  remoteSnapshot = null,
  ciFailureShifts,
  tombaughBaseline = null,
  tombaughComparison = null,
  tombaughPeeking = false,
  sessionStartedAtMs,
  nonGitFolders = NO_NON_GIT_FOLDERS,
  unversionedSessionsByPath = EMPTY_UNVERSIONED_SESSIONS,
  selectedId,
  cursorId,
  cursorFocusToken,
  flashedRepos = EMPTY_FLASH_TOKENS,
  sessionsByRepository,
  pinnedRepos,
  pinDisabled = false,
  excludeDisabled = false,
  now,
  onCursorChange,
  onSelect,
  onOpenFinder,
  onOpenTerminal,
  onOpenEditor,
  editorLabel,
  onTogglePin,
  onExcludeFolder,
  onOpenPalette,
  onFocusAgentSession,
}: {
  root?: string | null;
  repositories: readonly RepositorySummary[];
  remoteSnapshot?: RemoteSnapshot | null;
  ciFailureShifts?: Readonly<Record<string, CiFailureShift>>;
  tombaughBaseline?: TombaughBaseline | null;
  tombaughComparison?: TombaughComparison | null;
  tombaughPeeking?: boolean;
  sessionStartedAtMs: number;
  nonGitFolders?: readonly NonGitFolder[];
  unversionedSessionsByPath?: ReadonlyMap<string, UnversionedAgentSession[]>;
  selectedId: string | null;
  cursorId: string | null;
  cursorFocusToken: number;
  flashedRepos?: Readonly<Record<string, number>>;
  sessionsByRepository: ReadonlyMap<string, ActiveAgentSession[]>;
  pinnedRepos: readonly string[];
  pinDisabled?: boolean;
  excludeDisabled?: boolean;
  now: number;
  onCursorChange: (id: string) => void;
  onSelect: (id: string) => void;
  onOpenFinder: (path: string) => void;
  onOpenTerminal: (path: string) => void;
  onOpenEditor: (path: string) => void;
  editorLabel: string;
  onTogglePin: (id: string) => void;
  onExcludeFolder?: (folderName: string) => void;
  onOpenPalette: (id: string, trigger?: HTMLElement | null) => void;
  onFocusAgentSession: (blockId: number) => void;
}) {
  const [quietFoldersExpanded, setQuietFoldersExpanded] = useState(false);
  const rowsRef = useRef(new Map<string, HTMLLIElement>());
  const lastFocusTokenRef = useRef(cursorFocusToken);

  const activeNonGitFolders = nonGitFolders.filter(
    (folder) => (unversionedSessionsByPath.get(folder.path)?.length ?? 0) > 0,
  );
  const quietNonGitFolders = nonGitFolders.filter(
    (folder) => (unversionedSessionsByPath.get(folder.path)?.length ?? 0) === 0,
  );

  const registerRow = useCallback(
    (id: string, node: HTMLLIElement | null) => {
      if (node) {
        rowsRef.current.set(id, node);
      } else {
        rowsRef.current.delete(id);
      }
    },
    [],
  );

  useEffect(() => {
    if (cursorId === null) {
      return;
    }
    rowsRef.current.get(cursorId)?.scrollIntoView({ block: "nearest" });
  }, [cursorId]);

  useLayoutEffect(() => {
    if (cursorFocusToken === lastFocusTokenRef.current) {
      return;
    }
    lastFocusTokenRef.current = cursorFocusToken;
    if (cursorFocusToken === 0 || cursorId === null) {
      return;
    }
    rowsRef.current
      .get(cursorId)
      ?.querySelector<HTMLButtonElement>("button[data-repo-trigger]")
      ?.focus({ preventScroll: true });
  }, [cursorFocusToken, cursorId]);

  if (
    repositories.length === 0 &&
    activeNonGitFolders.length === 0 &&
    quietNonGitFolders.length === 0
  ) {
    return (
      <p className="px-4 py-10 text-center text-[11.5px] text-muted-foreground">
        No repositories match this filter or search.
      </p>
    );
  }

  const peekingBaseline = tombaughBaseline !== null && tombaughPeeking;
  const visibleIds = new Set(repositories.map((repo) => repo.id));
  const renderedRepositories = peekingBaseline
    ? tombaughBaseline.order
        .filter(
          (id) =>
            id in tombaughBaseline.entries &&
            (visibleIds.has(id) ||
              (tombaughComparison?.removedIds.includes(id) ?? false)),
        )
        .map((id) => tombaughBaseline.entries[id]!.summary)
    : repositories;

  return (
    <div className="scroll-thin min-h-0 flex-1 overflow-x-hidden overflow-y-auto">
      {peekingBaseline ? (
        <div
          role="status"
          className="sticky top-0 z-20 flex h-6 items-center gap-2 border-b border-info/40 bg-info/15 px-3 font-mono text-[10px] text-info backdrop-blur-sm"
        >
          <CrosshairIcon aria-hidden className="size-3 shrink-0" />
          <span className="font-medium tracking-[0.06em] uppercase">
            Reference baseline
          </span>
          <span className="opacity-80 tabular">
            {new Date(tombaughBaseline.capturedAt).toLocaleTimeString(
              undefined,
              {
                hour: "2-digit",
                minute: "2-digit",
                second: "2-digit",
              },
            )}
          </span>
          <span className="ml-auto text-[9.5px] opacity-80">
            Release Space or click Peek to return to live
          </span>
        </div>
      ) : null}
      {activeNonGitFolders.length > 0 ? (
        <section aria-label="Unversioned folders with active agents">
          <div className="flex items-center gap-2 border-b border-agent/25 bg-agent/10 px-3 py-1 font-mono text-[9.5px] tracking-[0.08em] text-agent uppercase">
            <span>
              Live agent in unversioned{" "}
              {pluralize(activeNonGitFolders.length, "folder", "folders")}
            </span>
          </div>
          <ul className="m-0 list-none p-0">
            {activeNonGitFolders.map((folder) => (
              <NonGitFolderRow
                key={folder.path}
                folder={folder}
                sessions={unversionedSessionsByPath.get(folder.path) ?? []}
                editorLabel={editorLabel}
                excludeDisabled={excludeDisabled}
                onOpenFinder={onOpenFinder}
                onOpenTerminal={onOpenTerminal}
                onOpenEditor={onOpenEditor}
                onExcludeFolder={onExcludeFolder}
                onFocusAgentSession={onFocusAgentSession}
              />
            ))}
          </ul>
        </section>
      ) : null}

      {renderedRepositories.length > 0 ? (
        <ul aria-label="Repositories" className="m-0 list-none p-0">
          {renderedRepositories.map((repository) => (
            <RepositoryRow
              key={repository.id}
              root={root}
              repository={repository}
              remoteRepo={remoteSnapshot?.repositories[repository.id]}
              remoteGeneratedAt={remoteSnapshot?.generatedAt}
              ciFailureShift={
                peekingBaseline
                  ? null
                  : (ciFailureShifts?.[repository.id] ?? null)
              }
              tombaughDelta={
                peekingBaseline
                  ? null
                  : (tombaughComparison?.deltas.get(repository.id) ?? null)
              }
              sessionStartedAtMs={sessionStartedAtMs}
              sessions={sessionsByRepository.get(repository.id) ?? NO_SESSIONS}
              now={now}
              cursor={cursorId === repository.id}
              inspected={selectedId === repository.id}
              pinned={pinnedRepos.includes(repository.id)}
              pinDisabled={pinDisabled}
              flashToken={flashedRepos[repository.id]}
              onCursorChange={onCursorChange}
              onSelect={onSelect}
              onOpenFinder={onOpenFinder}
              onOpenTerminal={onOpenTerminal}
              onOpenEditor={onOpenEditor}
              editorLabel={editorLabel}
              onTogglePin={onTogglePin}
              onOpenPalette={onOpenPalette}
              onFocusAgentSession={onFocusAgentSession}
              registerRow={registerRow}
            />
          ))}
        </ul>
      ) : activeNonGitFolders.length === 0 ? (
        <p className="px-4 py-8 text-center text-[11.5px] text-muted-foreground">
          No repositories match this filter or search.
        </p>
      ) : null}

      {quietNonGitFolders.length > 0 ? (
        <section
          aria-label="Unversioned folders"
          className="border-t border-border/50"
        >
          <button
            type="button"
            aria-expanded={quietFoldersExpanded}
            onClick={() => setQuietFoldersExpanded((open) => !open)}
            className="flex h-8 w-full items-center gap-1.5 px-3 text-left font-mono text-[10px] text-muted-foreground transition-colors outline-none hover:bg-accent/30 hover:text-foreground focus-visible:ring-1 focus-visible:ring-ring/40"
          >
            {quietFoldersExpanded ? (
              <ChevronDownIcon aria-hidden className="size-3 shrink-0" />
            ) : (
              <ChevronRightIcon aria-hidden className="size-3 shrink-0" />
            )}
            <span>
              {pluralize(
                quietNonGitFolders.length,
                "unversioned folder",
                "unversioned folders",
              )}{" "}
              (no .git)
            </span>
          </button>
          {quietFoldersExpanded ? (
            <ul className="m-0 list-none border-t border-border/40 p-0">
              {quietNonGitFolders.map((folder) => (
                <NonGitFolderRow
                  key={folder.path}
                  folder={folder}
                  sessions={[]}
                  editorLabel={editorLabel}
                  excludeDisabled={excludeDisabled}
                  onOpenFinder={onOpenFinder}
                  onOpenTerminal={onOpenTerminal}
                  onOpenEditor={onOpenEditor}
                  onExcludeFolder={onExcludeFolder}
                  onFocusAgentSession={onFocusAgentSession}
                />
              ))}
            </ul>
          ) : null}
        </section>
      ) : null}
    </div>
  );
});
