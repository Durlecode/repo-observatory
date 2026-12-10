import type {
  BranchHygieneSummary,
  DiffMode,
  FileChange,
  RepositorySummary,
  SubmoduleHygieneSummary,
  SubmoduleProbeInfo,
} from "@/lib/contracts";

const dateTimeFormatter = new Intl.DateTimeFormat("en-US", {
  dateStyle: "short",
  timeStyle: "short",
});

const exactDateTimeFormatter = new Intl.DateTimeFormat("en-US", {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  timeZoneName: "short",
});

const relativeFormatter = new Intl.RelativeTimeFormat("en-US", {
  numeric: "auto",
});

const shortDateFormatter = new Intl.DateTimeFormat("en-US", {
  day: "numeric",
  month: "short",
});

export function formatDateTime(value: string | null | undefined): string {
  if (!value) {
    return "—";
  }
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) {
    return value;
  }
  return dateTimeFormatter.format(date);
}

/** Exact local date with seconds and time zone, for tooltips; raw ISO is shown beside it. */
export function formatExactDateTime(value: string | null | undefined): string {
  if (!value) {
    return "—";
  }
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) {
    return value;
  }
  return exactDateTimeFormatter.format(date);
}

export function formatRelativeTime(
  value: string | null | undefined,
  now = Date.now(),
): string {
  if (!value) {
    return "never";
  }
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) {
    return value;
  }
  const delta = date.getTime() - now;
  const sign = delta < 0 ? -1 : 1;
  const absoluteSeconds = Math.floor(Math.abs(delta) / 1000);
  if (absoluteSeconds < 60) {
    return relativeFormatter.format(sign * absoluteSeconds, "second");
  }
  const absoluteMinutes = Math.floor(absoluteSeconds / 60);
  if (absoluteMinutes < 60) {
    return relativeFormatter.format(sign * absoluteMinutes, "minute");
  }
  const absoluteHours = Math.floor(absoluteMinutes / 60);
  if (absoluteHours < 24) {
    return relativeFormatter.format(sign * absoluteHours, "hour");
  }
  const absoluteDays = Math.floor(absoluteHours / 24);
  if (absoluteDays < 30) {
    return relativeFormatter.format(sign * absoluteDays, "day");
  }
  return formatDateTime(value);
}

/**
 * Compact radar age: `now`, `3m`, `21h`, `3d`, then a short local date such as
 * `Oct 29`. Future timestamps clamp to `now`; the label never depends on an
 * ellipsis for width.
 */
export function formatActivityAge(
  value: string | null | undefined,
  now = Date.now(),
): string {
  if (!value) {
    return "—";
  }
  const date = new Date(value);
  const timestamp = date.getTime();
  if (Number.isNaN(timestamp)) {
    return value;
  }
  const elapsedMs = Math.max(0, now - timestamp);
  const seconds = Math.floor(elapsedMs / 1_000);
  if (seconds < 60) {
    return "now";
  }
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) {
    return `${minutes}m`;
  }
  const hours = Math.floor(minutes / 60);
  if (hours < 24) {
    return `${hours}h`;
  }
  const days = Math.floor(hours / 24);
  if (days < 7) {
    return `${days}d`;
  }
  return shortDateFormatter.format(date);
}

export type VisibleLineDelta = {
  additions: number | null;
  deletions: number | null;
};

/**
 * Hides each zero line-count independently so a one-sided change never renders
 * `+0` or `−0`, and a zero/zero diff renders no delta at all.
 */
export function visibleLineDelta(
  additions: number,
  deletions: number,
): VisibleLineDelta {
  return {
    additions: additions > 0 ? additions : null,
    deletions: deletions > 0 ? deletions : null,
  };
}

export function pluralize(
  count: number,
  singular: string,
  plural = `${singular}s`,
): string {
  return `${count} ${count === 1 ? singular : plural}`;
}

export type FileStatusMeta = {
  label: string;
  short: string;
  className: string;
};

const FILE_STATUSES: Record<string, FileStatusMeta> = {
  A: {
    label: "Added",
    short: "A",
    className: "border-success/40 bg-success/10 text-success",
  },
  M: {
    label: "Modified",
    short: "M",
    className: "border-warning/40 bg-warning/10 text-warning",
  },
  D: {
    label: "Deleted",
    short: "D",
    className: "border-danger/40 bg-danger/10 text-danger",
  },
  R: {
    label: "Renamed",
    short: "R",
    className: "border-info/40 bg-info/10 text-info",
  },
  C: {
    label: "Copied",
    short: "C",
    className: "border-info/40 bg-info/10 text-info",
  },
  T: {
    label: "Type changed",
    short: "T",
    className: "border-info/40 bg-info/10 text-info",
  },
  U: {
    label: "Conflicted",
    short: "U",
    className: "border-danger/50 bg-danger/15 text-danger",
  },
  "??": {
    label: "Untracked",
    short: "?",
    className: "border-border bg-muted/50 text-muted-foreground",
  },
};

