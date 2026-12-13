import type { ProjectStack, RepositorySummary } from "@/lib/contracts";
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

export function formatProjectStackSummary(stack: ProjectStack | undefined): string | null {
  if (!stack) {
    return null;
  }
  const parts: string[] = [];
  if (stack.packageManager) {
    parts.push(stack.packageManager);
  }
  for (const fw of stack.frameworks ?? []) {
    if (!parts.some((existing) => existing.toLowerCase() === fw.toLowerCase())) {
      parts.push(fw);
    }
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

/** Compact 2–3 token label for the inspector header pill; full list stays in tooltip/MCP. */
export function formatCompactStackLabel(stack: ProjectStack | undefined): string | null {
  if (!stack) {
    return null;
  }
  const parts: string[] = [];
  if (stack.packageManager) {
    parts.push(stack.packageManager);
  }
  const frameworks = (stack.frameworks ?? []).filter(
    (fw) => !parts.some((existing) => existing.toLowerCase() === fw.toLowerCase()),
  );
  // Prefer concrete app/runtime frameworks over generic language tags when > 2 exist.
  const prioritized =
    frameworks.length > 2
      ? [
          ...frameworks.filter((fw) => fw !== "TypeScript" && fw !== "Tailwind"),
          ...frameworks.filter((fw) => fw === "TypeScript" || fw === "Tailwind"),
        ]
      : frameworks;
  for (const fw of prioritized) {
    if (parts.length >= 3) {
      break;
    }
    parts.push(fw);
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

/**
 * Local, diff-free context for an agent. Paths and counters only; never file
 * contents, diffs, credentials or session data.
 */
export function repositoryMarkdownContext(
  repository: RepositorySummary,
  stack?: ProjectStack,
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

  const stashLine =
    (repository.stashCount ?? 0) > 0
      ? `- Stashes: ${repository.stashCount}`
      : null;

  const stackSummary = formatProjectStackSummary(stack);
  const stackLine = stackSummary ? `- Stack: ${escapeMarkdown(stackSummary)}` : null;

  const declaredScripts = stack?.scripts ?? [];
  const scriptsLine =
    declaredScripts.length > 0
      ? `- Declared commands: ${declaredScripts
          .slice(0, 12)
          .map((item) => `\`${escapeMarkdown(item.command)}\``)
          .join(", ")}${declaredScripts.length > 12 || stack?.scriptsTruncated ? " (+more)" : ""}`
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
    ...(stashLine ? [stashLine] : []),
    ...(stackLine ? [stackLine] : []),
    ...(scriptsLine ? [scriptsLine] : []),
    "",
    "Context generated locally by Repo Observatory. No file contents, diff, secret, or agent session is included.",
  ].join("\n");
}
