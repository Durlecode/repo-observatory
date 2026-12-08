import { useEffect, useId, useMemo, useState } from "react";
import {
  AlertCircleIcon,
  ArrowDownIcon,
  ArrowUpIcon,
  CheckIcon,
  CopyIcon,
  LayersIcon,
  PackageIcon,
  PlusIcon,
  SaveIcon,
  SearchIcon,
  Trash2Icon,
  XIcon,
} from "lucide-react";

import { Alert, AlertDescription } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Separator } from "@/components/ui/separator";
import { Spinner } from "@/components/ui/spinner";
import { copyText } from "@/lib/clipboard";
import type { RepoGroup, RepositorySummary } from "@/lib/contracts";
import { pluralize, repositoryRelativePath } from "@/lib/format";
import {
  deleteRepoGroup,
  groupsForRoot,
  MAX_GROUP_NAME_CHARS,
  MAX_GROUP_NOTE_CHARS,
  MAX_REPO_GROUPS,
  MAX_REPOS_PER_GROUP,
  normalizeGroupRepoPath,
  reorderGroupRepos,
  slugifyGroupId,
  upsertRepoGroup,
} from "@/lib/groups";
import { getRepositoryDetail } from "@/lib/tauri-api";
import { cn } from "@/lib/utils";

type EditorMode =
  | { kind: "existing"; id: string }
  | { kind: "new" };

export interface GroupManagerDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  root: string | null;
  allGroups: readonly RepoGroup[];
  repositories: readonly RepositorySummary[];
  initialGroupId: string | null;
  initialSeedRepos: readonly string[] | null;
  activeGroupId: string | null;
  busy: boolean;
  onSaveGroups: (nextGroups: RepoGroup[]) => Promise<boolean>;
  onSelectActiveGroup: (id: string | null) => void;
}

