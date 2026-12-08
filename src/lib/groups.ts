import type { RepoGroup, RepositorySummary } from "@/lib/contracts";
import { repositoryRelativePath } from "@/lib/format";
import { IS_MACOS } from "@/lib/platform";

export const MAX_REPO_GROUPS = 50;
export const MAX_REPOS_PER_GROUP = 100;
export const MAX_GROUP_ID_LEN = 64;
export const MAX_GROUP_NAME_CHARS = 80;
export const MAX_GROUP_NOTE_CHARS = 240;

const DEFAULT_CASE_INSENSITIVE = !IS_MACOS;

function isWindowsDriveRoot(value: string): boolean {
  return /^[A-Za-z]:[/\\]$/.test(value);
}

/**
 * Normalizes a workspace root for client-side group scoping. Mirrors Rust's
 * platform identity: case-insensitive on Windows, exact on Unix.
 */
export function normalizeGroupRootKey(
  root: string,
  caseInsensitive: boolean = DEFAULT_CASE_INSENSITIVE,
): string {
  let normalized = root.replace(/\\/g, "/");
  while (
    normalized.length > 1 &&
    normalized.endsWith("/") &&
    !isWindowsDriveRoot(normalized)
  ) {
    normalized = normalized.slice(0, -1);
  }
  return caseInsensitive ? normalized.toLowerCase() : normalized;
}

/** Normalizes a relative repository path to `/` separators without leading/trailing slashes. */
export function normalizeGroupRepoPath(value: string): string {
  return value.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
}

function repoPathKey(
  value: string,
  caseInsensitive: boolean = DEFAULT_CASE_INSENSITIVE,
): string {
  const normalized = normalizeGroupRepoPath(value);
  return caseInsensitive ? normalized.toLowerCase() : normalized;
}

/** Returns only the groups belonging to `root`, preserving stored order. */
export function groupsForRoot(
  groups: readonly RepoGroup[],
  root: string | null,
  caseInsensitive: boolean = DEFAULT_CASE_INSENSITIVE,
): RepoGroup[] {
  if (!root) {
    return [];
  }
  const targetKey = normalizeGroupRootKey(root, caseInsensitive);
  return groups.filter(
    (group) => normalizeGroupRootKey(group.root, caseInsensitive) === targetKey,
  );
}

/**
 * Generates a valid lowercase `[a-z0-9][a-z0-9_-]*` group id from a display
 * name, appending `-2`, `-3`, ... when colliding with `existingIds`.
 */
export function slugifyGroupId(
  name: string,
  existingIds: ReadonlySet<string>,
): string {
  const ascii = name
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^[-_]+|[-_]+$/g, "");
  const base = (ascii.length > 0 && /^[a-z0-9]/.test(ascii) ? ascii : "group").slice(
    0,
    MAX_GROUP_ID_LEN,
  );
  if (!existingIds.has(base)) {
    return base;
  }
  for (let suffix = 2; suffix < 10_000; suffix += 1) {
    const tag = `-${suffix}`;
    const candidate = `${base.slice(0, MAX_GROUP_ID_LEN - tag.length)}${tag}`;
    if (!existingIds.has(candidate)) {
      return candidate;
    }
  }
  return base;
}

export type ResolvedGroupState = {
  matched: RepositorySummary[];
  missingRepos: string[];
  distinctBranches: string[];
  branchesAligned: boolean;
};

/**
 * Resolves a group's ordered relative paths against the currently discovered
 * repositories under `root`. Preserves the group's explicit release order and
 * computes factual local branch alignment across matched members.
 */
