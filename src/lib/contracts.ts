/**
 * Shared contract between the native Rust engine and the Vite frontend.
 * Rust serializes these structures with `#[serde(rename_all = "camelCase")]`.
 * IPC rejections are user-safe strings, never raw Git output.
 */

export type NonGitFolder = {
  name: string;
  path: string;
};

export type WorkspaceSnapshot = {
  /**
   * Strictly increasing revision assigned by the native engine to every
   * committed full scan, clear or affected-repository update. The frontend
   * accepts only strictly newer revisions, so delayed replies and events
   * cannot roll the workspace back.
   */
  revision: number;
  root: string | null;
  repositories: RepositorySummary[];
  /** Top-level non-Git directories under the workspace root (excluding containers of Git repos). */
  nonGitFolders: NonGitFolder[];
  warnings: string[];
  scannedAt: string | null;
};

/**
 * Locally observed Git state for a repository. Every timestamp is the instant
 * this application observed the state, never a commit, author or file date.
 */
export type RepositoryActivity = {
  /** First completed inspection that established this repository's baseline. */
  firstObservedAt: string;
  /**
   * Last completed inspection of this repository (initial scan, root rescan,
   * detail request, or a detected-change refresh). Fingerprint probes that
   * confirm an unchanged state do not update it, so it is not a heartbeat.
   */
  lastObservedAt: string;
  /** Observation that first saw a different Git state; null until a change is observed. */
  lastChangedAt: string | null;
};

/**
 * Best-effort estimate of when the files currently in the Git diff were last
 * modified. Only Git-reported paths are examined; file contents and history
 * are never verified.
 */
export type LocalModificationEstimate = {
  /** Newest acceptable working-tree mtime among currently changed files, as UTC ISO. */
  at: string;
  /** True when some paths were skipped, future-dated or beyond the inspection budget. */
  partial: boolean;
};

/** One entry of `git worktree list --porcelain`. */
export type WorktreeInfo = {
  path: string;
  /** Checked-out branch, or null for a detached worktree. */
  branch: string | null;
  /** Full commit id reported for the worktree. */
  head: string;
  isMain: boolean;
  isBare: boolean;
  isDetached: boolean;
  /** True when Git reports this worktree as prunable (directory missing or invalid). */
  prunable?: boolean;
  /** True when the worktree path resolves outside the active workspace root. */
  outsideRoot?: boolean;
};

export type SubmoduleState = "clean" | "dirty" | "drifted" | "uninitialized";

/** Read-only per-repository submodule hygiene summary for radar and alignment reports. */
export type SubmoduleHygieneSummary = {
  total: number;
  dirty: number;
  drifted: number;
  uninitialized: number;
};

/** Bounded read-only submodule inspection entry with optional intra-workspace correlation. */
export type SubmoduleInfo = {
  name: string;
  path: string;
  expectedCommit: string | null;
  checkedOutCommit: string | null;
  branch: string | null;
  state: SubmoduleState;
  url?: string;
  linkedRepositoryId?: string;
  linkedRepositoryName?: string;
  behindLinkedHead?: boolean;
};

export type BranchHygieneSummary = {
  /** Number of local branches inspected under `refs/heads/` (capped at 100). */
  localCount: number;
  /** Non-current, non-base local branches strictly merged into the local base branch. */
  mergedCount: number;
  /** Local branches whose tracked upstream is locally marked `[gone]`. */
  goneCount: number;
};

export type LocalBranchInfo = {
  name: string;
  shortHash: string;
  upstream: string | null;
  upstreamGone: boolean;
  ahead: number;
  behind: number;
  committedAt: string | null;
  isCurrent: boolean;
  isAgentBranch: boolean;
  mergedIntoBase: boolean;
  worktreePath: string | null;
};

