#!/usr/bin/env node
/**
 * Seeds strictly fictional, offline `remote-snapshot.json` and `remote-events.json`
 * (`schemaVersion: 1`, mode `0600`) for a generated Repo Observatory demo workspace
 * into an explicit isolated `--data-dir` (never touching the real user AppData folder).
 *
 * Usage:
 *   node scripts/seed-demo-remote.mjs --data-dir /tmp/demo-data [--root /private/tmp/repo-observatory-demo]
 */

import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";

function parseArgs(argv) {
  let root = "/private/tmp/repo-observatory-demo";
  let dataDir = null;
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--root" && argv[i + 1]) {
      root = argv[++i];
    } else if (arg === "--data-dir" && argv[i + 1]) {
      dataDir = argv[++i];
    } else if (arg === "-h" || arg === "--help") {
      console.log(
        "Usage: node scripts/seed-demo-remote.mjs --data-dir <dir> [--root <demo-root>]",
      );
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  if (!dataDir) {
    throw new Error(
      "--data-dir is required so real application data is never modified.",
    );
  }
  return {
    root: fs.realpathSync(root),
    dataDir: path.resolve(dataDir),
  };
}

function repositoryId(canonicalPath) {
  return crypto
    .createHash("sha256")
    .update(canonicalPath, "utf8")
    .digest("hex")
    .slice(0, 20);
}

