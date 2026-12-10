import type {
  CiState,
  CommitGraphNode,
  CommitGraphRef,
  OpenMergeRequest,
  RepoRemoteSnapshot,
  WorktreeInfo,
} from "@/lib/contracts";

/**
 * Semantic lane palette bound to existing Catppuccin-inspired CSS tokens in `globals.css`.
 * Index 0 is reserved for the primary rail; `AGENT_COLOR_INDEX` is reserved for `agent/*` branches.
 */
export const GRAPH_LANE_COLORS = [
  "var(--cat-blue)",
  "var(--cat-teal)",
  "var(--cat-green)",
  "var(--cat-peach)",
  "var(--cat-sky)",
  "var(--cat-lavender)",
  "var(--agent)",
] as const;

export const PRIMARY_COLOR_INDEX = 0;
export const AGENT_COLOR_INDEX = GRAPH_LANE_COLORS.length - 1;
const ROTATING_COLORS = [1, 2, 3, 4, 5] as const;

export type GraphEdge = {
  fromCol: number;
  toCol: number;
  colorIndex: number;
};

export type GraphPassThrough = {
  col: number;
  colorIndex: number;
};

export type CommitGraphRowLayout = {
  node: CommitGraphNode;
  rowIndex: number;
  col: number;
  colorIndex: number;
  isHead: boolean;
  isMerge: boolean;
  isRoot: boolean;
  incomingEdges: GraphEdge[];
  passThroughLanes: GraphPassThrough[];
  outgoingEdges: GraphEdge[];
  /** Highest lane index touched by this row (used for tight SVG sizing). */
  rowMaxCol: number;
};

export type CommitGraphLayout = {
  rows: CommitGraphRowLayout[];
  /** Number of visual lanes needed across all rows (at least 1). */
  laneCount: number;
};

type LaneSlot = {
  hash: string;
  colorIndex: number;
};

function hasAgentRef(node: CommitGraphNode | undefined): boolean {
  if (!node) {
    return false;
  }
  return node.refs.some((ref) => ref.isAgentBranch);
}

function hasMainlineRef(node: CommitGraphNode): boolean {
  return node.refs.some(
    (ref) =>
      ref.name === "main" ||
      ref.name === "master" ||
      ref.name === "origin/main" ||
      ref.name === "origin/master",
  );
}

function hasCurrentOrPrimaryRef(node: CommitGraphNode): boolean {
  return (
    hasMainlineRef(node) ||
    node.refs.some((ref) => ref.isCurrent || ref.kind === "head")
  );
}

function allocateFreeCol(lanes: Array<LaneSlot | null>): number {
  const emptyIdx = lanes.findIndex((slot) => slot === null);
  if (emptyIdx !== -1) {
    return emptyIdx;
  }
  lanes.push(null);
  return lanes.length - 1;
}

function trimTrailingEmptyLanes(lanes: Array<LaneSlot | null>): void {
  while (lanes.length > 0 && lanes[lanes.length - 1] === null) {
    lanes.pop();
  }
}

/**
 * Deterministic O(N * L) swimlane layout over a topologically ordered commit list.
 * Preserves straight vertical rails for first-parent chains so primary branches stay calm and readable.
 */