export function GroupManagerDialog({
  open,
  onOpenChange,
  root,
  allGroups,
  repositories,
  initialGroupId,
  initialSeedRepos,
  activeGroupId,
  busy,
  onSaveGroups,
  onSelectActiveGroup,
}: GroupManagerDialogProps) {
  const nameId = useId();
  const noteId = useId();

  const rootGroups = useMemo(
    () => groupsForRoot(allGroups, root),
    [allGroups, root],
  );

  const repoByRelativePath = useMemo(() => {
    const map = new Map<string, RepositorySummary>();
    if (!root) {
      return map;
    }
    for (const repo of repositories) {
      const relative = normalizeGroupRepoPath(
        repositoryRelativePath(root, repo.path, repo.name),
      );
      map.set(relative, repo);
    }
    return map;
  }, [repositories, root]);

  const repoById = useMemo(() => {
    const map = new Map<string, RepositorySummary>();
    for (const repo of repositories) {
      map.set(repo.id, repo);
    }
    return map;
  }, [repositories]);

  const [mode, setMode] = useState<EditorMode>({ kind: "new" });
  const [draftName, setDraftName] = useState("");
  const [draftNote, setDraftNote] = useState("");
  const [draftRepos, setDraftRepos] = useState<string[]>([]);
  const [repoSearch, setRepoSearch] = useState("");
  const [saving, setSaving] = useState(false);
  const [linkedLoading, setLinkedLoading] = useState(false);
  const [copiedId, setCopiedId] = useState(false);
  const [feedback, setFeedback] = useState<{
    tone: "error" | "info" | "success";
    text: string;
  } | null>(null);

  useEffect(() => {
    if (!open) {
      return;
    }
    setFeedback(null);
    setRepoSearch("");
    setCopiedId(false);

    if (initialSeedRepos !== null) {
      setMode({ kind: "new" });
      setDraftName("");
      setDraftNote("");
      setDraftRepos(
        Array.from(new Set(initialSeedRepos.map(normalizeGroupRepoPath))),
      );
      return;
    }

    const existing =
      (initialGroupId
        ? rootGroups.find((group) => group.id === initialGroupId)
        : null) ??
      rootGroups[0] ??
      null;

    if (existing) {
      setMode({ kind: "existing", id: existing.id });
      setDraftName(existing.name);
      setDraftNote(existing.note ?? "");
      setDraftRepos(existing.repos.slice());
    } else {
      setMode({ kind: "new" });
      setDraftName("");
      setDraftNote("");
      setDraftRepos([]);
    }
  }, [open, initialGroupId, initialSeedRepos, rootGroups]);

  const existingIds = useMemo(
    () => new Set(rootGroups.map((group) => group.id)),
    [rootGroups],
  );

  const resolvedId = useMemo(() => {
    if (mode.kind === "existing") {
      return mode.id;
    }
    return slugifyGroupId(draftName || "group", existingIds);
  }, [draftName, existingIds, mode]);

  const draftRepoSet = useMemo(() => new Set(draftRepos), [draftRepos]);

  const availableRepos = useMemo(() => {
    if (!root) {
      return [];
    }
    const needle = repoSearch.trim().toLowerCase();
    return repositories
      .map((repo) => ({
        repo,
        relativePath: normalizeGroupRepoPath(
          repositoryRelativePath(root, repo.path, repo.name),
        ),
      }))
      .filter(({ repo, relativePath }) => {
        if (draftRepoSet.has(relativePath)) {
          return false;
        }
        if (!needle) {
          return true;
        }
        return (
          repo.name.toLowerCase().includes(needle) ||
          relativePath.toLowerCase().includes(needle) ||
          repo.branch.toLowerCase().includes(needle)
        );
      })
      .sort((a, b) => a.relativePath.localeCompare(b.relativePath));
  }, [draftRepoSet, repoSearch, repositories, root]);

  const membersWithSubmodules = useMemo(
    () =>
      draftRepos
        .map((rel) => repoByRelativePath.get(rel))
        .filter(
          (repo): repo is RepositorySummary =>
            repo !== undefined && (repo.submoduleCount ?? 0) > 0,
        ),
    [draftRepos, repoByRelativePath],
  );

  const selectGroupForEdit = (group: RepoGroup) => {
    setMode({ kind: "existing", id: group.id });
    setDraftName(group.name);
    setDraftNote(group.note ?? "");
    setDraftRepos(group.repos.slice());
    setFeedback(null);
    setCopiedId(false);
  };

  const startNewGroup = () => {
    setMode({ kind: "new" });
    setDraftName("");
    setDraftNote("");
    setDraftRepos([]);
    setFeedback(null);
    setCopiedId(false);
  };

  const addRepo = (relativePath: string) => {
    if (draftRepoSet.has(relativePath)) {
      return;
    }
    if (draftRepos.length >= MAX_REPOS_PER_GROUP) {
      setFeedback({
        tone: "error",
        text: `Group limit of ${MAX_REPOS_PER_GROUP} repositories reached.`,
      });
      return;
    }
    setDraftRepos((current) => [...current, relativePath]);
    setFeedback(null);
  };

  const removeRepo = (relativePath: string) => {
    setDraftRepos((current) => current.filter((entry) => entry !== relativePath));
    setFeedback(null);
  };

  const moveRepo = (index: number, delta: number) => {
    setDraftRepos((current) => reorderGroupRepos(current, index, index + delta));
  };

  const handleIncludeLinkedSubmodules = async () => {
    if (!root || membersWithSubmodules.length === 0 || linkedLoading) {
      return;
    }
    setLinkedLoading(true);
    setFeedback(null);
    try {
      const details = await Promise.all(
        membersWithSubmodules.map((repo) =>
          getRepositoryDetail(repo.id).catch(() => null),
        ),
      );
      const discovered: string[] = [];
      for (const detail of details) {
        if (!detail) {
          continue;
        }
        for (const sub of detail.submodules ?? []) {
          if (!sub.linkedRepositoryId) {
            continue;
          }
          const linkedRepo = repoById.get(sub.linkedRepositoryId);
          if (!linkedRepo) {
            continue;
          }
          const rel = normalizeGroupRepoPath(
            repositoryRelativePath(root, linkedRepo.path, linkedRepo.name),
          );
          if (!draftRepoSet.has(rel) && !discovered.includes(rel)) {
            discovered.push(rel);
          }
        }
      }
      if (discovered.length === 0) {
        setFeedback({
          tone: "info",
          text: "No additional linked submodule repositories found in this workspace.",
        });
        return;
      }
      setDraftRepos((current) => {
        const merged = [...discovered, ...current];
        return merged.slice(0, MAX_REPOS_PER_GROUP);
      });
      setFeedback({
        tone: "success",
        text: `Prepended ${pluralize(discovered.length, "linked submodule repo", "linked submodule repos")} ahead of consumers.`,
      });
    } finally {
      setLinkedLoading(false);
    }
  };

  const handleSave = async () => {
    if (!root || saving || busy) {
      return;
    }
    const trimmedName = draftName.trim();
    if (!trimmedName) {
      setFeedback({ tone: "error", text: "Enter a group name." });
      return;
    }
    if (trimmedName.length > MAX_GROUP_NAME_CHARS) {
      setFeedback({
        tone: "error",
        text: `Group name must be at most ${MAX_GROUP_NAME_CHARS} characters.`,
      });
      return;
    }
    const trimmedNote = draftNote.trim();
    if (trimmedNote.length > MAX_GROUP_NOTE_CHARS) {
      setFeedback({
        tone: "error",
        text: `Group note must be at most ${MAX_GROUP_NOTE_CHARS} characters.`,
      });
      return;
    }
    const collidingName = rootGroups.find(
      (candidate) =>
        candidate.name.trim().toLowerCase() === trimmedName.toLowerCase() &&
        (mode.kind === "new" || candidate.id !== mode.id),
    );
    if (collidingName) {
      setFeedback({
        tone: "error",
        text: `Another group in this workspace is already named "${collidingName.name}".`,
      });
      return;
    }
    if (mode.kind === "new" && allGroups.length >= MAX_REPO_GROUPS) {
      setFeedback({
        tone: "error",
        text: `Maximum of ${MAX_REPO_GROUPS} repository groups reached.`,
      });
      return;
    }

    const nextGroup: RepoGroup = {
      id: resolvedId,
      name: trimmedName,
      root,
      repos: draftRepos,
      ...(trimmedNote.length > 0 ? { note: trimmedNote } : {}),
    };
    const nextAll = upsertRepoGroup(allGroups, nextGroup);
    setSaving(true);
    setFeedback(null);
    try {
      const ok = await onSaveGroups(nextAll);
      if (ok) {
        setMode({ kind: "existing", id: nextGroup.id });
        setFeedback({
          tone: "success",
          text: `Saved "${nextGroup.name}" (--group ${nextGroup.id}).`,
        });
      } else {
        setFeedback({
          tone: "error",
          text: "Could not save group. Verify name, note, and repository paths.",
        });
      }
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async () => {
    if (!root || mode.kind !== "existing" || saving || busy) {
      return;
    }
    const deletingId = mode.id;
    const nextAll = deleteRepoGroup(allGroups, root, deletingId);
    setSaving(true);
    setFeedback(null);
    try {
      const ok = await onSaveGroups(nextAll);
      if (ok) {
        if (activeGroupId === deletingId) {
          onSelectActiveGroup(null);
        }
        const remaining = groupsForRoot(nextAll, root);
        if (remaining[0]) {
          selectGroupForEdit(remaining[0]);
        } else {
          startNewGroup();
        }
      } else {
        setFeedback({ tone: "error", text: "Could not delete group." });
      }
    } finally {
      setSaving(false);
    }
  };

  const handleCopyId = async () => {
    const copied = await copyText(resolvedId);
    if (copied) {
      setCopiedId(true);
      window.setTimeout(() => setCopiedId(false), 1500);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="flex max-h-[calc(100vh_-_2rem)] flex-col overflow-hidden supports-[height:100dvh]:max-h-[calc(100dvh_-_2rem)] sm:max-w-xl">
        <DialogHeader className="shrink-0">
          <DialogTitle className="flex items-center gap-2 text-base">
            <LayersIcon aria-hidden className="size-4 text-muted-foreground" />
            Repository groups
          </DialogTitle>
          <DialogDescription className="text-[11.5px] leading-relaxed">
            Ordered release groups persisted locally in{" "}
            <span className="font-mono text-[11px]">settings.json</span> and
            shared with CLI (<span className="font-mono text-[11px]">--group</span>)
            and MCP (<span className="font-mono text-[11px]">observatory_list_groups</span>).
          </DialogDescription>
        </DialogHeader>

        {!root ? (
          <Alert>
            <AlertCircleIcon />
            <AlertDescription>
              Select a workspace root folder before creating repository groups.
            </AlertDescription>
          </Alert>
        ) : (
          <div className="scroll-thin min-h-0 flex-1 overflow-y-auto pr-0.5">
            <div className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center gap-1.5">
              {rootGroups.map((group) => {
                const selected =
                  mode.kind === "existing" && mode.id === group.id;
                return (
                  <button
                    key={group.id}
                    type="button"
                    onClick={() => selectGroupForEdit(group)}
                    className={cn(
                      "inline-flex h-7 items-center gap-1.5 rounded-md border px-2 text-[11px] transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring/50",
                      selected
                        ? "border-foreground/30 bg-accent text-foreground"
                        : "border-border/60 bg-transparent text-muted-foreground hover:bg-accent/50 hover:text-foreground",
                    )}
                  >
                    <span className="max-w-36 truncate font-medium">
                      {group.name}
                    </span>
                    <span className="font-mono text-[10px] opacity-70 tabular">
                      {group.repos.length}
                    </span>
                  </button>
                );
              })}
              <Button
                type="button"
                size="xs"
                variant={mode.kind === "new" ? "secondary" : "outline"}
                onClick={startNewGroup}
                disabled={saving || busy}
              >
                <PlusIcon data-icon="inline-start" />
                New group
              </Button>
            </div>

            <Separator />

            <div className="grid gap-3 sm:grid-cols-2">
              <div className="flex flex-col gap-1.5">
                <Label htmlFor={nameId} className="text-[11px]">
                  Name
                </Label>
                <Input
                  id={nameId}
                  value={draftName}
                  maxLength={MAX_GROUP_NAME_CHARS}
                  onChange={(event) => {
                    setDraftName(event.target.value);
                    setFeedback(null);
                  }}
                  placeholder="e.g. Release Alpha"
                  className="h-8 text-xs"
                  disabled={saving || busy}
                />
              </div>
              <div className="flex flex-col gap-1.5">
                <span className="text-[11px] font-medium">
                  MCP / CLI identifier
                </span>
                <div className="flex h-8 items-center justify-between gap-2 rounded-md border border-border/60 bg-muted/30 px-2.5">
                  <span className="truncate font-mono text-[11px] text-muted-foreground">
                    {resolvedId}
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleCopyId()}
                    title="Copy group ID"
                    className="inline-flex shrink-0 items-center gap-1 text-[10px] text-muted-foreground hover:text-foreground"
                  >
                    {copiedId ? (
                      <CheckIcon className="size-3 text-success" />
                    ) : (
                      <CopyIcon className="size-3" />
                    )}
                    {copiedId ? "Copied" : "Copy"}
                  </button>
                </div>
              </div>
            </div>

            <div className="flex flex-col gap-1.5">
              <Label htmlFor={noteId} className="text-[11px]">
                Note{" "}
                <span className="font-normal text-muted-foreground">
                  (optional, 1 line exposed read-only to MCP agents)
                </span>
              </Label>
              <Input
                id={noteId}
                value={draftNote}
                maxLength={MAX_GROUP_NOTE_CHARS}
                onChange={(event) => {
                  setDraftNote(event.target.value);
                  setFeedback(null);
                }}
                placeholder="e.g. Update shared-core first, then bump consumers"
                className="h-8 text-xs"
                disabled={saving || busy}
              />
            </div>

            <div className="flex flex-col gap-1.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[11px] font-medium">
                  Ordered repositories{" "}
                  <span className="font-mono text-[10px] font-normal text-muted-foreground tabular">
                    ({draftRepos.length}/{MAX_REPOS_PER_GROUP})
                  </span>
                </span>
                {membersWithSubmodules.length > 0 ? (
                  <Button
                    type="button"
                    size="xs"
                    variant="outline"
                    disabled={linkedLoading || saving || busy}
                    onClick={() => void handleIncludeLinkedSubmodules()}
                  >
                    {linkedLoading ? (
                      <Spinner data-icon="inline-start" />
                    ) : (
                      <PackageIcon data-icon="inline-start" />
                    )}
                    Include linked submodules
                  </Button>
                ) : null}
              </div>

              {draftRepos.length === 0 ? (
                <div className="rounded-md border border-dashed border-border/70 px-3 py-2.5 text-[11px] text-muted-foreground">
                  No repositories yet. Pick members below — put shared
                  submodules first to document your release order.
                </div>
              ) : (
                <ul className="max-h-40 divide-y divide-border/50 overflow-y-auto rounded-md border border-border/70">
                  {draftRepos.map((relativePath, index) => {
                    const matched = repoByRelativePath.get(relativePath);
                    return (
                      <li
                        key={relativePath}
                        className="flex items-center gap-2 px-2.5 py-1.5 text-[11.5px]"
                      >
                        <span className="w-4 shrink-0 font-mono text-[10px] text-muted-foreground/70 tabular">
                          {index + 1}.
                        </span>
                        <span className="min-w-0 flex-1 truncate font-mono text-[11px]">
                          {relativePath}
                        </span>
                        {matched ? (
                          <Badge
                            variant="outline"
                            className="h-4 max-w-28 truncate px-1.5 font-mono text-[9.5px] font-normal text-muted-foreground"
                          >
                            {matched.branch}
                          </Badge>
                        ) : (
                          <Badge
                            variant="outline"
                            className="h-4 border-warning/40 bg-warning/10 px-1.5 font-mono text-[9.5px] font-normal text-warning"
                          >
                            missing
                          </Badge>
                        )}
                        <div className="flex shrink-0 items-center gap-0.5">
                          <Button
                            type="button"
                            size="icon-xs"
                            variant="ghost"
                            aria-label={`Move ${relativePath} up`}
                            disabled={index === 0 || saving || busy}
                            onClick={() => moveRepo(index, -1)}
                          >
                            <ArrowUpIcon className="size-3" />
                          </Button>
                          <Button
                            type="button"
                            size="icon-xs"
                            variant="ghost"
                            aria-label={`Move ${relativePath} down`}
                            disabled={
                              index === draftRepos.length - 1 || saving || busy
                            }
                            onClick={() => moveRepo(index, 1)}
                          >
                            <ArrowDownIcon className="size-3" />
                          </Button>
                          <Button
                            type="button"
                            size="icon-xs"
                            variant="ghost"
                            aria-label={`Remove ${relativePath}`}
                            disabled={saving || busy}
                            onClick={() => removeRepo(relativePath)}
                          >
                            <XIcon className="size-3" />
                          </Button>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>

            <div className="flex flex-col gap-1.5">
              <div className="relative">
                <SearchIcon
                  aria-hidden
                  className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
                />
                <Input
                  value={repoSearch}
                  onChange={(event) => setRepoSearch(event.target.value)}
                  placeholder="Add repository from workspace…"
                  className="h-8 pl-8 text-xs"
                  disabled={saving || busy}
                />
              </div>
              <div className="max-h-36 overflow-y-auto rounded-md border border-border/60">
                {availableRepos.length === 0 ? (
                  <p className="px-3 py-2 text-[11px] text-muted-foreground">
                    {repositories.length === 0
                      ? "No Git repositories discovered in this workspace."
                      : "No matching repositories left to add."}
                  </p>
                ) : (
                  <ul className="divide-y divide-border/40">
                    {availableRepos.slice(0, 60).map(({ repo, relativePath }) => (
                      <li key={repo.id}>
                        <button
                          type="button"
                          onClick={() => addRepo(relativePath)}
                          disabled={saving || busy}
                          className="flex w-full items-center gap-2 px-2.5 py-1.5 text-left text-[11px] transition-colors hover:bg-accent/50"
                        >
                          <PlusIcon
                            aria-hidden
                            className="size-3 shrink-0 text-muted-foreground"
                          />
                          <span className="min-w-0 flex-1 truncate font-mono">
                            {relativePath}
                          </span>
                          <span className="max-w-24 shrink-0 truncate font-mono text-[10px] text-muted-foreground">
                            {repo.branch}
                          </span>
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            </div>

            {feedback ? (
              <p
                role={feedback.tone === "error" ? "alert" : "status"}
                className={cn(
                  "text-[11px]",
                  feedback.tone === "error" && "text-danger",
                  feedback.tone === "success" && "text-success",
                  feedback.tone === "info" && "text-muted-foreground",
                )}
              >
                {feedback.text}
              </p>
            ) : null}

            <div className="flex items-center justify-between gap-2 pt-1">
              <div className="flex items-center gap-1.5">
                {mode.kind === "existing" ? (
                  <>
                    <Button
                      type="button"
                      size="xs"
                      variant="outline"
                      onClick={() => {
                        onSelectActiveGroup(mode.id);
                        onOpenChange(false);
                      }}
                    >
                      Filter radar
                    </Button>
                    <Button
                      type="button"
                      size="xs"
                      variant="ghost"
                      className="text-danger hover:bg-danger/10 hover:text-danger"
                      disabled={saving || busy}
                      onClick={() => void handleDelete()}
                    >
                      <Trash2Icon data-icon="inline-start" />
                      Delete
                    </Button>
                  </>
                ) : null}
              </div>

              <div className="flex items-center gap-1.5">
                <Button
                  type="button"
                  size="xs"
                  variant="ghost"
                  onClick={() => onOpenChange(false)}
                >
                  Close
                </Button>
                <Button
                  type="button"
                  size="xs"
                  disabled={saving || busy || draftName.trim().length === 0}
                  onClick={() => void handleSave()}
                >
                  {saving ? (
                    <Spinner data-icon="inline-start" />
                  ) : (
                    <SaveIcon data-icon="inline-start" />
                  )}
                  {mode.kind === "new" ? "Create group" : "Save changes"}
                </Button>
              </div>
            </div>
            </div>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