function gitOut(cwd, args) {
  try {
    return execFileSync("git", args, {
      cwd,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
  } catch {
    return null;
  }
}

function shaFor(repoPath, ref = "HEAD") {
  return gitOut(repoPath, ["rev-parse", ref]) ?? "1111111111111111111111111111111111111111";
}

function pinnedSubmoduleSha(repoPath, subPath) {
  const line = gitOut(repoPath, ["ls-tree", "HEAD", "--", subPath]);
  const match = line?.match(/^160000 commit ([0-9a-f]{40})\t/);
  return match ? match[1] : null;
}

function isoAgo(minutesAgo) {
  return new Date(Date.now() - minutesAgo * 60 * 1_000).toISOString();
}

function eventId(detectedAt, kind, repoId, summary) {
  return crypto
    .createHash("sha256")
    .update(`${detectedAt}|${kind}|${repoId}|${summary}`, "utf8")
    .digest("hex")
    .slice(0, 16);
}

function writeAtomicPrivateJson(dir, filename, payload) {
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const target = path.join(dir, filename);
  const tmp = path.join(dir, `.${filename}.${process.pid}.${Date.now()}.tmp`);
  fs.writeFileSync(tmp, `${JSON.stringify(payload, null, 2)}\n`, {
    encoding: "utf8",
    mode: 0o600,
  });
  fs.renameSync(tmp, target);
  return target;
}

const { root, dataDir } = parseArgs(process.argv.slice(2));

const repoNames = [
  "aurora-api",
  "shared-core",
  "pulse-web",
  "ledger-core",
  "beacon-worker",
  "conflict-sandbox",
  "atlas-cli",
];

const repoPaths = new Map();
const repoIds = new Map();
for (const name of repoNames) {
  const candidate = path.join(root, name);
  if (fs.existsSync(candidate)) {
    const canonical = fs.realpathSync(candidate);
    repoPaths.set(name, canonical);
    repoIds.set(name, repositoryId(canonical));
  }
}

const auroraPath = repoPaths.get("aurora-api");
const sharedCorePath = repoPaths.get("shared-core");
if (!auroraPath || !sharedCorePath) {
  throw new Error(
    `Expected demo repositories (aurora-api, shared-core) under ${root}. Run scripts/create-demo-workspace.sh first.`,
  );
}

const auroraId = repoIds.get("aurora-api");
const auroraHead = shaFor(auroraPath, "HEAD");
const auroraBranch = gitOut(auroraPath, ["branch", "--show-current"]) || "main";
const sharedCoreHead = shaFor(sharedCorePath, "HEAD");
const sharedCorePinned =
  pinnedSubmoduleSha(auroraPath, "libs/shared-core") ?? auroraHead;

const ledgerId = repoIds.get("ledger-core");
const ledgerPath = repoPaths.get("ledger-core");
const ledgerHead = ledgerPath ? shaFor(ledgerPath, "HEAD") : auroraHead;

const pulseId = repoIds.get("pulse-web");
const pulsePath = repoPaths.get("pulse-web");
const pulseHead = pulsePath ? shaFor(pulsePath, "HEAD") : auroraHead;

const beaconId = repoIds.get("beacon-worker");
const beaconPath = repoPaths.get("beacon-worker");
const beaconHead = beaconPath ? shaFor(beaconPath, "HEAD") : auroraHead;
const beaconOriginHead =
  (beaconPath ? gitOut(beaconPath, ["rev-parse", "origin/main"]) : null) ??
  sharedCoreHead;

const conflictId = repoIds.get("conflict-sandbox");
const conflictPath = repoPaths.get("conflict-sandbox");
const conflictHead = conflictPath ? shaFor(conflictPath, "HEAD") : auroraHead;

const nowIso = isoAgo(2);

const repositories = {
  [auroraId]: {
    repositoryId: auroraId,
    name: "aurora-api",
    relativePath: "aurora-api",
    remoteName: "origin",
    remoteHost: "gitlab.example.com",
    provider: "gitlab",
    projectPath: "platform/aurora-api",
    probe: {
      checkedAt: isoAgo(3),
      defaultBranch: "main",
      remoteHeadSha: auroraHead,
      localTrackingSha: auroraHead,
      currentBranch: auroraBranch,
      currentUpstream: `origin/${auroraBranch}`,
      currentRemoteSha: auroraHead,
      currentLocalTrackingSha: auroraHead,
      upstreamGone: false,
      drifted: false,
      remoteBranchCount: 4,
      latestTag: "v0.4.2",
      submodules: [
        {
          name: "libs/shared-core",
          path: "libs/shared-core",
          url: "https://gitlab.example.com/platform/shared-core.git",
          remoteHost: "gitlab.example.com",
          targetBranch: "main",
          pinnedSha: sharedCorePinned,
          localHeadSha: sharedCorePinned,
          remoteSha: sharedCoreHead,
          drifted: sharedCorePinned !== sharedCoreHead,
          localMismatch: false,
        },
      ],
    },
    fetch: {
      fetchedAt: isoAgo(14),
      status: "upToDate",
      updatedRefs: 0,
      prunedRefs: 1,
    },
    forge: {
      syncedAt: isoAgo(2),
      webUrl: "https://gitlab.example.com/platform/aurora-api",
      defaultBranch: "main",
      defaultBranchCi: {
        status: "success",
        sha: auroraHead,
        updatedAt: isoAgo(6),
        url: "https://gitlab.example.com/platform/aurora-api/-/pipelines/4812",
      },
      openRequests: [
        {
          number: 42,
          title: "chore(release): promote health telemetry to release/0.4",
          sourceBranch: auroraBranch,
          targetBranch: "release/0.4",
          author: "camille",
          draft: false,
          reviewState: "approved",
          hasConflicts: false,
          ciStatus: "success",
          unresolvedDiscussions: 0,
          isCurrentBranch: true,
          isAgentBranch: auroraBranch.startsWith("agent/"),
          updatedAt: isoAgo(8),
          url: "https://gitlab.example.com/platform/aurora-api/-/merge_requests/42",
        },
        {
          number: 45,
          title: "feat(core): align shared-core schema v2 contract",
          sourceBranch: "agent/health-version",
          targetBranch: "main",
          author: "bishop-bot",
          draft: false,
          reviewState: "changesRequested",
          hasConflicts: false,
          ciStatus: "running",
          unresolvedDiscussions: 2,
          isCurrentBranch: false,
          isAgentBranch: true,
          updatedAt: isoAgo(5),
          url: "https://gitlab.example.com/platform/aurora-api/-/merge_requests/45",
        },
        {
          number: 41,
          title: "chore: tighten healthcheck timeout defaults",
          sourceBranch: "chore/timeouts",
          targetBranch: "main",
          author: "alex",
          draft: true,
          reviewState: "pending",
          hasConflicts: false,
          ciStatus: "pending",
          unresolvedDiscussions: 0,
          isCurrentBranch: false,
          isAgentBranch: false,
          updatedAt: isoAgo(55),
          url: "https://gitlab.example.com/platform/aurora-api/-/merge_requests/41",
        },
      ],
      latestRemoteCommits: [
        {
          sha: auroraHead,
          shortSha: auroraHead.slice(0, 7),
          subject: "docs: add agent notes",
          author: "Demo Developer",
          committedAt: isoAgo(12),
        },
        {
          sha: sharedCoreHead,
          shortSha: sharedCoreHead.slice(0, 7),
          subject: "feat(health): report version",
          author: "Demo Developer",
          committedAt: isoAgo(42),
        },
      ],
      latestRelease: {
        tag: "v0.4.2",
        name: "Aurora API 0.4.2",
        publishedAt: isoAgo(180),
        url: "https://gitlab.example.com/platform/aurora-api/-/releases/v0.4.2",
      },
    },
  },
};

if (ledgerId) {
  repositories[ledgerId] = {
    repositoryId: ledgerId,
    name: "ledger-core",
    relativePath: "ledger-core",
    remoteName: "origin",
    remoteHost: "github.com",
    provider: "github",
    projectPath: "acme/ledger-core",
    probe: {
      checkedAt: isoAgo(4),
      defaultBranch: "main",
      remoteHeadSha: ledgerHead,
      localTrackingSha: ledgerHead,
      currentBranch: "agent/refactor-oauth",
      upstreamGone: false,
      drifted: false,
      remoteBranchCount: 3,
    },
    forge: {
      syncedAt: isoAgo(4),
      webUrl: "https://github.com/acme/ledger-core",
      defaultBranch: "main",
      defaultBranchCi: {
        status: "failed",
        sha: ledgerHead,
        updatedAt: isoAgo(9),
        url: "https://github.com/acme/ledger-core/actions/runs/99412",
        failedJobs: ["unit-tests", "typecheck"],
      },
      openRequests: [
        {
          number: 18,
          title: "refactor(oauth): isolate token exchange ledger",
          sourceBranch: "agent/refactor-oauth",
          targetBranch: "main",
          author: "camille",
          draft: false,
          reviewState: "pending",
          hasConflicts: true,
          ciStatus: "failed",
          unresolvedDiscussions: 3,
          isCurrentBranch: true,
          isAgentBranch: true,
          updatedAt: isoAgo(7),
          url: "https://github.com/acme/ledger-core/pull/18",
        },
      ],
      latestRemoteCommits: [],
    },
  };
}

if (beaconId) {
  repositories[beaconId] = {
    repositoryId: beaconId,
    name: "beacon-worker",
    relativePath: "beacon-worker",
    remoteName: "origin",
    remoteHost: "gitlab.example.com",
    provider: "gitlab",
    projectPath: "platform/beacon-worker",
    probe: {
      checkedAt: isoAgo(3),
      defaultBranch: "main",
      remoteHeadSha: beaconOriginHead,
      localTrackingSha: beaconHead,
      currentBranch: "main",
      currentUpstream: "origin/main",
      upstreamGone: false,
      drifted: true,
      remoteBranchCount: 2,
    },
    forge: {
      syncedAt: isoAgo(3),
      webUrl: "https://gitlab.example.com/platform/beacon-worker",
      defaultBranch: "main",
      defaultBranchCi: {
        status: "success",
        sha: beaconOriginHead,
        updatedAt: isoAgo(18),
      },
      openRequests: [],
      latestRemoteCommits: [],
    },
  };
}

if (pulseId) {
  repositories[pulseId] = {
    repositoryId: pulseId,
    name: "pulse-web",
    relativePath: "pulse-web",
    remoteName: "origin",
    remoteHost: "github.com",
    provider: "github",
    projectPath: "acme/pulse-web",
    probe: {
      checkedAt: isoAgo(5),
      defaultBranch: "main",
      remoteHeadSha: pulseHead,
      localTrackingSha: pulseHead,
      currentBranch: "main",
      upstreamGone: false,
      drifted: false,
      remoteBranchCount: 2,
    },
    forge: {
      syncedAt: isoAgo(5),
      webUrl: "https://github.com/acme/pulse-web",
      defaultBranch: "main",
      defaultBranchCi: {
        status: "success",
        sha: pulseHead,
        updatedAt: isoAgo(15),
      },
      openRequests: [],
      latestRemoteCommits: [],
      latestRelease: {
        tag: "v2.1.0",
        name: "Pulse Web 2.1.0",
        publishedAt: isoAgo(45),
        url: "https://github.com/acme/pulse-web/releases/tag/v2.1.0",
      },
    },
  };
}

if (conflictId) {
  repositories[conflictId] = {
    repositoryId: conflictId,
    name: "conflict-sandbox",
    relativePath: "conflict-sandbox",
    remoteName: "origin",
    remoteHost: "gitlab.example.com",
    provider: "gitlab",
    projectPath: "platform/conflict-sandbox",
    probe: {
      checkedAt: isoAgo(4),
      defaultBranch: "main",
      remoteHeadSha: conflictHead,
      localTrackingSha: conflictHead,
      currentBranch: "main",
      upstreamGone: false,
      drifted: false,
      remoteBranchCount: 2,
    },
    forge: {
      syncedAt: isoAgo(4),
      webUrl: "https://gitlab.example.com/platform/conflict-sandbox",
      defaultBranch: "main",
      openRequests: [],
      latestRemoteCommits: [],
    },
  };
}

const snapshot = {
  schemaVersion: 1,
  generatedAt: nowIso,
  root,
  hosts: {
    "gitlab.example.com": {
      provider: "gitlab",
      apiUrl: "https://gitlab.example.com/api/v4",
      status: "ok",
      checkedAt: isoAgo(2),
      consecutiveFailures: 0,
    },
    "github.com": {
      provider: "github",
      apiUrl: "https://api.github.com",
      status: "ok",
      checkedAt: isoAgo(4),
      consecutiveFailures: 0,
    },
  },
  repositories,
};

function makeEvent({
  minutesAgo,
  kind,
  severity,
  repoId,
  repoName,
  summary,
  details,
}) {
  const detectedAt = isoAgo(minutesAgo);
  return {
    id: eventId(detectedAt, kind, repoId, summary),
    detectedAt,
    kind,
    severity,
    repositoryId: repoId,
    repositoryName: repoName,
    relativePath: repoName,
    summary,
    ...(details ? { details } : {}),
  };
}

const events = [
  ...(ledgerId
    ? [
        makeEvent({
          minutesAgo: 7,
          kind: "mergeRequestConflicts",
          severity: "critical",
          repoId: ledgerId,
          repoName: "ledger-core",
          summary: "!18 now has merge conflicts (agent/refactor-oauth)",
          details: {
            number: 18,
            sourceBranch: "agent/refactor-oauth",
            url: "https://github.com/acme/ledger-core/pull/18",
          },
        }),
        makeEvent({
          minutesAgo: 9,
          kind: "ciFailed",
          severity: "critical",
          repoId: ledgerId,
          repoName: "ledger-core",
          summary: "Default-branch CI failed on main (unit-tests, typecheck)",
          details: {
            branch: "main",
            sha: ledgerHead,
            failedJobs: ["unit-tests", "typecheck"],
            url: "https://github.com/acme/ledger-core/actions/runs/99412",
          },
        }),
      ]
    : []),
  makeEvent({
    minutesAgo: 5,
    kind: "mergeRequestUnresolvedIncreased",
    severity: "warning",
    repoId: auroraId,
    repoName: "aurora-api",
    summary: "!45 has new unresolved discussions (0 -> 2)",
    details: {
      number: 45,
      previousUnresolved: 0,
      unresolvedDiscussions: 2,
      url: "https://gitlab.example.com/platform/aurora-api/-/merge_requests/45",
    },
  }),
  makeEvent({
    minutesAgo: 11,
    kind: "submoduleDrifted",
    severity: "warning",
    repoId: auroraId,
    repoName: "aurora-api",
    summary: `Submodule 'libs/shared-core' remote moved ahead (${sharedCorePinned.slice(0, 7)} -> ${sharedCoreHead.slice(0, 7)})`,
    details: {
      submodulePath: "libs/shared-core",
      targetBranch: "main",
      pinnedSha: sharedCorePinned,
      remoteSha: sharedCoreHead,
    },
  }),
  ...(beaconId
    ? [
        makeEvent({
          minutesAgo: 16,
          kind: "driftDetected",
          severity: "warning",
          repoId: beaconId,
          repoName: "beacon-worker",
          summary: `Origin moved ahead on main (${beaconHead.slice(0, 7)} -> ${beaconOriginHead.slice(0, 7)})`,
          details: {
            branch: "main",
            localSha: beaconHead,
            remoteSha: beaconOriginHead,
          },
        }),
      ]
    : []),
  makeEvent({
    minutesAgo: 22,
    kind: "ciRecovered",
    severity: "info",
    repoId: auroraId,
    repoName: "aurora-api",
    summary: "Default-branch CI recovered on main",
    details: {
      branch: "main",
      sha: auroraHead,
    },
  }),
  makeEvent({
    minutesAgo: 38,
    kind: "ciFailed",
    severity: "critical",
    repoId: auroraId,
    repoName: "aurora-api",
    summary: "Default-branch CI failed on main (integration-smoke)",
    details: {
      branch: "main",
      failedJobs: ["integration-smoke"],
    },
  }),
  ...(pulseId
    ? [
        makeEvent({
          minutesAgo: 45,
          kind: "releasePublished",
          severity: "info",
          repoId: pulseId,
          repoName: "pulse-web",
          summary: "New release published: v2.1.0",
          details: {
            tag: "v2.1.0",
            previousTag: "v2.0.4",
            url: "https://github.com/acme/pulse-web/releases/tag/v2.1.0",
          },
        }),
      ]
    : []),
  makeEvent({
    minutesAgo: 70,
    kind: "mergeRequestOpened",
    severity: "info",
    repoId: auroraId,
    repoName: "aurora-api",
    summary:
      "!45 opened: feat(core): align shared-core schema v2 contract (agent/health-version -> main)",
    details: {
      number: 45,
      sourceBranch: "agent/health-version",
      targetBranch: "main",
      draft: false,
      url: "https://gitlab.example.com/platform/aurora-api/-/merge_requests/45",
    },
  }),
];

events.sort((a, b) => Date.parse(b.detectedAt) - Date.parse(a.detectedAt));

const eventsLog = {
  schemaVersion: 1,
  updatedAt: nowIso,
  root,
  events,
};

const snapOut = writeAtomicPrivateJson(dataDir, "remote-snapshot.json", snapshot);
const eventsOut = writeAtomicPrivateJson(dataDir, "remote-events.json", eventsLog);

console.log(`Seeded demo remote fixtures for root: ${root}`);
console.log(`  snapshot: ${snapOut}`);
console.log(`  events:   ${eventsOut} (${events.length} events)`);
