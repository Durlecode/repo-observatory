import assert from "node:assert/strict";
import { test } from "node:test";

import {
  AGENT_COLOR_INDEX,
  PRIMARY_COLOR_INDEX,
  buildCommitRefBadges,
  computeCommitGraphLayout,
  matchesCommitFilter,
} from "../src/lib/commit-graph";
import type {
  CommitGraphNode,
  RepoRemoteSnapshot,
  WorktreeInfo,
} from "../src/lib/contracts";

function makeNode(
  hash: string,
  parents: string[],
  overrides: Partial<CommitGraphNode> = {},
): CommitGraphNode {
  return {
    hash,
    shortHash: hash.slice(0, 7),
    parents,
    refs: [],
    subject: `Commit ${hash.slice(0, 7)}`,
    author: "Bishop",
    authoredAt: "2026-12-10T22:00:00Z",
    ...overrides,
  };
}

test("computeCommitGraphLayout stays single-lane for linear history", () => {
  const commits = [
    makeNode("aaaa111", ["bbbb222"], {
      refs: [
        { name: "main", kind: "local", isCurrent: true, isAgentBranch: false },
      ],
    }),
    makeNode("bbbb222", ["cccc333"]),
    makeNode("cccc333", []),
  ];

  const layout = computeCommitGraphLayout(commits, "aaaa111");
  assert.equal(layout.laneCount, 1);
  assert.equal(layout.rows.length, 3);
  assert.equal(layout.rows[0]!.col, 0);
  assert.equal(layout.rows[0]!.isHead, true);
  assert.equal(layout.rows[0]!.incomingEdges.length, 0);
  assert.deepEqual(layout.rows[0]!.outgoingEdges, [
    { fromCol: 0, toCol: 0, colorIndex: PRIMARY_COLOR_INDEX },
  ]);
  assert.equal(layout.rows[1]!.col, 0);
  assert.equal(layout.rows[2]!.isRoot, true);
  assert.equal(layout.rows[2]!.outgoingEdges.length, 0);
});

test("computeCommitGraphLayout handles merge + agent branch lane color and lane release", () => {
  // Topology:
  // merge (main) -> [main2, agent1]
  // main2 -> [base]
  // agent1 (agent/ui) -> [base]
  // base -> []
  const commits = [
    makeNode("merge00", ["main200", "agent10"], {
      refs: [
        { name: "main", kind: "local", isCurrent: true, isAgentBranch: false },
      ],
    }),
    makeNode("main200", ["base000"]),
    makeNode("agent10", ["base000"], {
      refs: [
        {
          name: "agent/ui",
          kind: "local",
          isCurrent: false,
          isAgentBranch: true,
        },
      ],
    }),
    makeNode("base000", []),
  ];

  const layout = computeCommitGraphLayout(commits, "merge00");
  assert.equal(layout.laneCount, 2);

  // Merge commit on col 0 forks second parent onto col 1 with agent color.
  const mergeRow = layout.rows[0]!;
  assert.equal(mergeRow.isMerge, true);
  assert.equal(mergeRow.col, 0);
  assert.equal(mergeRow.outgoingEdges.length, 2);
  assert.equal(mergeRow.outgoingEdges[0]!.toCol, 0);
  assert.equal(mergeRow.outgoingEdges[1]!.toCol, 1);
  assert.equal(mergeRow.outgoingEdges[1]!.colorIndex, AGENT_COLOR_INDEX);

  // main200 stays straight on col 0 while agent10 passes through on col 1.
  const main2Row = layout.rows[1]!;
  assert.equal(main2Row.col, 0);
  assert.equal(main2Row.passThroughLanes.length, 1);
  assert.equal(main2Row.passThroughLanes[0]!.col, 1);

  // agent10 sits on col 1 and merges downward into col 0 (which already expects base000).
  const agentRow = layout.rows[2]!;
  assert.equal(agentRow.col, 1);
  assert.equal(agentRow.colorIndex, AGENT_COLOR_INDEX);
  assert.deepEqual(agentRow.outgoingEdges, [
    { fromCol: 1, toCol: 0, colorIndex: AGENT_COLOR_INDEX },
  ]);

  // base000 arrives cleanly on col 0 with no leftover pass-through rails.
  const baseRow = layout.rows[3]!;
  assert.equal(baseRow.col, 0);
  assert.equal(baseRow.passThroughLanes.length, 0);
  assert.equal(baseRow.isRoot, true);
});

test("computeCommitGraphLayout converges parallel branch tips cleanly onto a common ancestor", () => {
  // Two unmerged heads pointing to the same base commit.
  const commits = [
    makeNode("headA00", ["base000"], {
      refs: [
        { name: "main", kind: "local", isCurrent: true, isAgentBranch: false },
      ],
    }),
    makeNode("headB00", ["base000"], {
      refs: [
        {
          name: "agent/work",
          kind: "local",
          isCurrent: false,
          isAgentBranch: true,
        },
      ],
    }),
    makeNode("base000", []),
  ];

  const layout = computeCommitGraphLayout(commits, "headA00");
  assert.equal(layout.laneCount, 2);
  assert.equal(layout.rows[0]!.col, 0);
  assert.equal(layout.rows[1]!.col, 1);
  // headB00 routes directly into col 0 where base000 is already awaited.
  assert.equal(layout.rows[1]!.outgoingEdges[0]!.fromCol, 1);
  assert.equal(layout.rows[1]!.outgoingEdges[0]!.toCol, 0);
  assert.equal(layout.rows[2]!.col, 0);
});

