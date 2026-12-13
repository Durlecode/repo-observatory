import type {
  ActiveAgents,
  ActiveAgentSession,
  AgentState,
  HarnessKind,
  NonGitFolder,
  PlaybookId,
  PlaybookTarget,
  ProjectStack,
  RepositorySummary,
  UnversionedAgentSession,
} from "@/lib/contracts";
import { repositoryRelativePath } from "@/lib/format";
import {
  escapeMarkdown,
  repositoryMarkdownContext,
} from "@/lib/repository-context";

export type PlaybookScope = "repository" | "workspace";

export type PlaybookDefinition = {
  id: PlaybookId;
  scope: PlaybookScope;
  label: string;
  description: string;
  objective: string;
  validation: string;
};

/** Repository-scoped playbooks shown in the command palette, matching native titles. */
export const PLAYBOOKS: readonly PlaybookDefinition[] = [
  {
    id: "free_session",
    scope: "repository",
    label: "Open agent session",
    description: "Start an agent session with no imposed objective.",
    objective:
      "Open a free agent session in the repository, with no imposed objective.",
    validation:
      "Check the relevant tests, type checking, and lint before proposing anything.",
  },
  {
    id: "realign_branches",
    scope: "repository",
    label: "Realign branches",
    description: "Inspect divergence and propose a lossless realignment.",
    objective:
      "Inspect local and remote branches, then propose a lossless realignment.",
    validation:
      "Check branch state and the absence of lost commits before proposing anything.",
  },
  {
    id: "migrate_master_to_main",
    scope: "repository",
    label: "Migrate master to main",
    description: "Evaluate migrating the legacy branch name.",
    objective:
      "Evaluate a branch migration from master to main and propose a safe plan.",
    validation:
      "Check references, remote protections, and CI before proposing anything.",
  },
  {
    id: "audit_changes",
    scope: "repository",
    label: "Audit changes",
    description: "Audit local work, remote divergence, and risks.",
    objective:
      "Audit local changes, divergence from the remote, and risks before integration.",
    validation:
      "Check diffs, ignored files, and conflict risks before proposing anything.",
  },
  {
    id: "prepare_commit_mr",
    scope: "repository",
    label: "Prepare commit & MR/PR",
    description: "Prepare a clean commit and merge request without publishing.",
    objective:
      "Prepare a clean commit and a merge request, without publishing before authorization.",
    validation:
      "Check tests, lint, the full diff, and the commit message before proposing anything.",
  },
  {
    id: "create_worktree",
    scope: "repository",
    label: "Create isolated worktree",
    description: "Propose a sibling ../<repo>-wt-<slug> worktree on agent/<slug>.",
    objective:
      "Propose creating an isolated sibling git worktree at ../<repo>-wt-<slug> on branch agent/<slug>; ask the Operator for the slug and base branch before creating anything.",
    validation:
      "Verify the target sibling path does not exist, the branch name is unused, and the base branch is clean before proposing git worktree add.",
  },
  {
    id: "clean_stale_branches",
    scope: "repository",
    label: "Clean up stale branches",
    description: "Review merged or gone local branches and propose safe cleanup.",
    objective:
      "Inspect local branches reported as merged or whose tracked upstream is gone, propose git branch -d for strictly merged branches, and ask explicit Operator confirmation before inspecting or deleting gone or unmerged branches.",
    validation:
      "Verify git status is clean, no linked worktree uses a candidate branch, and no unmerged commits would be lost before proposing any git branch -d command.",
  },
];

/** Workspace-scoped hygiene playbooks targeting the active root. */
export const WORKSPACE_PLAYBOOKS: readonly PlaybookDefinition[] = [
  {
    id: "align_workspace",
    scope: "workspace",
    label: "Align workspace",
    description: "Review cross-repo alignment signals and propose a cleanup plan.",
    objective:
      "Review the local workspace alignment signals across repositories (conflicts, legacy master branches, behind upstream, detached HEAD, missing AGENTS.md, unversioned agent folders) and propose a prioritized, lossless cleanup plan.",
    validation:
      "Confirm every repository status and remote tracking state before proposing any per-repository command or migration.",
  },
  {
    id: "init_standardized_repo",
    scope: "workspace",
    label: "Initialize standardized repo",
    description: "Propose main, .gitignore, and AGENTS.md for a new or unversioned folder.",
    objective:
      "Propose initializing a standardized Git repository (branch main, tailored .gitignore, concise AGENTS.md) in a new or existing unversioned folder; confirm target folder and files before creating anything.",
    validation:
      "Confirm the target folder has no existing .git directory or colliding files before proposing git init -b main.",
  },
];