export type RepositoryHygiene = {
  /** The repository's default branch is still `master`. */
  usesLegacyMaster: boolean;
  /** The checked-out branch is behind its configured upstream. */
  behindUpstream: boolean;
  /** The main worktree is on a detached HEAD. */
  hasDetachedHead: boolean;
  /** Local status suggests a fast-forward is possible; never a merge authorization. */
  canFastForward: boolean;
  /** An AGENTS.md file exists at the repository root. */
  hasAgentsDoc: boolean;
};

export type WorktreeOverlap = {
  siblingId: string;
  siblingName: string;
  siblingBranch: string;
  paths: string[];
  totalPaths: number;
};

export type RepositorySummary = {
  id: string;
  name: string;
  path: string;
  /** Checked-out branch, or the detached label (`HEAD`). */
  branch: string;
  isAgentBranch: boolean;
  isWorktree: boolean;
  worktrees: WorktreeInfo[];
  upstream: string | null;
  ahead: number;
  behind: number;
  staged: number;
  unstaged: number;
  untracked: number;
  conflicts: number;
  additions: number;
  deletions: number;
  lastFetch: string | null;
  error?: string;
  /**
   * Observed Git activity, or null when the repository has no reliable
   * observation (inspection failure, unreachable repository, pending first
   * observation).
   */
  activity: RepositoryActivity | null;
  /**
   * Estimated local modification date of the files currently in the diff, or
   * null when the repository is clean, failed to inspect, or only reports
   * deleted paths.
   */
  localModificationEstimate: LocalModificationEstimate | null;
  /** Explicit non-fatal limits: approximate untracked counts, capped refs, etc. */
  warnings?: string[];
  /** Local hygiene flags observed with the same status pass. */
  hygiene: RepositoryHygiene;
  /** Read-only local branch hygiene counts (no fetch, no deletion). */
  branches?: BranchHygieneSummary;
  /** Declared submodule count from `.gitmodules`, omitted when zero. */
  submoduleCount?: number;
  /** Read-only submodule hygiene counts (`dirty`/`drifted`/`uninitialized`), omitted when zero. */
  submodules?: SubmoduleHygieneSummary;
  /** Saved local `git stash` entry count, omitted when zero. */
  stashCount?: number;
  /** Cross-worktree modified-path overlaps within the same canonical Git repository family. */
  worktreeOverlaps?: WorktreeOverlap[];
};

export type FileChange = {
  path: string;
  previousPath?: string;
  /**
   * Single Git status letter: A added, M modified, D deleted, R renamed,
   * C copied, T type changed, U conflicted, `??` untracked.
   */
  status: string;
  staged: boolean;
  unstaged: boolean;
  untracked: boolean;
  conflicted: boolean;
  additions: number;
  deletions: number;
};

export type CommitInfo = {
  hash: string;
  shortHash: string;
  subject: string;
  author: string;
  authoredAt: string;
};

export type RepositoryCommits = {
  recent: CommitInfo[];
  ahead: CommitInfo[];
  behind: CommitInfo[];
  aheadTruncated: boolean;
  behindTruncated: boolean;
};

export type CommitGraphScope = "all" | "current";

export type CommitRefKind = "head" | "local" | "remote" | "tag";

export type CommitGraphRef = {
  name: string;
  kind: CommitRefKind;
  isCurrent: boolean;
  isAgentBranch: boolean;
};

export type CommitGraphNode = {
  hash: string;
  shortHash: string;
  parents: string[];
  refs: CommitGraphRef[];
  subject: string;
  author: string;
  authoredAt: string;
};

export type CommitGraphPage = {
  scope: CommitGraphScope;
  headHash?: string | null;
  commits: CommitGraphNode[];
  hasMore: boolean;
  canLoadMore: boolean;
  truncated: boolean;
};

export type CommitFileChange = {
  path: string;
  previousPath?: string;
  status: string;
  additions: number;
  deletions: number;
  binary: boolean;
};

export type CommitDetail = {
  hash: string;
  shortHash: string;
  parents: string[];
  subject: string;
  body: string;
  author: string;
  authorEmail: string;
  authoredAt: string;
  committer: string;
  committedAt: string;
  files: CommitFileChange[];
  filesTruncated: boolean;
  totalAdditions: number;
  totalDeletions: number;
};