export function computeCommitGraphLayout(
  commits: readonly CommitGraphNode[],
  headHash: string | null = null,
): CommitGraphLayout {
  if (commits.length === 0) {
    return { rows: [], laneCount: 1 };
  }

  const nodeByHash = new Map<string, CommitGraphNode>();
  for (const commit of commits) {
    nodeByHash.set(commit.hash, commit);
  }

  const lanes: Array<LaneSlot | null> = [];
  let rotationCursor = 0;
  let globalMaxCol = 0;

  const nextRotatingColor = (): number => {
    const color = ROTATING_COLORS[rotationCursor % ROTATING_COLORS.length]!;
    rotationCursor += 1;
    return color;
  };

  const rows: CommitGraphRowLayout[] = [];

  for (let rowIndex = 0; rowIndex < commits.length; rowIndex += 1) {
    const node = commits[rowIndex]!;
    const matchingCols: number[] = [];
    for (let col = 0; col < lanes.length; col += 1) {
      if (lanes[col]?.hash === node.hash) {
        matchingCols.push(col);
      }
    }

    const incomingEdges: GraphEdge[] = [];
    const passThroughLanes: GraphPassThrough[] = [];
    const outgoingEdges: GraphEdge[] = [];

    let nodeCol: number;
    let nodeColor: number;

    if (matchingCols.length > 0) {
      nodeCol = matchingCols[0]!;
      nodeColor = lanes[nodeCol]!.colorIndex;
      for (const col of matchingCols) {
        const slot = lanes[col]!;
        incomingEdges.push({
          fromCol: col,
          toCol: nodeCol,
          colorIndex: slot.colorIndex,
        });
      }
      // If a commit arrives on a lane and carries an explicit mainline ref (without an agent ref),
      // transition the rail cleanly back to the primary mainline tone so agent commits stand apart.
      if (hasMainlineRef(node) && !hasAgentRef(node)) {
        nodeColor = PRIMARY_COLOR_INDEX;
      } else if (hasAgentRef(node) && nodeColor !== PRIMARY_COLOR_INDEX) {
        nodeColor = AGENT_COLOR_INDEX;
      }
    } else {
      nodeCol = allocateFreeCol(lanes);
      if (hasAgentRef(node)) {
        nodeColor = AGENT_COLOR_INDEX;
      } else if (
        nodeCol === 0 ||
        node.hash === headHash ||
        hasCurrentOrPrimaryRef(node)
      ) {
        nodeColor = PRIMARY_COLOR_INDEX;
      } else {
        nodeColor = nextRotatingColor();
      }
    }

    // Active lanes that do not terminate at this commit continue straight through the row.
    const matchingSet = new Set(matchingCols);
    for (let col = 0; col < lanes.length; col += 1) {
      if (col === nodeCol || matchingSet.has(col)) {
        continue;
      }
      const slot = lanes[col];
      if (slot) {
        passThroughLanes.push({ col, colorIndex: slot.colorIndex });
      }
    }

    // Clear all lanes that terminated on this commit before assigning parents.
    for (const col of matchingCols) {
      lanes[col] = null;
    }
    lanes[nodeCol] = null;

    // Assign outgoing parent edges.
    for (let parentIdx = 0; parentIdx < node.parents.length; parentIdx += 1) {
      const parentHash = node.parents[parentIdx]!;
      const existingCol = lanes.findIndex((slot) => slot?.hash === parentHash);

      if (parentIdx === 0) {
        if (existingCol !== -1) {
          outgoingEdges.push({
            fromCol: nodeCol,
            toCol: existingCol,
            colorIndex: nodeColor,
          });
        } else {
          lanes[nodeCol] = { hash: parentHash, colorIndex: nodeColor };
          outgoingEdges.push({
            fromCol: nodeCol,
            toCol: nodeCol,
            colorIndex: nodeColor,
          });
        }
      } else if (existingCol !== -1) {
        const existingSlot = lanes[existingCol]!;
        outgoingEdges.push({
          fromCol: nodeCol,
          toCol: existingCol,
          colorIndex: existingSlot.colorIndex,
        });
      } else {
        const targetCol = allocateFreeCol(lanes);
        const parentNode = nodeByHash.get(parentHash);
        const branchColor = hasAgentRef(parentNode)
          ? AGENT_COLOR_INDEX
          : nextRotatingColor();
        lanes[targetCol] = { hash: parentHash, colorIndex: branchColor };
        outgoingEdges.push({
          fromCol: nodeCol,
          toCol: targetCol,
          colorIndex: branchColor,
        });
      }
    }

    let rowMaxCol = nodeCol;
    for (const edge of incomingEdges) {
      if (edge.fromCol > rowMaxCol) rowMaxCol = edge.fromCol;
      if (edge.toCol > rowMaxCol) rowMaxCol = edge.toCol;
    }
    for (const lane of passThroughLanes) {
      if (lane.col > rowMaxCol) rowMaxCol = lane.col;
    }
    for (const edge of outgoingEdges) {
      if (edge.fromCol > rowMaxCol) rowMaxCol = edge.fromCol;
      if (edge.toCol > rowMaxCol) rowMaxCol = edge.toCol;
    }
    if (rowMaxCol > globalMaxCol) {
      globalMaxCol = rowMaxCol;
    }

    trimTrailingEmptyLanes(lanes);

    rows.push({
      node,
      rowIndex,
      col: nodeCol,
      colorIndex: nodeColor,
      isHead:
        (headHash !== null && node.hash === headHash) ||
        node.refs.some((ref) => ref.isCurrent),
      isMerge: node.parents.length > 1,
      isRoot: node.parents.length === 0,
      incomingEdges,
      passThroughLanes,
      outgoingEdges,
      rowMaxCol,
    });
  }

  return {
    rows,
    laneCount: Math.max(1, globalMaxCol + 1),
  };
}