export function fileStatusMeta(status: string): FileStatusMeta {
  return (
    FILE_STATUSES[status] ?? {
      label: status,
      short: status.slice(0, 2),
      className: "border-border bg-muted/50 text-muted-foreground",
    }
  );
}

export function filesForMode(
  files: FileChange[],
  mode: DiffMode,
): FileChange[] {
  switch (mode) {
    case "staged":
      return files.filter((file) => file.staged);
    case "unstaged":
      // Conflicted entries are surfaced in the working-tree list. Their diff
      // is the working copy versus our side (--ours), labelled in the panel.
      return files.filter((file) => file.unstaged || file.conflicted);
    case "untracked":
      return files.filter((file) => file.untracked);
    case "compare":
      return files.filter((file) => !file.untracked);
  }
}

export function defaultModeFor(repository: RepositorySummary): DiffMode {
  if (repository.conflicts > 0 || repository.unstaged > 0) {
    return "unstaged";
  }
  if (repository.staged > 0) {
    return "staged";
  }
  if (repository.untracked > 0) {
    return "untracked";
  }
  return "unstaged";
}

export function firstPathForMode(
  files: FileChange[],
  mode: DiffMode,
): string | null {
  if (mode === "compare") {
    return null;
  }
  return filesForMode(files, mode)[0]?.path ?? null;
}

/**
 * Backend `unstaged` includes conflicted entries. Where conflicts are shown
 * separately, display this non-conflict remainder to avoid implying that one
 * file is two distinct changes.
 */
export function unstagedWithoutConflicts(
  repository: RepositorySummary,
): number {
  return Math.max(0, repository.unstaged - repository.conflicts);
}

export type NestedRepositoryParent = {
  /** Full parent path relative to root, e.g. `vps-backup/home/ubuntu/projects`. */
  full: string;
  /** Compact hint for narrow rows, e.g. `archive/` or `vps-backup/…`. */
  compact: string;
  /** Full repository path relative to root, e.g. `vps-backup/home/ubuntu/projects/app`. */
  relativePath: string;
};

function normalizePathSeparators(path: string): string {
  return path.replace(/\\/g, "/");
}

function relativePathFromRoot(
  root: string | null,
  repositoryPath: string,
): string | null {
  if (!root) {
    return null;
  }
  const normalizedRoot = normalizePathSeparators(root);
  const trimmedRoot =
    normalizedRoot.length > 1
      ? normalizedRoot.replace(/\/+$/, "")
      : normalizedRoot;
  const normalizedRepo = normalizePathSeparators(repositoryPath);
  const prefix = trimmedRoot === "/" ? "/" : `${trimmedRoot}/`;
  const isWindowsDrive = /^[A-Za-z]:\//.test(prefix);
  const matchesPrefix = isWindowsDrive
    ? normalizedRepo.toLowerCase().startsWith(prefix.toLowerCase())
    : normalizedRepo.startsWith(prefix);
  if (!matchesPrefix) {
    return null;
  }
  const relative = normalizedRepo.slice(prefix.length);
  return relative.length > 0 ? relative : null;
}

/**
 * Computes the repository path relative to the workspace root, falling back to
 * the repository name when the root is absent or does not prefix the path.
 */
export function repositoryRelativePath(
  root: string | null,
  repositoryPath: string,
  fallbackName?: string,
): string {
  return relativePathFromRoot(root, repositoryPath) ?? fallbackName ?? repositoryPath;
}

/**
 * Returns parent-folder metadata only when a repository is nested below the
 * top level of the workspace root (`relativePath` contains `/`). Top-level
 * repositories return null so ordinary rows stay uncluttered.
 */
export function nestedRepositoryParent(
  root: string | null,
  repositoryPath: string,
): NestedRepositoryParent | null {
  const relativePath = relativePathFromRoot(root, repositoryPath);
  if (!relativePath) {
    return null;
  }
  const slashIndex = relativePath.lastIndexOf("/");
  if (slashIndex <= 0) {
    return null;
  }
  const full = relativePath.slice(0, slashIndex);
  const segments = full.split("/");
  const compact = segments.length > 1 ? `${segments[0]}/…` : `${full}/`;
  return { full, compact, relativePath };
}