export type DeclaredCommand = {
  name: string;
  command: string;
  source: string;
};

export type ProjectStack = {
  packageManager?: string;
  frameworks?: string[];
  scripts?: DeclaredCommand[];
  scriptsTruncated?: boolean;
};

export type StashInfo = {
  index: number;
  reference: string;
  shortHash: string;
  branch?: string | null;
  message: string;
  createdAt?: string | null;
};

export type RepositoryDetail = {
  repository: RepositorySummary;
  files: FileChange[];
  refs: string[];
  commits: RepositoryCommits;
  branches: LocalBranchInfo[];
  branchesBaseRef?: string | null;
  branchesTruncated: boolean;
  submodules?: SubmoduleInfo[];
  submodulesTruncated?: boolean;
  stack?: ProjectStack;
  stashes?: StashInfo[];
  stashesTruncated?: boolean;
};

export type DiffResult = {
  patch: string;
  binary: boolean;
  truncated: boolean;
};

export type CarbonDiffResult = {
  netDiff: DiffResult;
  stagedAdded: number;
  stagedRemoved: number;
  unstagedAdded: number;
  unstagedRemoved: number;
  netAdded: number;
  netRemoved: number;
  cancelledLines: number;
  fullyCancelled: boolean;
  indeterminate: boolean;
};

export type TreeEntryKind = "dir" | "file" | "symlink";

export type TreeEntry = {
  name: string;
  /** Normalized `/`-separated path relative to the repository root. */
  path: string;
  kind: TreeEntryKind;
  sizeBytes?: number;
  dimmed?: boolean;
  sensitive?: boolean;
};

export type DirectoryListing = {
  /** Normalized `/`-separated relative directory path (`""` for repository root). */
  path: string;
  entries: TreeEntry[];
  truncated: boolean;
};

export type FilePreview = {
  /** Normalized `/`-separated relative file path. */
  path: string;
  sizeBytes: number;
  binary: boolean;
  truncated: boolean;
  sensitive: boolean;
  content: string;
};

export type DiffMode = "unstaged" | "staged" | "untracked" | "compare";

export type Theme = "system" | "dark" | "light";

export type RadarSort = "priority" | "recent" | "name";

export type EditorPreference =
  | "auto"
  | "antigravity"
  | "cursor"
  | "zed"
  | "vscode"
  | "intellij";

export type InstalledEditor = {
  id: Exclude<EditorPreference, "auto">;
  name: string;
  installed: boolean;
};

export type PlaybookTarget = "tern" | "clipboard" | "terminal";

/** A named repository group rooted at its own local workspace folder. */
export type RepoGroup = {
  /** Stable lowercase id, at most 64 characters. */
  id: string;
  /** Trimmed display name, at most 80 characters and case-insensitively unique. */
  name: string;
  /** Absolute local workspace root in native platform format. */
  root: string;
  /** Ordered repository paths relative to `root`; empty means no members. */
  repos: string[];
  /** Optional trimmed note, at most 240 characters. */
  note?: string;
};

export type Settings = {
  root: string | null;
  showTrayIcon: boolean;
  activityThreshold: "1h" | "24h" | "7d";
  theme: Theme;
  radarSort: RadarSort;
  preferredEditor: EditorPreference;
  playbookTarget: PlaybookTarget;
  /** Most recently used valid workspace roots, capped at 5 by Rust. */
  recentRoots: string[];
  /** Folder names matched anywhere, or relative paths under the root. */
  excludedFolders: string[];
  /** Stable repository ids (20 lowercase hex), at most 100, in priority order. */
  pinnedRepos: string[];
  /** Configured multi-root repository groups, at most 50. */
  repoGroups: RepoGroup[];
  /** Watch the active workspace root for live filesystem changes. */
  watchWorkspace: boolean;
  /** Periodically scan local processes for running coding agents in the workspace. */
  detectLocalAgents: boolean;
};

