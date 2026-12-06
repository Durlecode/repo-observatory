import assert from "node:assert/strict";
import { test } from "node:test";

import { parsePatch, summarizeDiffFiles } from "../src/lib/diff";

const AMBIGUOUS_HUNK_PATCH = [
  "diff --git a/query.sql b/query.sql",
  "index 1111111..2222222 100644",
  "--- a/query.sql",
  "+++ b/query.sql",
  "@@ -1,2 +1,2 @@",
  "--- removed comment",
  "+++ added comment",
  " SELECT 1;",
  "",
].join("\n");

test("hunk content starting with --- or +++ stays in the hunk", () => {
  const [file] = parsePatch(AMBIGUOUS_HUNK_PATCH);
  assert.ok(file);
  assert.equal(file.hunks.length, 1);

  const [deletion, addition, context] = file.hunks[0]?.lines ?? [];
  assert.ok(deletion);
  assert.ok(addition);
  assert.ok(context);

  assert.equal(deletion.kind, "deletion");
  assert.equal(deletion.text, "-- removed comment");
  assert.equal(deletion.oldLine, 1);
  assert.equal(addition.kind, "addition");
  assert.equal(addition.text, "++ added comment");
  assert.equal(addition.newLine, 1);
  assert.equal(context.kind, "context");
  assert.equal(context.text, "SELECT 1;");
  assert.equal(context.oldLine, 2);
  assert.equal(context.newLine, 2);
  assert.equal(file.additions, 1);
  assert.equal(file.deletions, 1);
  assert.equal(
    file.headerLines.some((line) => line.includes("removed comment")),
    false,
  );
});

test("mode-only patch keeps its metadata and accessible path", () => {
  const patch = [
    "diff --git a/tool.sh b/tool.sh",
    "old mode 100644",
    "new mode 100755",
    "",
  ].join("\n");

  const [file] = parsePatch(patch);
  assert.ok(file);
  assert.equal(file.path, "tool.sh");
  assert.equal(file.hunks.length, 0);
  assert.ok(file.headerLines.includes("old mode 100644"));
  assert.ok(file.headerLines.includes("new mode 100755"));
  assert.deepEqual(
    summarizeDiffFiles(patch).map((summary) => summary.path),
    ["tool.sh"],
  );
});

test("pure rename patch keeps new path and rename metadata", () => {
  const patch = [
    "diff --git a/old name.txt b/new name.txt",
    "similarity index 100%",
    "rename from old name.txt",
    "rename to new name.txt",
    "",
  ].join("\n");

  const [file] = parsePatch(patch);
  assert.ok(file);
  assert.equal(file.path, "new name.txt");
  assert.equal(file.hunks.length, 0);
  assert.ok(file.headerLines.includes("similarity index 100%"));
  assert.ok(file.headerLines.includes("rename from old name.txt"));
  assert.ok(file.headerLines.includes("rename to new name.txt"));
});

test("mixed binary patch keeps text and binary files distinct", () => {
  const patch = [
    "diff --git a/notes.txt b/notes.txt",
    "index 1111111..2222222 100644",
    "--- a/notes.txt",
    "+++ b/notes.txt",
    "@@ -1 +1 @@",
    "-old",
    "+new",
    "diff --git a/logo.png b/logo.png",
    "index 3333333..4444444 100644",
    "Binary files a/logo.png and b/logo.png differ",
    "",
  ].join("\n");

  const files = parsePatch(patch);
  assert.equal(files.length, 2);
  const [textFile, binaryFile] = files;
  assert.ok(textFile);
  assert.ok(binaryFile);
  assert.equal(textFile.path, "notes.txt");
  assert.equal(textFile.binary, false);
  assert.equal(binaryFile.path, "logo.png");
  assert.equal(binaryFile.binary, true);

  const summaries = summarizeDiffFiles(patch);
  assert.equal(summaries.length, 2);
  assert.deepEqual(
    summaries.map((summary) => [summary.path, summary.binary]),
    [
      ["notes.txt", false],
      ["logo.png", true],
    ],
  );
});