test("computeCommitGraphLayout transitions rail from agent tone to primary tone at mainline ref", () => {
  const commits = [
    makeNode("agent20", ["agent10"], {
      refs: [
        {
          name: "agent/commit-graph",
          kind: "local",
          isCurrent: true,
          isAgentBranch: true,
        },
      ],
    }),
    makeNode("agent10", ["main000"]),
    makeNode("main000", ["root000"], {
      refs: [
        { name: "main", kind: "local", isCurrent: false, isAgentBranch: false },
      ],
    }),
    makeNode("root000", []),
  ];

  const layout = computeCommitGraphLayout(commits, "agent20");
  assert.equal(layout.laneCount, 1);
  assert.equal(layout.rows[0]!.colorIndex, AGENT_COLOR_INDEX);
  assert.equal(layout.rows[1]!.colorIndex, AGENT_COLOR_INDEX);
  assert.equal(layout.rows[2]!.colorIndex, PRIMARY_COLOR_INDEX);
  assert.equal(layout.rows[3]!.colorIndex, PRIMARY_COLOR_INDEX);
});

test("buildCommitRefBadges merges matching local + remote refs and attaches optional remote overlay", () => {
  const remoteRepo: RepoRemoteSnapshot = {
    repositoryId: "repo-1",
    name: "repo-observatory",
    relativePath: "repo-observatory",
    remoteName: "origin",
    provider: "github",
    probe: {
      checkedAt: "2026-12-10T22:00:00Z",
      defaultBranch: "main",
      remoteHeadSha: "9999999999999999999999999999999999999999",
      localTrackingSha: "1111111111111111111111111111111111111111",
      drifted: true,
      upstreamGone: false,
      remoteBranchCount: 2,
    },
    forge: {
      syncedAt: "2026-12-10T22:00:00Z",
      latestRemoteCommits: [],
      openRequests: [
        {
          number: 41,
          title: "Commit graph UI",
          sourceBranch: "agent/commit-graph",
          targetBranch: "main",
          draft: false,
          ciStatus: "success",
          reviewState: "approved",
          hasConflicts: false,
          unresolvedDiscussions: 0,
          isCurrentBranch: true,
          isAgentBranch: true,
        },
      ],
    },
  };

  const worktrees: WorktreeInfo[] = [
    {
      path: "/ws/repo",
      branch: "main",
      head: "1111111111111111111111111111111111111111",
      isMain: true,
      isBare: false,
      isDetached: false,
    },
    {
      path: "/ws/repo-wt",
      branch: "agent/commit-graph",
      head: "2222222222222222222222222222222222222222",
      isMain: false,
      isBare: false,
      isDetached: false,
    },
  ];

  // Synced local main + origin/main collapses into one pill with remoteMovedSha.
  const mainBadges = buildCommitRefBadges(
    "1111111111111111111111111111111111111111",
    [
      { name: "main", kind: "local", isCurrent: true, isAgentBranch: false },
      {
        name: "origin/main",
        kind: "remote",
        isCurrent: false,
        isAgentBranch: false,
      },
      {
        name: "gitlab/main",
        kind: "remote",
        isCurrent: false,
        isAgentBranch: false,
      },
      { name: "v0.9.3", kind: "tag", isCurrent: false, isAgentBranch: false },
    ],
    { remoteRepo, worktrees },
  );

  assert.equal(mainBadges.length, 3);
  assert.equal(mainBadges[0]!.label, "main");
  assert.equal(mainBadges[0]!.syncedRemote, "origin");
  assert.equal(mainBadges[0]!.remoteMovedSha, "9999999");
  assert.equal(mainBadges[1]!.label, "gitlab/main");
  assert.equal(mainBadges[2]!.label, "v0.9.3");
  assert.equal(mainBadges[2]!.kind, "tag");

  // Agent branch gets PR badge + secondary worktree marker.
  const agentBadges = buildCommitRefBadges(
    "2222222222222222222222222222222222222222",
    [
      {
        name: "agent/commit-graph",
        kind: "local",
        isCurrent: false,
        isAgentBranch: true,
      },
    ],
    { remoteRepo, worktrees },
  );

  assert.equal(agentBadges.length, 1);
  assert.equal(agentBadges[0]!.isAgentBranch, true);
  assert.equal(agentBadges[0]!.inSecondaryWorktree, true);
  assert.equal(agentBadges[0]!.pullRequest?.number, 41);
  assert.equal(agentBadges[0]!.pullRequest?.ci, "success");

  // Offline degradation: without remoteRepo, everything renders cleanly with no PR/drift metadata.
  const offlineBadges = buildCommitRefBadges(
    "1111111111111111111111111111111111111111",
    [
      { name: "main", kind: "local", isCurrent: true, isAgentBranch: false },
      {
        name: "origin/main",
        kind: "remote",
        isCurrent: false,
        isAgentBranch: false,
      },
    ],
  );
  assert.equal(offlineBadges.length, 1);
  assert.equal(offlineBadges[0]!.syncedRemote, "origin");
  assert.equal(offlineBadges[0]!.pullRequest, null);
  assert.equal(offlineBadges[0]!.remoteMovedSha, null);
});

test("matchesCommitFilter searches subject, author, hash, and ref names", () => {
  const node = makeNode("deadbeef1234567890", [], {
    subject: "feat: add commit graph",
    author: "Arthur",
    refs: [
      {
        name: "agent/commit-graph",
        kind: "local",
        isCurrent: true,
        isAgentBranch: true,
      },
    ],
  });

  assert.equal(matchesCommitFilter(node, ""), true);
  assert.equal(matchesCommitFilter(node, "graph"), true);
  assert.equal(matchesCommitFilter(node, "arthur"), true);
  assert.equal(matchesCommitFilter(node, "deadbee"), true);
  assert.equal(matchesCommitFilter(node, "agent/commit"), true);
  assert.equal(matchesCommitFilter(node, "unrelated"), false);
});