export type SettingsPatch = Partial<Omit<Settings, "recentRoots">>;

export type HarnessKind = "omp" | "claude" | "codex" | "opencode" | "aider";

export type AgentSource = "tern" | "process";

export type PlaybookId =
  | "free_session"
  | "realign_branches"
  | "migrate_master_to_main"
  | "audit_changes"
  | "prepare_commit_mr"
  | "create_worktree"
  | "clean_stale_branches"
  | "align_workspace"
  | "init_standardized_repo";

export type AgentState = "working" | "idle" | "unknown";

export type ActiveAgentSession = {
  repositoryId: string;
  harness: HarnessKind;
  source: AgentSource;
  blockId?: number;
  pid?: number;
  tabName: string;
  title: string;
  state: AgentState;
};

export type UnversionedAgentSession = {
  folderName: string;
  folderPath: string;
  harness: HarnessKind;
  source: AgentSource;
  blockId?: number;
  pid?: number;
  tabName: string;
  title: string;
  state: AgentState;
};

/** Payload of `observatory:agents-updated`. */
export type ActiveAgents = {
  ternAvailable: boolean;
  sessions: ActiveAgentSession[];
  unversionedSessions: UnversionedAgentSession[];
};

export type LaunchPlaybookRequest = {
  repositoryId?: string | null;
  playbook: PlaybookId;
  harness?: HarnessKind;
  customPrompt?: string;
};

/** Payload of `observatory:watcher-status`. */
export type WatcherStatus = {
  active: boolean;
  watchingRoot: string | null;
  lastEventAt: string | null;
  error: string | null;
};

/** Payload of `observatory:repo-updated`. */
export type RepositoryUpdateEvent = {
  repository: RepositorySummary;
  reason: "fsevents";
};

/** Payload of `observatory:select-repo` emitted by the tray menu. */
export type SelectRepositoryEvent = {
  id: string;
};

export type ForgeProvider = "gitlab" | "github" | "git";

export type HostStatus =
  | "ok"
  | "degraded"
  | "unreachable"
  | "authMissing"
  | "skipped"
  | "unknown";

export type HostHealth = {
  provider: ForgeProvider;
  apiUrl?: string;
  status: HostStatus;
  checkedAt: string;
  consecutiveFailures: number;
  message?: string;
};

export type SubmoduleProbeInfo = {
  name: string;
  path: string;
  url: string;
  remoteHost?: string;
  targetBranch?: string;
  pinnedSha?: string;
  localHeadSha?: string;
  remoteSha?: string;
  drifted: boolean;
  localMismatch?: boolean;
  error?: string;
};

export type ProbeInfo = {
  checkedAt: string;
  defaultBranch?: string;
  remoteHeadSha?: string;
  localTrackingSha?: string;
  currentBranch?: string;
  currentUpstream?: string;
  currentRemoteSha?: string;
  currentLocalTrackingSha?: string;
  upstreamGone: boolean;
  drifted: boolean;
  remoteBranchCount: number;
  latestTag?: string;
  submodules?: SubmoduleProbeInfo[];
};

export type FetchStatus =
  | "updated"
  | "upToDate"
  | "skippedLocked"
  | "skippedNoRemote"
  | "skippedUnreachable"
  | "failed"
  | "unknown";

export type FetchInfo = {
  fetchedAt: string;
  status: FetchStatus;
  updatedRefs: number;
  prunedRefs: number;
  message?: string;
};

export type CiState =
  | "success"
  | "failed"
  | "running"
  | "pending"
  | "canceled"
  | "none"
  | "unknown";

export type ReviewState =
  | "approved"
  | "changesRequested"
  | "pending"
  | "unknown";

export type OpenMergeRequest = {
  number: number;
  title: string;
  sourceBranch: string;
  targetBranch: string;
  author?: string;
  draft: boolean;
  reviewState: ReviewState;
  hasConflicts: boolean;
  ciStatus: CiState;
  unresolvedDiscussions?: number;
  isCurrentBranch?: boolean;
  isAgentBranch?: boolean;
  updatedAt?: string;
  url?: string;
};

