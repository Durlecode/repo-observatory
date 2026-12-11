import type {
  DirectoryListing,
  FileChange,
  FilePreview,
  TreeEntry,
} from "@/lib/contracts";

/** Compact human-readable byte size for file headers and tooltips. */
export function formatByteSize(bytes: number | undefined): string {
  if (bytes === undefined || !Number.isFinite(bytes) || bytes < 0) {
    return "—";
  }
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  const kb = bytes / 1024;
  if (kb < 1024) {
    return `${kb < 10 ? kb.toFixed(1) : Math.round(kb)} KB`;
  }
  const mb = kb / 1024;
  if (mb < 1024) {
    return `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`;
  }
  const gb = mb / 1024;
  return `${gb.toFixed(1)} GB`;
}

/**
 * Joins a repository root path with a `/`-separated relative path while preserving the root's
 * native separator (`\` on Windows, `/` on POSIX).
 */
export function joinNativeRepoPath(
  repoPath: string,
  relativePath: string,
): string {
  if (!relativePath) {
    return repoPath;
  }
  const usesBackslash = repoPath.includes("\\");
  const separator = usesBackslash ? "\\" : "/";
  const trimmedRoot = repoPath.replace(/[\\/]+$/, "");
  const normalizedRel = usesBackslash
    ? relativePath.replace(/\//g, "\\")
    : relativePath;
  return `${trimmedRoot}${separator}${normalizedRel}`;
}

export type ChangedStatusIndex = {
  byPath: Map<string, FileChange>;
  dirtyDirs: Set<string>;
};

/**
 * Cross-references `detail.files` with tree paths so changed files display their Git status badge
 * and ancestor directories display a subtle indicator.
 */
export function buildChangedStatusIndex(
  files: readonly FileChange[],
): ChangedStatusIndex {
  const byPath = new Map<string, FileChange>();
  const dirtyDirs = new Set<string>();

  for (const file of files) {
    const normalized = file.path.replace(/\\/g, "/");
    if (!byPath.has(normalized)) {
      byPath.set(normalized, file);
    }
    let slash = normalized.lastIndexOf("/");
    while (slash > 0) {
      const parent = normalized.slice(0, slash);
      dirtyDirs.add(parent);
      slash = parent.lastIndexOf("/");
    }
  }

  return { byPath, dirtyDirs };
}

/** Splits text preview content into lines without counting a trailing final newline as an extra line. */
export function splitPreviewLines(content: string): string[] {
  if (content.length === 0) {
    return [];
  }
  const normalized = content.replace(/\r\n/g, "\n");
  const lines = normalized.split("\n");
  if (lines.length > 0 && lines[lines.length - 1] === "") {
    lines.pop();
  }
  return lines;
}

/**
 * Filters a directory's entries against a lowercase search needle, keeping directories that either
 * match by name/path or contain any matching descendant among already-loaded listings.
 */
export function filterTreeEntries(
  entries: readonly TreeEntry[],
  rawNeedle: string,
  listingsByPath: Readonly<Record<string, DirectoryListing>>,
): TreeEntry[] {
  const needle = rawNeedle.trim().toLowerCase();
  if (!needle) {
    return [...entries];
  }

  const hasMatchingDescendant = (dirPath: string): boolean => {
    const listing = listingsByPath[dirPath];
    if (!listing) {
      return false;
    }
    return listing.entries.some(
      (entry) =>
        entry.name.toLowerCase().includes(needle) ||
        entry.path.toLowerCase().includes(needle) ||
        (entry.kind === "dir" && hasMatchingDescendant(entry.path)),
    );
  };

  return entries.filter(
    (entry) =>
      entry.name.toLowerCase().includes(needle) ||
      entry.path.toLowerCase().includes(needle) ||
      (entry.kind === "dir" && hasMatchingDescendant(entry.path)),
  );
}

/** Looks up a selected file's `TreeEntry` inside the already-loaded directory listings. */
export function findLoadedTreeEntry(
  path: string | null,
  listingsByPath: Readonly<Record<string, DirectoryListing>>,
): TreeEntry | null {
  if (!path) {
    return null;
  }
  const slash = path.lastIndexOf("/");
  const parentDir = slash > 0 ? path.slice(0, slash) : "";
  const listing = listingsByPath[parentDir];
  if (!listing) {
    return null;
  }
  return listing.entries.find((entry) => entry.path === path) ?? null;
}

/**
 * Determines whether external open actions (Open in Editor / Reveal in Finder) may be surfaced
 * for the selected tree file. Fails closed while loading or while a sensitive file remains veiled.
 */
export function canOpenSelectedTreeFile({
  selectedPath,
  preview,
  previewLoading,
  selectedEntry,
  revealedPaths,
}: {
  selectedPath: string | null;
  preview: Pick<FilePreview, "path" | "sensitive"> | null;
  previewLoading: boolean;
  selectedEntry: Pick<TreeEntry, "path" | "sensitive"> | null;
  revealedPaths: ReadonlySet<string>;
}): boolean {
  if (!selectedPath || previewLoading) {
    return false;
  }
  if (preview && preview.path === selectedPath) {
    return !preview.sensitive || revealedPaths.has(preview.path);
  }
  if (selectedEntry && selectedEntry.path === selectedPath) {
    return !selectedEntry.sensitive || revealedPaths.has(selectedPath);
  }
  return false;
}
