export type DiffView = "unified" | "split";

export type DiffLineKind = "context" | "addition" | "deletion" | "meta";

export type DiffLine = {
  kind: DiffLineKind;
  text: string;
  oldLine: number | null;
  newLine: number | null;
};

export type DiffHunk = {
  header: string;
  section: string;
  oldStart: number;
  newStart: number;
  lines: DiffLine[];
};

export type ParsedDiffFile = {
  header: string | null;
  path: string | null;
  headerLines: string[];
  hunks: DiffHunk[];
  binary: boolean;
  additions: number;
  deletions: number;
};

export type SplitRow =
  | { kind: "line"; left: DiffLine | null; right: DiffLine | null }
  | { kind: "meta"; line: DiffLine };

export type DiffFileSummary = {
  path: string;
  additions: number;
  deletions: number;
  binary: boolean;
};

const HUNK_PATTERN = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@(.*)$/;

const METADATA_PREFIXES = [
  "index ",
  "old mode ",
  "new mode ",
  "deleted file mode ",
  "new file mode ",
  "similarity index ",
  "dissimilarity index ",
  "rename from ",
  "rename to ",
  "copy from ",
  "copy to ",
];

const C_ESCAPES: Record<string, number> = {
  n: 10,
  t: 9,
  r: 13,
  b: 8,
  f: 12,
  v: 11,
  a: 7,
  "\\": 92,
  '"': 34,
};

const pathEncoder = new TextEncoder();
const pathDecoder = new TextDecoder();

function decodeGitPathEscapes(value: string): string {
  if (!value.includes("\\")) {
    return value;
  }
  const bytes: number[] = [];
  for (let index = 0; index < value.length; index += 1) {
    const char = value.charAt(index);
    if (char !== "\\") {
      const codePoint = value.codePointAt(index);
      const literal =
        codePoint === undefined ? char : String.fromCodePoint(codePoint);
      bytes.push(...pathEncoder.encode(literal));
      if (codePoint !== undefined && codePoint > 0xffff) {
        index += 1;
      }
      continue;
    }
    const next = value.charAt(index + 1);
    if (/^[0-7]$/.test(next)) {
      const octal = value.slice(index + 1, index + 4);
      if (/^[0-7]{3}$/.test(octal)) {
        bytes.push(Number.parseInt(octal, 8));
        index += 3;
        continue;
      }
    }
    const mapped = C_ESCAPES[next];
    if (mapped !== undefined) {
      bytes.push(mapped);
      index += 1;
      continue;
    }
    if (next) {
      bytes.push(...pathEncoder.encode(next));
      index += 1;
    }
  }
  return pathDecoder.decode(new Uint8Array(bytes));
}

function cleanGitPath(raw: string): string | null {
  let value = raw.trim();
  if (value.startsWith('"') && value.endsWith('"')) {
    value = value.slice(1, -1);
  }
  const tabIndex = value.indexOf("\t");
  if (tabIndex >= 0) {
    value = value.slice(0, tabIndex);
  }
  value = decodeGitPathEscapes(value);
  if (value === "/dev/null") {
    return null;
  }
  if (value.startsWith("a/") || value.startsWith("b/")) {
    return value.slice(2);
  }
  return value;
}

function pathFromDiffHeader(header: string): string | null {
  const quoted = header.match(/^diff --git "(.+)" "(.+)"$/);
  if (quoted) {
    const path = quoted[2];
    return path ? cleanGitPath(path) : null;
  }
  const parts = header.split(" b/");
  if (parts.length === 2) {
    return parts[1] ?? null;
  }
  return null;
}

function createFile(): ParsedDiffFile {
  return {
    header: null,
    path: null,
    headerLines: [],
    hunks: [],
    binary: false,
    additions: 0,
    deletions: 0,
  };
}

/**
 * Parses a unified Git patch into files and hunks, retaining the real
 * old/new line numbers from each hunk header. No diff is synthesized.
 */