export type RefPullRequestBadge = {
  number: number;
  title: string;
  draft: boolean;
  ci: CiState;
  hasConflicts: boolean;
  unresolvedDiscussions: number;
};

export type CommitRefBadge = {
  key: string;
  label: string;
  kind: "head" | "local" | "remote" | "tag";
  isCurrent: boolean;
  isAgentBranch: boolean;
  /** Non-null when a local branch and a matching remote ref point at the same commit (e.g. `origin`). */
  syncedRemote: string | null;
  /** True when a secondary Git worktree has this branch checked out. */
  inSecondaryWorktree: boolean;
  /** Optional open PR/MR linked to this branch from `remote-snapshot.json`. */
  pullRequest: RefPullRequestBadge | null;
  /** Optional short remote SHA when `probe.drifted` reports the server moved ahead of local tracking ref. */
  remoteMovedSha: string | null;
};

function parseRemoteRef(name: string): { remote: string; branch: string } | null {
  const slashIdx = name.indexOf("/");
  if (slashIdx <= 0 || slashIdx === name.length - 1) {
    return null;
  }
  return {
    remote: name.slice(0, slashIdx),
    branch: name.slice(slashIdx + 1),
  };
}

function findMatchingOpenRequest(
  branchName: string,
  openRequests: readonly OpenMergeRequest[] | undefined,
): RefPullRequestBadge | null {
  if (!openRequests || openRequests.length === 0) {
    return null;
  }
  const match = openRequests.find((req) => req.sourceBranch === branchName);
  if (!match) {
    return null;
  }
  return {
    number: match.number,
    title: match.title,
    draft: match.draft,
    ci: match.ciStatus,
    hasConflicts: match.hasConflicts,
    unresolvedDiscussions: match.unresolvedDiscussions ?? 0,
  };
}

function remoteMovedShaForCommit(
  commitHash: string,
  refName: string,
  isRemoteOrSynced: boolean,
  remoteRepo: RepoRemoteSnapshot | null | undefined,
): string | null {
  const probe = remoteRepo?.probe;
  if (!probe || !probe.drifted || !isRemoteOrSynced) {
    return null;
  }
  const remoteName = remoteRepo.remoteName ?? "origin";
  if (
    probe.currentLocalTrackingSha &&
    probe.currentRemoteSha &&
    probe.currentLocalTrackingSha === commitHash &&
    probe.currentRemoteSha !== commitHash &&
    (refName === probe.currentUpstream ||
      refName === probe.currentBranch)
  ) {
    return probe.currentRemoteSha.slice(0, 7);
  }
  if (
    probe.localTrackingSha &&
    probe.remoteHeadSha &&
    probe.localTrackingSha === commitHash &&
    probe.remoteHeadSha !== commitHash &&
    probe.defaultBranch &&
    (refName === probe.defaultBranch ||
      refName === `${remoteName}/${probe.defaultBranch}`)
  ) {
    return probe.remoteHeadSha.slice(0, 7);
  }
  return null;
}

/**
 * Collapses redundant `branch` + `origin/branch` pairs on the same commit into a single
 * calm pill (`branch · origin`) and attaches strictly optional remote-snapshot metadata.
 */
