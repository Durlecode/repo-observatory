import type { RepositorySummary } from "@/lib/contracts";
import { visibleLineDelta } from "@/lib/format";

function visibleControl(character: string): string {
  switch (character) {
    case "\n":
      return "\\n";
    case "\r":
      return "\\r";
    case "\t":
      return "\\t";
    default:
      return `\\u${character.charCodeAt(0).toString(16).padStart(4, "0")}`;
  }
}

/**
 * Escapes the small Markdown subset used by the copied local context. Newlines
 * and other controls become visible escapes, so a hostile name or path cannot
 * inject a new heading or list item.
 */
export function escapeMarkdown(value: string): string {
  return value
    .replace(/([\\`*_{}[\]()#+.!|>~-])/g, "\\$1")
    .replace(/\p{Cc}/gu, visibleControl);
}

function hygieneSummary(repository: RepositorySummary): string {
  const signals: string[] = [];
  if (repository.hygiene.usesLegacyMaster) {
    signals.push("legacy master branch");
  }
  if (repository.hygiene.behindUpstream) {
    signals.push("behind upstream");
  }
  if (repository.hygiene.hasDetachedHead) {
    signals.push("detached HEAD");
  }
  if (repository.hygiene.canFastForward) {
    signals.push("local fast-forward possible (hint, not authorization)");
  }
  if (repository.hygiene.hasAgentsDoc) {
    signals.push("AGENTS.md or CLAUDE.md present");
  }
  return signals.length > 0 ? signals.join(" · ") : "no signals";
}

/**
 * Local, diff-free context for an agent. Paths and counters only; never file
 * contents, diffs, credentials or session data.
 */
export function repositoryMarkdownContext(
  repository: RepositorySummary,
): string {
  const upstream = repository.upstream ?? "no upstream";
  const delta = visibleLineDelta(repository.additions, repository.deletions);
  const lineDelta =
    delta.additions !== null || delta.deletions !== null
      ? `, lines${delta.additions !== null ? ` +${delta.additions}` : ""}${delta.deletions !== null ? ` −${delta.deletions}` : ""}`
      : "";
  const counts = [
    `staged ${repository.staged}`,
    `working ${repository.unstaged}`,
    `untracked ${repository.untracked}`,
    `conflicts ${repository.conflicts}`,
  ].join(", ") + lineDelta;

  const branchLine =
    repository.branches &&
    (repository.branches.mergedCount > 0 || repository.branches.goneCount > 0)
      ? `- Local branches: ${repository.branches.localCount} total (merged ${repository.branches.mergedCount}, upstream gone ${repository.branches.goneCount})`
      : null;

  return [
    `# ${escapeMarkdown(repository.name)}`,
    "",
    `- Path: ${escapeMarkdown(repository.path)}`,
    `- Branch: ${escapeMarkdown(repository.branch || "no branch")}`,
    `- Upstream: ${escapeMarkdown(upstream)}`,
    `- Ahead/behind: +${repository.ahead}/−${repository.behind}`,
    `- Local state: ${escapeMarkdown(counts)}`,
    `- Hygiene: ${escapeMarkdown(hygieneSummary(repository))}`,
    ...(branchLine ? [branchLine] : []),
    "",
    "Context generated locally by Repo Observatory. No file contents, diff, secret, or agent session is included.",
  ].join("\n");
}
