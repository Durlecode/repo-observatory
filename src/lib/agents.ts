import type {
  ActiveAgentSession,
  AgentState,
  PlaybookId,
} from "@/lib/contracts";

export type PlaybookDefinition = {
  id: PlaybookId;
  label: string;
  description: string;
};

/** English labels shown in the command palette, matching the native titles. */
export const PLAYBOOKS: readonly PlaybookDefinition[] = [
  {
    id: "free_session",
    label: "Open agent session",
    description: "Open an omp agent with no imposed objective.",
  },
  {
    id: "realign_branches",
    label: "Realign branches",
    description: "Inspect divergence and propose a lossless realignment.",
  },
  {
    id: "migrate_master_to_main",
    label: "Migrate master to main",
    description: "Evaluate migrating the legacy branch name.",
  },
  {
    id: "audit_changes",
    label: "Audit changes",
    description: "Audit local work, remote divergence, and risks.",
  },
  {
    id: "prepare_commit_mr",
    label: "Prepare commit & MR/PR",
    description: "Prepare a clean commit and merge request without publishing.",
  },
];

export function preferredPlaybookOrder(
  usesLegacyMaster: boolean,
): readonly PlaybookDefinition[] {
  if (!usesLegacyMaster) {
    return PLAYBOOKS;
  }
  return [
    ...PLAYBOOKS.filter(
      (playbook) => playbook.id === "migrate_master_to_main",
    ),
    ...PLAYBOOKS.filter(
      (playbook) => playbook.id !== "migrate_master_to_main",
    ),
  ];
}

const STATE_RANK: Record<AgentState, number> = {
  working: 0,
  idle: 1,
  unknown: 2,
};

/**
 * One badge per repository in the radar. A working session always wins; the
 * backend's repository/block ordering breaks ties deterministically.
 */
export function preferredAgentSession(
  sessions: readonly ActiveAgentSession[],
  repositoryId: string,
): ActiveAgentSession | null {
  let preferred: ActiveAgentSession | null = null;
  for (const session of sessions) {
    if (session.repositoryId !== repositoryId) {
      continue;
    }
    if (
      preferred === null ||
      STATE_RANK[session.state] < STATE_RANK[preferred.state]
    ) {
      preferred = session;
    }
  }
  return preferred;
}

export function groupAgentSessions(
  sessions: readonly ActiveAgentSession[],
  repositoryIds: ReadonlySet<string>,
): ReadonlyMap<string, ActiveAgentSession[]> {
  const grouped = new Map<string, ActiveAgentSession[]>();
  for (const session of sessions) {
    if (!repositoryIds.has(session.repositoryId)) {
      continue;
    }
    const current = grouped.get(session.repositoryId);
    if (current) {
      current.push(session);
    } else {
      grouped.set(session.repositoryId, [session]);
    }
  }
  return grouped;
}

export function agentStateLabel(state: AgentState): string {
  switch (state) {
    case "working":
      return "working";
    case "idle":
      return "idle";
    default:
      return "unknown";
  }
}