export type CiStatusInfo = {
  status: CiState;
  sha?: string;
  updatedAt?: string;
  url?: string;
  failedJobs?: string[];
  previousFailedJobs?: string[];
};

export type RemoteCommitInfo = {
  sha: string;
  shortSha: string;
  subject: string;
  author?: string;
  committedAt?: string;
};

export type RemoteReleaseInfo = {
  tag: string;
  name?: string;
  publishedAt?: string;
  url?: string;
};

export type ForgeInfo = {
  syncedAt: string;
  webUrl?: string;
  defaultBranch?: string;
  openRequests: OpenMergeRequest[];
  defaultBranchCi?: CiStatusInfo;
  latestRemoteCommits: RemoteCommitInfo[];
  latestRelease?: RemoteReleaseInfo;
  etag?: string;
};

export type RepoRemoteSnapshot = {
  repositoryId: string;
  name: string;
  relativePath: string;
  remoteName?: string;
  remoteHost?: string;
  provider: ForgeProvider;
  projectPath?: string;
  probe?: ProbeInfo;
  fetch?: FetchInfo;
  forge?: ForgeInfo;
  error?: string;
};

/** Optional offline cache written by `repo-observatory-remote` (`remote-snapshot.json`). */
export type RemoteSnapshot = {
  schemaVersion: number;
  generatedAt: string;
  root?: string;
  hosts: Record<string, HostHealth>;
  repositories: Record<string, RepoRemoteSnapshot>;
};

export type EventSeverity = "info" | "warning" | "critical" | "unknown";

export type RemoteEventKind =
  | "driftDetected"
  | "driftResolved"
  | "upstreamGone"
  | "submoduleDrifted"
  | "ciFailed"
  | "ciFailureChanged"
  | "ciRecovered"
  | "mergeRequestOpened"
  | "mergeRequestClosed"
  | "mergeRequestConflicts"
  | "mergeRequestUnresolvedIncreased"
  | "releasePublished"
  | "unknown";

export type RemoteEventDetails = {
  branch?: string;
  localSha?: string;
  remoteSha?: string;
  previousRemoteSha?: string;
  upstream?: string;
  submodulePath?: string;
  targetBranch?: string;
  pinnedSha?: string;
  sha?: string;
  failedJobs?: string[];
  previousFailedJobs?: string[];
  url?: string;
  number?: number;
  sourceBranch?: string;
  draft?: boolean;
  previousUnresolved?: number;
  unresolvedDiscussions?: number;
  tag?: string;
  previousTag?: string;
};

export type RemoteEvent = {
  id: string;
  detectedAt: string;
  kind: RemoteEventKind;
  severity: EventSeverity;
  repositoryId: string;
  repositoryName: string;
  relativePath: string;
  summary: string;
  details?: RemoteEventDetails;
};

/** Optional bounded offline transition journal written by `repo-observatory-remote` (`remote-events.json`). */
export type RemoteEventsLog = {
  schemaVersion: number;
  updatedAt: string;
  root?: string;
  events: RemoteEvent[];
};

export type InspectorTab = "files" | "tree" | "commits" | "branches" | "remote";

/** Opt-in isolated demo launch configuration (`REPO_OBSERVATORY_DEMO_*`). */
export type DemoLaunchView = {
  preset: string | null;
  windowTitle: string | null;
  radarFilter: string | null;
  group: string | null;
  pinRepos: string[];
  repo: string | null;
  tab: InspectorTab | null;
  diffMode: DiffMode | null;
  filePath: string | null;
  openPalette: boolean;
  openSettings: boolean;
  openRemoteChanges: boolean;
};

export type DemoReadyPayload = {
  ready: boolean;
  preset: string | null;
  windowTitle: string | null;
  repoCount: number;
  selectedRepo: string | null;
  activeTab: InspectorTab | null;
  paletteOpen: boolean;
  settingsOpen: boolean;
  remoteChangesOpen: boolean;
};