export function buildCommitRefBadges(
  commitHash: string,
  refs: readonly CommitGraphRef[],
  options?: {
    remoteRepo?: RepoRemoteSnapshot | null;
    worktrees?: readonly WorktreeInfo[];
  },
): CommitRefBadge[] {
  if (refs.length === 0) {
    return [];
  }

  const remoteRepo = options?.remoteRepo ?? null;
  const preferredRemote = remoteRepo?.remoteName ?? "origin";
  const openRequests = remoteRepo?.forge?.openRequests;
  const secondaryWorktreeBranches = new Set(
    (options?.worktrees ?? [])
      .filter((wt) => !wt.isMain && wt.branch)
      .map((wt) => wt.branch!),
  );

  const remoteRefs = refs.filter((ref) => ref.kind === "remote");
  const consumedRemoteNames = new Set<string>();
  const badges: CommitRefBadge[] = [];

  // 1. Detached HEAD first if present.
  for (const ref of refs) {
    if (ref.kind === "head") {
      badges.push({
        key: `head:${ref.name}`,
        label: "HEAD",
        kind: "head",
        isCurrent: true,
        isAgentBranch: false,
        syncedRemote: null,
        inSecondaryWorktree: false,
        pullRequest: null,
        remoteMovedSha: null,
      });
    }
  }

  // 2. Local branches (current first), merging matching remote tracking ref when on same commit.
  const localRefs = [...refs.filter((ref) => ref.kind === "local")].sort(
    (a, b) => Number(b.isCurrent) - Number(a.isCurrent),
  );
  for (const local of localRefs) {
    const matchingRemote =
      remoteRefs.find((remote) => {
        const parsed = parseRemoteRef(remote.name);
        return (
          parsed !== null &&
          parsed.remote === preferredRemote &&
          parsed.branch === local.name
        );
      }) ??
      remoteRefs.find((remote) => {
        const parsed = parseRemoteRef(remote.name);
        return parsed !== null && parsed.branch === local.name;
      });

    let syncedRemote: string | null = null;
    if (matchingRemote) {
      const parsed = parseRemoteRef(matchingRemote.name);
      syncedRemote = parsed?.remote ?? preferredRemote;
      consumedRemoteNames.add(matchingRemote.name);
    }

    const remoteMovedSha = remoteMovedShaForCommit(
      commitHash,
      syncedRemote ? `${syncedRemote}/${local.name}` : local.name,
      syncedRemote !== null,
      remoteRepo,
    );

    badges.push({
      key: `local:${local.name}`,
      label: local.name,
      kind: "local",
      isCurrent: local.isCurrent,
      isAgentBranch: local.isAgentBranch,
      syncedRemote,
      inSecondaryWorktree: secondaryWorktreeBranches.has(local.name),
      pullRequest: findMatchingOpenRequest(local.name, openRequests),
      remoteMovedSha,
    });
  }

  // 3. Remaining unmerged remote-tracking refs.
  for (const remote of remoteRefs) {
    if (consumedRemoteNames.has(remote.name)) {
      continue;
    }
    const parsed = parseRemoteRef(remote.name);
    const branchName = parsed?.branch ?? remote.name;
    badges.push({
      key: `remote:${remote.name}`,
      label: remote.name,
      kind: "remote",
      isCurrent: false,
      isAgentBranch: remote.isAgentBranch,
      syncedRemote: null,
      inSecondaryWorktree: false,
      pullRequest: findMatchingOpenRequest(branchName, openRequests),
      remoteMovedSha: remoteMovedShaForCommit(
        commitHash,
        remote.name,
        true,
        remoteRepo,
      ),
    });
  }

  // 4. Tags last (quiet metadata).
  for (const ref of refs) {
    if (ref.kind === "tag") {
      badges.push({
        key: `tag:${ref.name}`,
        label: ref.name,
        kind: "tag",
        isCurrent: false,
        isAgentBranch: false,
        syncedRemote: null,
        inSecondaryWorktree: false,
        pullRequest: null,
        remoteMovedSha: null,
      });
    }
  }

  return badges;
}

export function matchesCommitFilter(
  node: CommitGraphNode,
  rawQuery: string,
): boolean {
  const query = rawQuery.trim().toLowerCase();
  if (!query) {
    return true;
  }
  if (
    node.subject.toLowerCase().includes(query) ||
    node.author.toLowerCase().includes(query) ||
    node.shortHash.toLowerCase().includes(query) ||
    node.hash.toLowerCase().startsWith(query)
  ) {
    return true;
  }
  return node.refs.some((ref) => ref.name.toLowerCase().includes(query));
}