export function parsePatch(patch: string): ParsedDiffFile[] {
  if (!patch.trim()) {
    return [];
  }

  const lines = patch.split("\n");
  if (lines.length > 0 && lines[lines.length - 1] === "") {
    lines.pop();
  }

  const files: ParsedDiffFile[] = [];
  let file = createFile();
  let hunk: DiffHunk | null = null;
  let oldNumber = 0;
  let newNumber = 0;
  let sawFileHeader = false;

  const finishFile = () => {
    if (
      file.header !== null ||
      file.hunks.length > 0 ||
      file.headerLines.length > 0
    ) {
      files.push(file);
    }
    file = createFile();
    hunk = null;
  };

  for (const line of lines) {
    if (line.startsWith("diff --git ")) {
      finishFile();
      file.header = line;
      file.path = pathFromDiffHeader(line);
      sawFileHeader = true;
      hunk = null;
      continue;
    }

    if (line.startsWith("Binary files ") || line === "GIT binary patch") {
      file.binary = true;
      file.headerLines.push(line);
      hunk = null;
      continue;
    }

    const hunkMatch = HUNK_PATTERN.exec(line);
    if (hunkMatch) {
      oldNumber = Number(hunkMatch[1]);
      newNumber = Number(hunkMatch[2]);
      hunk = {
        header: line,
        section: hunkMatch[3]?.trim() ?? "",
        oldStart: oldNumber,
        newStart: newNumber,
        lines: [],
      };
      file.hunks.push(hunk);
      continue;
    }

    if (hunk) {
      if (line.startsWith("+")) {
        hunk.lines.push({
          kind: "addition",
          text: line.slice(1),
          oldLine: null,
          newLine: newNumber,
        });
        newNumber += 1;
        file.additions += 1;
        continue;
      }

      if (line.startsWith("-")) {
        hunk.lines.push({
          kind: "deletion",
          text: line.slice(1),
          oldLine: oldNumber,
          newLine: null,
        });
        oldNumber += 1;
        file.deletions += 1;
        continue;
      }

      if (line.startsWith("\\")) {
        hunk.lines.push({
          kind: "meta",
          text: line,
          oldLine: null,
          newLine: null,
        });
        continue;
      }

      if (line.startsWith(" ")) {
        hunk.lines.push({
          kind: "context",
          text: line.slice(1),
          oldLine: oldNumber,
          newLine: newNumber,
        });
        oldNumber += 1;
        newNumber += 1;
        continue;
      }

      // Any other line ends the current hunk.
      hunk = null;
      continue;
    }

    if (line.startsWith("+++ ")) {
      const path = cleanGitPath(line.slice(4));
      if (path) {
        file.path = path;
      }
      file.headerLines.push(line);
      continue;
    }

    if (line.startsWith("--- ")) {
      const path = cleanGitPath(line.slice(4));
      if (path && !file.path) {
        file.path = path;
      }
      file.headerLines.push(line);
      continue;
    }

    if (METADATA_PREFIXES.some((prefix) => line.startsWith(prefix))) {
      file.headerLines.push(line);
    }
  }

  if (
    sawFileHeader ||
    file.header !== null ||
    file.hunks.length > 0 ||
    file.headerLines.length > 0
  ) {
    files.push(file);
  }

  return files;
}

/**
 * Lists the files actually present in a patch. Used to build the compare
 * file list from the whole-branch diff instead of the dirty worktree.
 */
export function summarizeDiffFiles(patch: string): DiffFileSummary[] {
  return parsePatch(patch).flatMap((file) =>
    file.path
      ? [
          {
            path: file.path,
            additions: file.additions,
            deletions: file.deletions,
            binary: file.binary,
          },
        ]
      : [],
  );
}

export function splitHunk(hunk: DiffHunk): SplitRow[] {
  const rows: SplitRow[] = [];
  let deletions: DiffLine[] = [];
  let additions: DiffLine[] = [];

  const flush = () => {
    const count = Math.max(deletions.length, additions.length);
    for (let index = 0; index < count; index += 1) {
      rows.push({
        kind: "line",
        left: deletions[index] ?? null,
        right: additions[index] ?? null,
      });
    }
    deletions = [];
    additions = [];
  };

  for (const line of hunk.lines) {
    if (line.kind === "deletion") {
      deletions.push(line);
      continue;
    }
    if (line.kind === "addition") {
      additions.push(line);
      continue;
    }
    flush();
    if (line.kind === "meta") {
      rows.push({ kind: "meta", line });
      continue;
    }
    rows.push({ kind: "line", left: line, right: line });
  }
  flush();

  return rows;
}
