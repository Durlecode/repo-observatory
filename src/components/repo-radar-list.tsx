import {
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
  Code2Icon,
  CopyIcon,
  FolderOpenIcon,
  GitForkIcon,
  SquareTerminalIcon,
  StarIcon,
  ZapIcon,
} from "lucide-react";

import { AgentSessionBadge } from "@/components/agent-session-badge";
import { StatusDot } from "@/components/status-dot";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import {
  LOCAL_ESTIMATE_PARTIAL_NOTE,
  LOCAL_ESTIMATE_SOURCE_NOTE,
  repositoryDotStatus,
  selectedActivity,
} from "@/lib/activity";
import { preferredAgentSession } from "@/lib/agents";
import { copyText } from "@/lib/clipboard";
import type { ActiveAgentSession, RepositorySummary } from "@/lib/contracts";
import {
  formatActivityAge,
  formatExactDateTime,
  pluralize,
  unstagedWithoutConflicts,
  visibleLineDelta,
} from "@/lib/format";
import { cn } from "@/lib/utils";

const EMPTY_FLASH_TOKENS: Readonly<Record<string, number>> = {};
const NO_SESSIONS: readonly ActiveAgentSession[] = [];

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

function HygienePill({ label, hint }: { label: string; hint: string }) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          tabIndex={0}
          className="inline-flex h-4 shrink-0 items-center rounded border border-border/60 bg-muted/30 px-1 font-mono text-[9px] text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
        >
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
  repository,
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
  repository: RepositorySummary;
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
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) {
      return;
    }
    const timer = window.setTimeout(() => setCopied(false), 1_200);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const dotStatus = repositoryDotStatus(repository, now);
  const activity = selectedActivity(repository);
  const activityLabel = activity
    ? activity.source === "estimated"
      ? `~${formatActivityAge(activity.at, now)}`
      : formatActivityAge(activity.at, now)
    : "—";
  const exactActivityDate = activity
    ? `${formatExactDateTime(activity.at)} (${activity.at})`
    : null;
  const activityHint = activity
    ? activity.source === "estimated"
      ? `${LOCAL_ESTIMATE_SOURCE_NOTE}${activity.partial ? ` ${LOCAL_ESTIMATE_PARTIAL_NOTE}` : ""} Exact date: ${exactActivityDate}.`
      : `Git change observed on ${exactActivityDate}. This is not a commit date.`
    : "No usable observed or estimated date for this repository.";

  const modified = unstagedWithoutConflicts(repository);
  const delta = visibleLineDelta(repository.additions, repository.deletions);
  const preferredSession = preferredAgentSession(sessions, repository.id);
  const agentBranch = repository.branch.startsWith("agent/")
    ? repository.branch.slice("agent/".length)
    : repository.branch;
  const showLegacyMaster =
    repository.hygiene.usesLegacyMaster && agentBranch !== "master";

  const handleCopy = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    void copyText(repository.path).then((copiedOk) => {
      if (copiedOk) {
        setCopied(true);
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
          <span className="block max-w-full truncate text-[13px] font-medium tracking-[-0.01em]">
            {repository.name}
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
          {activityHint}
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
          label="Open in Finder"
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
          label={copied ? "Path copied" : "Copy path"}
          onClick={handleCopy}
        >
          {copied ? <CheckIcon className="text-success" /> : <CopyIcon />}
        </RowAction>
      </div>
    </li>
  );
}

export function RepoRadarList({
  repositories,
  selectedId,
  cursorId,
  cursorFocusToken,
  flashedRepos = EMPTY_FLASH_TOKENS,
  sessionsByRepository,
  pinnedRepos,
  pinDisabled = false,
  now,
  onCursorChange,
  onSelect,
  onOpenFinder,
  onOpenTerminal,
  onOpenEditor,
  editorLabel,
  onTogglePin,
  onOpenPalette,
  onFocusAgentSession,
}: {
  repositories: readonly RepositorySummary[];
  selectedId: string | null;
  cursorId: string | null;
  cursorFocusToken: number;
  flashedRepos?: Readonly<Record<string, number>>;
  sessionsByRepository: ReadonlyMap<string, ActiveAgentSession[]>;
  pinnedRepos: readonly string[];
  pinDisabled?: boolean;
  now: number;
  onCursorChange: (id: string) => void;
  onSelect: (id: string) => void;
  onOpenFinder: (path: string) => void;
  onOpenTerminal: (path: string) => void;
  onOpenEditor: (path: string) => void;
  editorLabel: string;
  onTogglePin: (id: string) => void;
  onOpenPalette: (id: string, trigger?: HTMLElement | null) => void;
  onFocusAgentSession: (blockId: number) => void;
}) {
  const rowsRef = useRef(new Map<string, HTMLLIElement>());
  const lastFocusTokenRef = useRef(cursorFocusToken);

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

  if (repositories.length === 0) {
    return (
      <p className="px-4 py-10 text-center text-[11.5px] text-muted-foreground">
        No repositories match this filter or search.
      </p>
    );
  }

  return (
    <ul
      aria-label="Repositories"
      className="scroll-thin m-0 min-h-0 flex-1 list-none overflow-x-hidden overflow-y-auto p-0"
    >
      {repositories.map((repository) => (
        <RepositoryRow
          key={repository.id}
          repository={repository}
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
  );
}