export const ALL_PLAYBOOKS: readonly PlaybookDefinition[] = [
  ...PLAYBOOKS,
  ...WORKSPACE_PLAYBOOKS,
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
  stack?: ProjectStack,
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
    repositoryMarkdownContext(repository, stack),
  ].join("\n");
}

const MAX_WORKSPACE_BRIEF_ITEMS = 12;

function formatCappedList(label: string, items: readonly string[]): string | null {
  if (items.length === 0) {
    return null;
  }
  const shown = items
    .slice(0, MAX_WORKSPACE_BRIEF_ITEMS)
    .map((item) => escapeMarkdown(item))
    .join(", ");
  const more =
    items.length > MAX_WORKSPACE_BRIEF_ITEMS
      ? ` (+${items.length - MAX_WORKSPACE_BRIEF_ITEMS} more)`
      : "";
  return `- ${label} (${items.length}): ${shown}${more}`;
}

export type ActiveGroupPlaybookContext = {
  id: string;
  name: string;
  note?: string;
  configuredRepos: readonly string[];
  missingRepos: readonly string[];
  distinctBranches: readonly string[];
  branchesAligned: boolean;
};

export type WorkspacePlaybookContext = {
  root: string;
  repositories: readonly RepositorySummary[];
  nonGitFolders: readonly NonGitFolder[];
  agents: ActiveAgents | null;
  group?: ActiveGroupPlaybookContext | null;
};

/** Compact single-paragraph instruction passed as `customPrompt` when launching Tern on an active group. */
export function groupAlignCustomPrompt(
  group: ActiveGroupPlaybookContext,
): string {
  const parts = [
    `Scope strictly to repository group "${escapeMarkdown(group.name)}" (id: ${escapeMarkdown(group.id)}).`,
    `Use observatory_alignment_report(group: "${escapeMarkdown(group.id)}") or repo-observatory-cli report --group ${escapeMarkdown(group.id)} --json to inspect configured order, branches, and shared submodule consistency.`,
  ];
  if (group.note) {
    parts.push(`Group note: ${escapeMarkdown(group.note)}.`);
  }
  if (group.missingRepos.length > 0) {
    parts.push(
      `Missing configured members (${group.missingRepos.length}): ${group.missingRepos.slice(0, 6).map(escapeMarkdown).join(", ")}.`,
    );
  }
  return parts.join(" ");
}

/**
 * Universal Markdown brief for workspace-scoped playbooks (`align_workspace`,
 * `init_standardized_repo`). Injects bounded local alignment or unversioned
 * folder signals; never includes file contents, diffs, or secrets.
 */