export function resolveGroupMembers(
  group: RepoGroup,
  root: string,
  repositories: readonly RepositorySummary[],
  caseInsensitive: boolean = DEFAULT_CASE_INSENSITIVE,
): ResolvedGroupState {
  const byRelativeKey = new Map<string, RepositorySummary>();
  for (const repository of repositories) {
    const relative = normalizeGroupRepoPath(
      repositoryRelativePath(root, repository.path, repository.name),
    );
    const key = repoPathKey(relative, caseInsensitive);
    if (!byRelativeKey.has(key)) {
      byRelativeKey.set(key, repository);
    }
  }

  const matched: RepositorySummary[] = [];
  const seenIds = new Set<string>();
  const missingRepos: string[] = [];

  for (const configured of group.repos) {
    const key = repoPathKey(configured, caseInsensitive);
    const found = byRelativeKey.get(key);
    if (!found) {
      missingRepos.push(configured);
      continue;
    }
    if (!seenIds.has(found.id)) {
      seenIds.add(found.id);
      matched.push(found);
    }
  }

  const branches = new Set<string>();
  let allSuccessful = matched.length > 0;
  for (const repository of matched) {
    if (
      repository.error !== undefined ||
      repository.hygiene.hasDetachedHead ||
      repository.branch === "HEAD" ||
      !repository.branch
    ) {
      allSuccessful = false;
      continue;
    }
    branches.add(repository.branch);
  }
  const distinctBranches = Array.from(branches).sort((a, b) =>
    a.localeCompare(b),
  );

  return {
    matched,
    missingRepos,
    distinctBranches,
    branchesAligned: allSuccessful && distinctBranches.length <= 1,
  };
}

/** Inserts or updates a group in-place by `(root, id)`. */
export function upsertRepoGroup(
  allGroups: readonly RepoGroup[],
  next: RepoGroup,
  caseInsensitive: boolean = DEFAULT_CASE_INSENSITIVE,
): RepoGroup[] {
  const targetRoot = normalizeGroupRootKey(next.root, caseInsensitive);
  const index = allGroups.findIndex(
    (candidate) =>
      candidate.id === next.id &&
      normalizeGroupRootKey(candidate.root, caseInsensitive) === targetRoot,
  );
  if (index === -1) {
    return [...allGroups, next];
  }
  const updated = allGroups.slice();
  updated[index] = next;
  return updated;
}

/** Deletes a group identified by `(root, id)`. */
export function deleteRepoGroup(
  allGroups: readonly RepoGroup[],
  root: string,
  id: string,
  caseInsensitive: boolean = DEFAULT_CASE_INSENSITIVE,
): RepoGroup[] {
  const targetRoot = normalizeGroupRootKey(root, caseInsensitive);
  return allGroups.filter(
    (candidate) =>
      !(
        candidate.id === id &&
        normalizeGroupRootKey(candidate.root, caseInsensitive) === targetRoot
      ),
  );
}

/** Toggles one normalized relative path in a specific group while preserving member order. */
export function toggleRepoInGroup(
  allGroups: readonly RepoGroup[],
  root: string,
  groupId: string,
  relativePath: string,
  caseInsensitive: boolean = DEFAULT_CASE_INSENSITIVE,
): RepoGroup[] {
  const targetRoot = normalizeGroupRootKey(root, caseInsensitive);
  const normalizedPath = normalizeGroupRepoPath(relativePath);
  const targetRepoKey = repoPathKey(normalizedPath, caseInsensitive);
  return allGroups.map((candidate) => {
    if (
      candidate.id !== groupId ||
      normalizeGroupRootKey(candidate.root, caseInsensitive) !== targetRoot
    ) {
      return candidate;
    }
    const exists = candidate.repos.some(
      (entry) => repoPathKey(entry, caseInsensitive) === targetRepoKey,
    );
    const nextRepos = exists
      ? candidate.repos.filter(
          (entry) => repoPathKey(entry, caseInsensitive) !== targetRepoKey,
        )
      : candidate.repos.length >= MAX_REPOS_PER_GROUP
        ? candidate.repos
        : [...candidate.repos, normalizedPath];
    return { ...candidate, repos: nextRepos };
  });
}

/** Moves an entry from `fromIndex` to `toIndex`, returning a new array. */
export function reorderGroupRepos(
  repos: readonly string[],
  fromIndex: number,
  toIndex: number,
): string[] {
  if (
    fromIndex < 0 ||
    toIndex < 0 ||
    fromIndex >= repos.length ||
    toIndex >= repos.length ||
    fromIndex === toIndex
  ) {
    return repos.slice();
  }
  const next = repos.slice();
  const [moved] = next.splice(fromIndex, 1);
  if (moved !== undefined) {
    next.splice(toIndex, 0, moved);
  }
  return next;
}

/** Checks whether a repository relative path is a member of `group`. */
export function groupContainsRepo(
  group: RepoGroup,
  relativePath: string,
  caseInsensitive: boolean = DEFAULT_CASE_INSENSITIVE,
): boolean {
  const needle = repoPathKey(relativePath, caseInsensitive);
  return group.repos.some(
    (entry) => repoPathKey(entry, caseInsensitive) === needle,
  );
}
