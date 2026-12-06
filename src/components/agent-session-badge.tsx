import type { MouseEvent } from "react";

import type { ActiveAgentSession } from "@/lib/contracts";
import { agentStateLabel } from "@/lib/agents";
import { cn } from "@/lib/utils";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";

const STATE_DOT: Record<ActiveAgentSession["state"], string> = {
  working: "bg-agent agent-pulse",
  idle: "bg-agent/60",
  unknown: "border border-muted-foreground/60 bg-transparent",
};

export function AgentSessionBadge({
  session,
  onFocus,
  compact = true,
}: {
  session: ActiveAgentSession;
  onFocus: (blockId: number) => void;
  compact?: boolean;
}) {
  const stateLabel = agentStateLabel(session.state);
  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    onFocus(session.blockId);
  };

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          onClick={handleClick}
          aria-label={`omp session ${session.title}, ${stateLabel}. Focus in Tern`}
          className={cn(
            "inline-flex h-4 shrink-0 items-center gap-1 rounded border border-agent/30 bg-agent/10 px-1 font-mono text-[9px] text-agent transition-colors outline-none hover:bg-agent/20 focus-visible:ring-2 focus-visible:ring-agent/40",
            compact ? "max-w-24" : "max-w-44",
          )}
        >
          <span
            aria-hidden
            className={cn("size-1 shrink-0 rounded-full", STATE_DOT[session.state])}
          />
          <span className="uppercase tracking-[0.08em]">omp</span>
          {compact ? null : (
            <span className="truncate tracking-normal normal-case">
              {session.tabName}
            </span>
          )}
        </button>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="max-w-80 text-[11px] leading-relaxed">
        <p className="font-medium">
          {session.title} · {stateLabel}
        </p>
        <p className="font-mono opacity-80">
          omp · {session.tabName} · block {session.blockId}
        </p>
        <p className="opacity-80">
          {session.state === "working"
            ? "Session working; click to focus it in Tern."
            : session.state === "idle"
              ? "Session idle and stable; click to focus it in Tern."
              : "State not reported by Tern; no activity is assumed."}
        </p>
        <p className="opacity-60">No session content is read.</p>
      </TooltipContent>
    </Tooltip>
  );
}