export function workspacePlaybookPromptMarkdown(
  playbook: PlaybookDefinition,
  context: WorkspacePlaybookContext,
): string {
  const { root, repositories, nonGitFolders, agents, group } = context;
  const scopedGroup = playbook.id === "align_workspace" ? (group ?? null) : null;
  const summaryLines: string[] = [`- Workspace root: ${escapeMarkdown(root)}`];

  if (scopedGroup) {
    summaryLines.push(
      `- Group: ${escapeMarkdown(scopedGroup.name)} (id: ${escapeMarkdown(scopedGroup.id)})`,
    );
    if (scopedGroup.note) {
      summaryLines.push(`- Group note: ${escapeMarkdown(scopedGroup.note)}`);
    }
    const orderLine = formatCappedList(
      "Configured order",
      scopedGroup.configuredRepos,
    );
    if (orderLine) {
      summaryLines.push(orderLine);
    }
    const missingLine = formatCappedList(
      "Missing configured repositories",
      scopedGroup.missingRepos,
    );
    if (missingLine) {
      summaryLines.push(missingLine);
    }
    if (scopedGroup.distinctBranches.length > 0) {
      const status = scopedGroup.branchesAligned ? "aligned" : "diverged";
      summaryLines.push(
        `- Branches (${status}): ${scopedGroup.distinctBranches.map(escapeMarkdown).join(", ")}`,
      );
    } else if (!scopedGroup.branchesAligned && repositories.length > 0) {
      summaryLines.push("- Branches: not aligned (detached HEAD or read error)");
    }
  }

  if (playbook.id === "align_workspace") {
    const conflicts: string[] = [];
    const legacyMaster: string[] = [];
    const behind: string[] = [];
    const detached: string[] = [];
    const dirty: string[] = [];
    const staleBranches: string[] = [];
    const submoduleIssues: string[] = [];
    const outsideRootWorktrees: string[] = [];
    const prunableWorktrees: string[] = [];
    const missingAgentsDoc: string[] = [];
    let agentBranches = 0;
    let linkedWorktrees = 0;

    for (const repository of repositories) {
      const rel = repositoryRelativePath(root, repository.path, repository.name);
      if (repository.conflicts > 0 || repository.error !== undefined) {
        conflicts.push(rel);
      }
      if (repository.hygiene.usesLegacyMaster) {
        legacyMaster.push(rel);
      }
      if (repository.hygiene.behindUpstream) {
        behind.push(`${rel} (-${repository.behind})`);
      }
      if (repository.hygiene.hasDetachedHead) {
        detached.push(rel);
      }
      if (
        repository.staged > 0 ||
        repository.unstaged > 0 ||
        repository.untracked > 0 ||
        repository.conflicts > 0
      ) {
        dirty.push(rel);
      }
      if (
        repository.branches &&
        (repository.branches.mergedCount > 0 || repository.branches.goneCount > 0)
      ) {
        staleBranches.push(
          `${rel} (merged ${repository.branches.mergedCount}, gone ${repository.branches.goneCount})`,
        );
      }
      if (
        repository.submodules &&
        (repository.submodules.dirty > 0 ||
          repository.submodules.drifted > 0 ||
          repository.submodules.uninitialized > 0)
      ) {
        const subDetails: string[] = [];
        if (repository.submodules.dirty > 0) {
          subDetails.push(`dirty ${repository.submodules.dirty}`);
        }
        if (repository.submodules.drifted > 0) {
          subDetails.push(`drifted ${repository.submodules.drifted}`);
        }
        if (repository.submodules.uninitialized > 0) {
          subDetails.push(`uninit ${repository.submodules.uninitialized}`);
        }
        submoduleIssues.push(`${rel} (${subDetails.join(", ")})`);
      }
      if (!repository.hygiene.hasAgentsDoc) {
        missingAgentsDoc.push(rel);
      }
      if (repository.isAgentBranch) {
        agentBranches += 1;
      }
      if (repository.isWorktree) {
        linkedWorktrees += 1;
      }
      const outsideCount = repository.worktrees.filter(
        (worktree) => worktree.outsideRoot,
      ).length;
      if (outsideCount > 0) {
        outsideRootWorktrees.push(`${rel} (${outsideCount})`);
      }
      const prunableCount = repository.worktrees.filter(
        (worktree) => worktree.prunable,
      ).length;
      if (prunableCount > 0) {
        prunableWorktrees.push(`${rel} (${prunableCount})`);
      }
    }

    const repoIds = new Set(repositories.map((repository) => repository.id));
    const activeRepoSessions = scopedGroup
      ? (agents?.sessions.filter((session) => repoIds.has(session.repositoryId))
          .length ?? 0)
      : (agents?.sessions.length ?? 0);
    const unversionedSessions = scopedGroup
      ? []
      : (agents?.unversionedSessions ?? []);
    const unversionedAgentList = unversionedSessions.map(
      (session) => `${session.folderName} (${session.harness})`,
    );

    summaryLines.push(
      `- Repositories: ${repositories.length} (modified ${dirty.length}, agent branches ${agentBranches}, linked worktrees ${linkedWorktrees}, active agent sessions ${activeRepoSessions})`,
    );
    if (!scopedGroup) {
      summaryLines.push(
        `- Unversioned top-level folders: ${nonGitFolders.length} (with live agents: ${unversionedSessions.length})`,
      );
    }
    for (const line of [
      formatCappedList("Conflicts or errors", conflicts),
      formatCappedList("Legacy master", legacyMaster),
      formatCappedList("Behind upstream", behind),
      formatCappedList("Detached HEAD", detached),
      formatCappedList("Unversioned folders with live agents", unversionedAgentList),
      formatCappedList("Modified", dirty),
      formatCappedList("Stale branches", staleBranches),
      formatCappedList("Submodule issues", submoduleIssues),
      formatCappedList("Outside-root worktrees", outsideRootWorktrees),
      formatCappedList("Prunable worktrees", prunableWorktrees),
      formatCappedList("Missing AGENTS.md", missingAgentsDoc),
    ]) {
      if (line) {
        summaryLines.push(line);
      }
    }
  } else {
    summaryLines.push(`- Tracked Git repositories: ${repositories.length}`);
    const liveFolderPaths = new Set(
      (agents?.unversionedSessions ?? []).map((session) => session.folderPath),
    );
    const folders = nonGitFolders.map((folder) =>
      liveFolderPaths.has(folder.path)
        ? `${folder.name} (live agent)`
        : folder.name,
    );
    const folderLine = formatCappedList("Unversioned top-level folders", folders);
    summaryLines.push(folderLine ?? "- Unversioned top-level folders: none");
  }

  const title = scopedGroup
    ? `Align group: ${escapeMarkdown(scopedGroup.name)}`
    : playbook.label;
  const objective = scopedGroup
    ? `Inspect and align ONLY the repositories in group "${escapeMarkdown(scopedGroup.name)}" (id: ${escapeMarkdown(scopedGroup.id)}) in their configured order, checking branch alignment, submodule pointers, and hygiene before proposing any command. Use observatory_alignment_report(group: "${escapeMarkdown(scopedGroup.id)}") if the Repo Observatory MCP server is connected.`
    : playbook.objective;
  const summaryHeading = scopedGroup ? "## Group summary" : "## Workspace summary";

  return [
    `# Playbook brief — ${title}`,
    "",
    "## Objective",
    objective,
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
    summaryHeading,
    ...summaryLines,
    "",
    "Context generated locally by Repo Observatory. No file contents, diff, secret, or agent session is included.",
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

const CORE_REPOSITORY_PLAYBOOK_IDS: readonly PlaybookId[] = [
  "free_session",
  "audit_changes",
  "prepare_commit_mr",
];

function findRepositoryPlaybook(id: PlaybookId): PlaybookDefinition | undefined {
  return PLAYBOOKS.find((playbook) => playbook.id === id);
}

/**
 * Selects repository playbooks relevant to the target repository's live Git
 * signals. Without a search query (`includeAll = false`), surfaces triggered
 * contextual playbooks first followed by the three core daily playbooks; with a
 * search query (`includeAll = true`), appends secondary/untriggered playbooks
 * so they remain discoverable by name.
 */
export function contextualRepositoryPlaybooks(
  repository: RepositorySummary | null,
  includeAll: boolean,
): readonly PlaybookDefinition[] {
  if (!repository) {
    return [];
  }
  const ordered: PlaybookDefinition[] = [];
  const seen = new Set<PlaybookId>();
  const push = (id: PlaybookId) => {
    if (seen.has(id)) {
      return;
    }
    const found = findRepositoryPlaybook(id);
    if (found) {
      seen.add(id);
      ordered.push(found);
    }
  };

  if (repository.hygiene.usesLegacyMaster) {
    push("migrate_master_to_main");
  }
  if (
    repository.conflicts > 0 ||
    repository.hygiene.behindUpstream ||
    repository.hygiene.hasDetachedHead
  ) {
    push("realign_branches");
  }
  if (
    (repository.branches?.mergedCount ?? 0) > 0 ||
    (repository.branches?.goneCount ?? 0) > 0
  ) {
    push("clean_stale_branches");
  }

  for (const id of CORE_REPOSITORY_PLAYBOOK_IDS) {
    push(id);
  }

  if (includeAll) {
    for (const playbook of PLAYBOOKS) {
      push(playbook.id);
    }
  }

  return ordered;
}

/**
 * Selects workspace-scoped playbooks. `align_workspace` is always available;
 * `init_standardized_repo` only surfaces when unversioned folders exist or the
 * user explicitly searches for it.
 */
export function contextualWorkspacePlaybooks(
  nonGitFoldersCount: number,
  includeAll: boolean,
): readonly PlaybookDefinition[] {
  if (includeAll || nonGitFoldersCount > 0) {
    return WORKSPACE_PLAYBOOKS;
  }
  return WORKSPACE_PLAYBOOKS.filter(
    (playbook) => playbook.id !== "init_standardized_repo",
  );
}

/**
 * Resolves the effective playbook execution target. When Tern / omp is
 * configured but unavailable, falls back transparently to copying the
 * structured Markdown brief to the clipboard instead of exposing dead actions.
 */
export function effectivePlaybookTarget(
  configured: PlaybookTarget,
  ternAvailable: boolean | undefined,
): { target: PlaybookTarget; fellBackToClipboard: boolean } {
  if (configured === "tern" && ternAvailable === false) {
    return { target: "clipboard", fellBackToClipboard: true };
  }
  return { target: configured, fellBackToClipboard: false };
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
