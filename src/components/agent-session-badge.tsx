import type { MouseEvent } from "react";

import type {
  AgentSource,
  AgentState,
  HarnessKind,
} from "@/lib/contracts";
import { agentStateLabel, harnessDisplayName } from "@/lib/agents";
import { cn } from "@/lib/utils";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";

const STATE_DOT: Record<AgentState, string> = {
  working: "bg-agent agent-pulse",
  idle: "bg-agent/60",
  unknown: "border border-agent/70 bg-agent/25",
};

export type BadgeableAgentSession = {
  harness: HarnessKind;
  source: AgentSource;
  blockId?: number;
  pid?: number;
  tabName: string;
  title: string;
  state: AgentState;
};

export function AgentSessionBadge({
  session,
  onFocus,
  compact = true,
}: {
  session: BadgeableAgentSession;
  onFocus?: (blockId: number) => void;
  compact?: boolean;
}) {
  const isTern =
    session.source === "tern" &&
    session.blockId !== undefined &&
    onFocus !== undefined;
  const stateLabel =
    session.source === "process" ? "running" : agentStateLabel(session.state);
  const harnessTitle = harnessDisplayName(session.harness);

  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    if (session.blockId !== undefined && onFocus) {
      onFocus(session.blockId);
    }
  };

  const badgeClasses = cn(
    "inline-flex h-4 shrink-0 items-center gap-1 rounded border border-agent/30 bg-agent/10 px-1 font-mono text-[9px] text-agent transition-colors outline-none focus-visible:ring-2 focus-visible:ring-agent/40",
    isTern && "hover:bg-agent/20",
    compact ? "max-w-24" : "max-w-44",
  );

  const badgeInner = (
    <>
      <span
        aria-hidden
        className={cn(
          "size-1 shrink-0 rounded-full",
          session.source === "process"
            ? "bg-agent/80"
            : STATE_DOT[session.state],
        )}
      />
      <span className="uppercase tracking-[0.08em]">{session.harness}</span>
      {compact ? null : (
        <span className="truncate tracking-normal normal-case">
          {session.source === "process" && session.pid !== undefined
            ? `pid ${session.pid}`
            : session.tabName}
        </span>
      )}
    </>
  );

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        {isTern ? (
          <button
            type="button"
            onClick={handleClick}
            aria-label={`${harnessTitle} session ${session.title}, ${stateLabel}. Focus in Tern`}
            className={badgeClasses}
          >
            {badgeInner}
          </button>
        ) : (
          <span
            tabIndex={0}
            aria-label={`${harnessTitle} local process${session.pid !== undefined ? `, PID ${session.pid}` : ""}`}
            className={badgeClasses}
          >
            {badgeInner}
          </span>
        )}
      </TooltipTrigger>
      <TooltipContent
        side="bottom"
        className="max-w-80 text-[11px] leading-relaxed"
      >
        <p className="font-medium">
          {session.title} · {stateLabel}
        </p>
        {session.source === "tern" && session.blockId !== undefined ? (
          <>
            <p className="font-mono opacity-80">
              {session.harness} · {session.tabName} · block {session.blockId}
            </p>
            <p className="opacity-80">
              {session.state === "working"
                ? "Session working; click to focus it in Tern."
                : session.state === "idle"
                  ? "Session idle and stable; click to focus it in Tern."
                  : "State not reported by Tern; no activity is assumed."}
            </p>
          </>
        ) : (
          <>
            <p className="font-mono opacity-80">
              {harnessTitle} · local process
              {session.pid !== undefined ? ` · PID ${session.pid}` : ""}
            </p>
            <p className="opacity-80">
              Detected locally from process working directory (read-only).
            </p>
          </>
        )}
        <p className="opacity-60">No session content is read.</p>
      </TooltipContent>
    </Tooltip>
  );
}
