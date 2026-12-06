import type {
  ActiveAgentSession,
  AgentState,
  HarnessKind,
  PlaybookId,
  PlaybookTarget,
  RepositorySummary,
  UnversionedAgentSession,
} from "@/lib/contracts";
import { repositoryMarkdownContext } from "@/lib/repository-context";

export type PlaybookDefinition = {
  id: PlaybookId;
  label: string;
  description: string;
  objective: string;
  validation: string;
};

/** English labels shown in the command palette, matching the native titles. */
export const PLAYBOOKS: readonly PlaybookDefinition[] = [
  {
    id: "free_session",
    label: "Open agent session",
    description: "Start an agent session with no imposed objective.",
    objective:
      "Open a free agent session in the repository, with no imposed objective.",
    validation:
      "Check the relevant tests, type checking, and lint before proposing anything.",
  },
  {
    id: "realign_branches",
    label: "Realign branches",
    description: "Inspect divergence and propose a lossless realignment.",
    objective:
      "Inspect local and remote branches, then propose a lossless realignment.",
    validation:
      "Check branch state and the absence of lost commits before proposing anything.",
  },
  {
    id: "migrate_master_to_main",
    label: "Migrate master to main",
    description: "Evaluate migrating the legacy branch name.",
    objective:
      "Evaluate a branch migration from master to main and propose a safe plan.",
    validation:
      "Check references, remote protections, and CI before proposing anything.",
  },
  {
    id: "audit_changes",
    label: "Audit changes",
    description: "Audit local work, remote divergence, and risks.",
    objective:
      "Audit local changes, divergence from the remote, and risks before integration.",
    validation:
      "Check diffs, ignored files, and conflict risks before proposing anything.",
  },
  {
    id: "prepare_commit_mr",
    label: "Prepare commit & MR/PR",
    description: "Prepare a clean commit and merge request without publishing.",
    objective:
      "Prepare a clean commit and a merge request, without publishing before authorization.",
    validation:
      "Check tests, lint, the full diff, and the commit message before proposing anything.",
  },
];

export const PLAYBOOK_TARGET_OPTIONS: readonly {
  value: PlaybookTarget;
  label: string;
  shortLabel: string;
}[] = [
  { value: "tern", label: "Tern / omp", shortLabel: "omp" },
  { value: "clipboard", label: "Copy prompt", shortLabel: "copy" },
  { value: "terminal", label: "Terminal", shortLabel: "term" },
];

export function playbookTargetShortLabel(target: PlaybookTarget): string {
  return (
    PLAYBOOK_TARGET_OPTIONS.find((option) => option.value === target)
      ?.shortLabel ?? "omp"
  );
}

/**
 * Universal Markdown brief for Copy prompt and Terminal targets. Escapes
 * repository metadata and never includes file contents, diffs, or secrets.
 */
export function playbookPromptMarkdown(
  playbook: PlaybookDefinition,
  repository: RepositorySummary,
): string {
  return [
    `# Playbook brief — ${playbook.label}`,
    "",
    "## Objective",
    playbook.objective,
    "",
    "## Constraints",
    "- Start with inspection and planning only: do not modify any file, branch, or remote state.",
    "- Any local or remote change requires separate and explicit authorization from the Operator.",
    "- Do not propose or run any `git push`, reset, rebase, or deletion without explicit instruction.",
    "- Do not disclose or copy any secret, token, key, or environment file.",
    "",
    "## Validation",
    playbook.validation,
    "",
    "## Repository context",
    repositoryMarkdownContext(repository),
  ].join("\n");
}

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
 * One badge per repository in the radar. A working session always wins, then
 * Tern-managed sessions over generic process detections; backend ordering
 * breaks remaining ties deterministically.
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
    if (preferred === null) {
      preferred = session;
      continue;
    }
    const stateDelta = STATE_RANK[session.state] - STATE_RANK[preferred.state];
    if (stateDelta < 0) {
      preferred = session;
      continue;
    }
    if (
      stateDelta === 0 &&
      session.source === "tern" &&
      preferred.source !== "tern"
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

export function groupUnversionedAgentSessions(
  sessions: readonly UnversionedAgentSession[],
  folderPaths: ReadonlySet<string>,
): ReadonlyMap<string, UnversionedAgentSession[]> {
  const grouped = new Map<string, UnversionedAgentSession[]>();
  for (const session of sessions) {
    if (!folderPaths.has(session.folderPath)) {
      continue;
    }
    const current = grouped.get(session.folderPath);
    if (current) {
      current.push(session);
    } else {
      grouped.set(session.folderPath, [session]);
    }
  }
  return grouped;
}

export function harnessDisplayName(harness: HarnessKind): string {
  switch (harness) {
    case "omp":
      return "omp";
    case "claude":
      return "Claude Code";
    case "codex":
      return "Codex";
    case "opencode":
      return "OpenCode";
    case "aider":
      return "Aider";
  }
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

export function agentSessionKey(
  session: Pick<
    ActiveAgentSession,
    "source" | "harness" | "blockId" | "pid" | "tabName"
  >,
): string {
  if (session.source === "tern" && session.blockId !== undefined) {
    return `tern:${session.blockId}`;
  }
  return `proc:${session.harness}:${session.pid ?? session.tabName}`;
}