export type StaleBranchBadge = {
  label: string;
  hint: string;
  hasGone: boolean;
};

/**
 * Compact factual summary for local branches that are strictly merged into the
 * local base branch or whose tracked upstream is marked `[gone]`. Returns null
 * when neither signal is present so ordinary radar rows stay uncluttered.
 */
export function staleBranchBadge(
  summary: BranchHygieneSummary | undefined,
): StaleBranchBadge | null {
  if (!summary || (summary.mergedCount === 0 && summary.goneCount === 0)) {
    return null;
  }
  const { localCount, mergedCount, goneCount } = summary;
  const label =
    mergedCount > 0 && goneCount > 0
      ? `${mergedCount}m · ${goneCount}g`
      : goneCount > 0
        ? `${goneCount} gone`
        : `${mergedCount} merged`;

  const parts: string[] = [];
  if (mergedCount > 0) {
    parts.push(pluralize(mergedCount, "merged branch", "merged branches"));
  }
  if (goneCount > 0) {
    parts.push(`${goneCount} upstream gone`);
  }
  const hint = `${parts.join(" · ")} (${pluralize(localCount, "local branch", "local branches")}) · local view only, no fetch`;
  return {
    label,
    hint,
    hasGone: goneCount > 0,
  };
}

export type SubmoduleBadge = {
  label: string;
  hint: string;
  severity: "warning" | "info" | "neutral";
};

/**
 * Compact factual pill for declared submodules on a radar row. Returns null when
 * no submodules are declared so repositories without `.gitmodules` stay uncluttered.
 * Optionally blends remote submodule drift from `remote-snapshot.json` into the
 * same pill without adding a second badge.
 */
export function submoduleBadge(
  summary: SubmoduleHygieneSummary | undefined,
  fallbackCount?: number,
  remoteSubmodules?: readonly SubmoduleProbeInfo[],
  remoteTimestamp?: string | null,
  now = Date.now(),
): SubmoduleBadge | null {
  const total = summary?.total ?? fallbackCount ?? 0;
  if (total === 0) {
    return null;
  }
  const dirty = summary?.dirty ?? 0;
  const drifted = summary?.drifted ?? 0;
  const uninitialized = summary?.uninitialized ?? 0;
  const remoteDrifted = (remoteSubmodules ?? []).filter((sub) => sub.drifted);
  const remoteErrors = (remoteSubmodules ?? []).filter((sub) =>
    Boolean(sub.error),
  );

  let label = `${total} sub`;
  let severity: SubmoduleBadge["severity"] = "neutral";
  if (dirty > 0) {
    label = `${total} sub · dirty`;
    severity = "warning";
  } else if (drifted > 0) {
    label = `${total} sub · drifted`;
    severity = "info";
  } else if (remoteDrifted.length > 0) {
    label = `${total} sub · remote`;
    severity = "info";
  } else if (uninitialized > 0) {
    label = `${total} sub · uninit`;
    severity = "neutral";
  }

  const parts: string[] = [];
  if (dirty > 0) {
    parts.push(`${dirty} dirty`);
  }
  if (drifted > 0) {
    parts.push(`${drifted} local ≠ pin`);
  }
  if (uninitialized > 0) {
    parts.push(`${uninitialized} uninitialized`);
  }
  const localDetail = parts.length > 0 ? parts.join(" · ") : "all clean locally";

  const remoteParts: string[] = [];
  if (remoteDrifted.length > 0) {
    const names = remoteDrifted
      .slice(0, 3)
      .map((sub) => sub.path)
      .join(", ");
    const suffix = remoteDrifted.length > 3 ? ", …" : "";
    remoteParts.push(`${remoteDrifted.length} remote drifted (${names}${suffix})`);
  }
  if (remoteErrors.length > 0) {
    remoteParts.push(`${remoteErrors.length} remote probe error`);
  }
  const remoteSuffix =
    remoteParts.length > 0
      ? ` · ${remoteParts.join(" · ")} via repo-observatory-remote${remoteTimestamp ? ` · ${formatActivityAge(remoteTimestamp, now)}` : ""}`
      : "";

  const hint = `${pluralize(total, "submodule")} (${localDetail}) · read-only local view, no fetch or submodule update${remoteSuffix}`;
  return { label, hint, severity };
}


