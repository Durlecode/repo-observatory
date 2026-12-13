import {
  Fragment,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import {
  AlertCircleIcon,
  CheckIcon,
  ClipboardCopyIcon,
  Code2Icon,
  FolderOpenIcon,
  LayersIcon,
  RadioIcon,
  SearchIcon,
  SquareTerminalIcon,
  StarIcon,
  ZapIcon,
} from "lucide-react";

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Spinner } from "@/components/ui/spinner";
import {
  contextualRepositoryPlaybooks,
  contextualWorkspacePlaybooks,
  effectivePlaybookTarget,
  groupAlignCustomPrompt,
  playbookPromptMarkdown,
  playbookTargetShortLabel,
  workspacePlaybookPromptMarkdown,
  type ActiveGroupPlaybookContext,
  type PlaybookDefinition,
} from "@/lib/agents";
import { copyText } from "@/lib/clipboard";
import { FILE_MANAGER_LABEL, formatShortcut, IS_MACOS } from "@/lib/platform";
import type {
  ActiveAgents,
  LaunchPlaybookRequest,
  NonGitFolder,
  PlaybookTarget,
  ProjectStack,
  RepoGroup,
  RepositorySummary,
} from "@/lib/contracts";
import { nestedRepositoryParent, repositoryRelativePath } from "@/lib/format";
import { repositoryMarkdownContext } from "@/lib/repository-context";
import { errorMessage } from "@/lib/tauri-api";
import { cn } from "@/lib/utils";

type UtilityKind = "copy" | "pin" | "editor" | "finder" | "terminal";

type GroupPaletteAction =
  | { action: "select"; groupId: string | null; label: string; meta?: string }
  | { action: "manage"; label: string; meta?: string };

type PaletteItem =
  | { kind: "repository"; repository: RepositorySummary; key: string }
  | { kind: "playbook"; playbook: PlaybookDefinition; key: string }
  | { kind: "workspace"; playbook: PlaybookDefinition; key: string }
  | { kind: "remote"; label: string; meta: string; key: string }
  | { kind: "group"; group: GroupPaletteAction; key: string }
  | { kind: "utility"; utility: UtilityKind; label: string; key: string };

type Feedback = {
  tone: "success" | "error" | "info";
  text: string;
};

const UTILITIES: readonly { kind: UtilityKind; label: string }[] = [
  { kind: "copy", label: "Copy Markdown context" },
  { kind: "pin", label: "Pin repository" },
  { kind: "editor", label: "Open in Editor" },
  { kind: "finder", label: `Open in ${FILE_MANAGER_LABEL}` },
  { kind: "terminal", label: "Open in Terminal" },
];

const UTILITY_ICON: Record<UtilityKind, typeof ZapIcon> = {
  copy: ClipboardCopyIcon,
  pin: StarIcon,
  editor: Code2Icon,
  finder: FolderOpenIcon,
  terminal: SquareTerminalIcon,
};

/** Case- and accent-insensitive match shared by repository and action labels. */
function normalizeSearch(value: string): string {
  return value
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase();
}

function matchRepository(
  repository: RepositorySummary,
  root: string | null,
  normalizedNeedle: string,
): boolean {
  if (!normalizedNeedle) {
    return true;
  }
  const relative = repositoryRelativePath(root, repository.path, repository.name);
  return (
    normalizeSearch(repository.name).includes(normalizedNeedle) ||
    normalizeSearch(relative).includes(normalizedNeedle) ||
    normalizeSearch(repository.branch).includes(normalizedNeedle)
  );
}

function workspaceRootName(root: string): string {
  const normalized = root.length > 1 ? root.replace(/[/\\]+$/, "") : root;
  const slashIndex = Math.max(
    normalized.lastIndexOf("/"),
    normalized.lastIndexOf("\\"),
  );
  if (slashIndex === -1 || slashIndex === normalized.length - 1) {
    return normalized;
  }
  return normalized.slice(slashIndex + 1);
}

export function CommandPalette({
  open,
  onOpenChange,
  root,
  repositories,
  scopedRepositories,
  nonGitFolders,
  groups,
  activeGroupId,
  activeGroupContext,
  initialRepositoryId,
  selectedRepoId,
  selectedRepoStack,
  pinnedRepos,
  agents,
  agentsError,
  remoteEventsCount = 0,
  onSelectRepository,
  onSelectGroup,
  onOpenGroupManager,
  onOpenRemoteChanges,
  onTogglePin,
  onOpenFinder,
  onOpenTerminal,
  onOpenEditor,
  editorLabel,
  playbookTarget,
  onLaunchPlaybook,
  onCloseAutoFocus,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  root: string | null;
  repositories: readonly RepositorySummary[];
  scopedRepositories?: readonly RepositorySummary[];
  nonGitFolders: readonly NonGitFolder[];
  groups: readonly RepoGroup[];
  activeGroupId: string | null;
  activeGroupContext: ActiveGroupPlaybookContext | null;
  initialRepositoryId: string | null;
  selectedRepoId?: string | null;
  selectedRepoStack?: ProjectStack;
  pinnedRepos: readonly string[];
  agents: ActiveAgents | null;
  agentsError: string | null;
  remoteEventsCount?: number;
  onSelectRepository: (id: string) => void;
  onSelectGroup: (id: string | null) => void;
  onOpenGroupManager: (groupId?: string | null) => void;
  onOpenRemoteChanges?: () => void;
  onTogglePin: (id: string) => Promise<boolean>;
  onOpenFinder: (path: string) => void;
  onOpenTerminal: (path: string) => Promise<boolean> | void;
  onOpenEditor: (path: string) => void;
  editorLabel: string;
  playbookTarget: PlaybookTarget;
  onLaunchPlaybook: (request: LaunchPlaybookRequest) => Promise<void>;
  onCloseAutoFocus?: (event: Event) => void;
}) {
  const [query, setQuery] = useState("");
  const [targetId, setTargetId] = useState<string | null>(null);
  const [activeIndex, setActiveIndex] = useState(0);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<Feedback | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const wasOpenRef = useRef(false);
  const openingRef = useRef(0);
  const busyRef = useRef<string | null>(null);
  const itemRefs = useRef(new Map<string, HTMLButtonElement>());

  const repositoryById = useMemo(() => {
    const map = new Map<string, RepositorySummary>();
    for (const repository of repositories) {
      map.set(repository.id, repository);
    }
    return map;
  }, [repositories]);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      const nextTarget =
        (initialRepositoryId && repositoryById.has(initialRepositoryId)
          ? initialRepositoryId
          : null) ?? repositories[0]?.id ?? null;
      openingRef.current += 1;
      setQuery("");
      setTargetId(nextTarget);
      setActiveIndex(0);
      // A launch can outlive the dialog. Keep its busy state across close/reopen;
      // only its matching opening may publish feedback or unlock the next action.
      setFeedback(null);
      window.requestAnimationFrame(() => inputRef.current?.focus());
    }
    wasOpenRef.current = open;
  }, [initialRepositoryId, open, repositories, repositoryById]);

  const target = targetId ? (repositoryById.get(targetId) ?? null) : null;
  const targetStack =
    target && selectedRepoId && target.id === selectedRepoId
      ? selectedRepoStack
      : undefined;
  const pinned = target ? pinnedRepos.includes(target.id) : false;
  const resolvedTarget = effectivePlaybookTarget(
    playbookTarget,
    agents?.ternAvailable,
  );
  const effectiveTarget = resolvedTarget.target;

  const items = useMemo<PaletteItem[]>(() => {
    const needle = normalizeSearch(query.trim());
    const includeAllPlaybooks = needle !== "";
    const repoItems: PaletteItem[] = repositories
      .filter((repository) => matchRepository(repository, root, needle))
      .map((repository) => ({
        kind: "repository",
        repository,
        key: `repo:${repository.id}`,
      }));

    // A non-empty query that names repositories must not offer actions for an
    // older target. Actions stay available for an empty query or when no
    // repository matches, so the operator can still act on the current target.
    if (needle !== "" && repoItems.length > 0) {
      return repoItems;
    }

    const playbooks = contextualRepositoryPlaybooks(target, includeAllPlaybooks);
    const playbookItems: PaletteItem[] = target
      ? playbooks
          .filter(
            (playbook) =>
              !needle ||
              normalizeSearch(playbook.label).includes(needle) ||
              normalizeSearch(playbook.description).includes(needle) ||
              playbook.id.includes(needle),
          )
          .map((playbook) => ({
            kind: "playbook",
            playbook,
            key: `playbook:${playbook.id}`,
          }))
      : [];

    const workspacePlaybooks = contextualWorkspacePlaybooks(
      nonGitFolders.length,
      includeAllPlaybooks,
    );
    const workspaceItems: PaletteItem[] = root
      ? workspacePlaybooks
          .map((playbook) =>
            playbook.id === "align_workspace" && activeGroupContext
              ? {
                  ...playbook,
                  label: `Align group: ${activeGroupContext.name}`,
                  description: `Review alignment and submodule signals for group "${activeGroupContext.name}" (${activeGroupContext.configuredRepos.length} repos).`,
                }
              : playbook,
          )
          .filter(
            (playbook) =>
              !needle ||
              normalizeSearch(playbook.label).includes(needle) ||
              normalizeSearch(playbook.description).includes(needle) ||
              playbook.id.includes(needle),
          )
          .map((playbook) => ({
            kind: "workspace",
            playbook,
            key: `workspace:${playbook.id}`,
          }))
      : [];

    const remoteItems: PaletteItem[] = [];
    if (root && remoteEventsCount > 0 && onOpenRemoteChanges) {
      const label = "View remote transitions…";
      if (
        !needle ||
        normalizeSearch(label).includes(needle) ||
        "remote".includes(needle) ||
        "changes".includes(needle) ||
        "events".includes(needle)
      ) {
        remoteItems.push({
          kind: "remote",
          label,
          meta: `${remoteEventsCount} events`,
          key: "remote:changes",
        });
      }
    }

    const groupItems: PaletteItem[] = [];
    if (root) {
      if (activeGroupId !== null) {
        const label = "Show all repositories";
        if (!needle || normalizeSearch(label).includes(needle) || "group".includes(needle)) {
          groupItems.push({
            kind: "group",
            group: { action: "select", groupId: null, label },
            key: "group:all",
          });
        }
      }
      for (const group of groups) {
        const label =
          group.id === activeGroupId
            ? `Group: ${group.name} (active)`
            : `Switch to group: ${group.name}`;
        if (
          needle &&
          !normalizeSearch(label).includes(needle) &&
          !normalizeSearch(group.id).includes(needle) &&
          !(group.note && normalizeSearch(group.note).includes(needle))
        ) {
          continue;
        }
        groupItems.push({
          kind: "group",
          group: {
            action: "select",
            groupId: group.id,
            label,
            meta: `${group.repos.length} · ${group.id}`,
          },
          key: `group:${group.id}`,
        });
      }
      const manageLabel =
        groups.length > 0
          ? "Manage repository groups…"
          : "Create repository group…";
      if (
        !needle ||
        normalizeSearch(manageLabel).includes(needle) ||
        "group".includes(needle)
      ) {
        groupItems.push({
          kind: "group",
          group: { action: "manage", label: manageLabel },
          key: "group:manage",
        });
      }
    }

    const utilityItems: PaletteItem[] = [];
    if (target) {
      for (const utility of UTILITIES) {
        const label =
          utility.kind === "pin"
            ? pinned
              ? "Unpin repository"
              : "Pin repository"
            : utility.kind === "editor"
              ? `Open in ${editorLabel}`
              : utility.label;
        // Match the label actually displayed, with accents normalized.
        if (needle && !normalizeSearch(label).includes(needle)) {
          continue;
        }
        utilityItems.push({
          kind: "utility",
          utility: utility.kind,
          label,
          key: `utility:${utility.kind}`,
        });
      }
    }

    return [
      ...playbookItems,
      ...workspaceItems,
      ...remoteItems,
      ...groupItems,
      ...utilityItems,
      ...repoItems,
    ];
  }, [
    activeGroupContext,
    activeGroupId,
    editorLabel,
    groups,
    nonGitFolders.length,
    onOpenRemoteChanges,
    pinned,
    query,
    remoteEventsCount,
    repositories,
    root,
    target,
  ]);

  const activeItem = items[activeIndex] ?? null;

  useEffect(() => {
    setActiveIndex((current) => {
      if (items.length === 0) {
        return 0;
      }
      return Math.min(current, items.length - 1);
    });
  }, [items.length]);

  useEffect(() => {
    if (!open || !activeItem) {
      return;
    }
    itemRefs.current
      .get(activeItem.key)
      ?.scrollIntoView({ block: "nearest" });
  }, [activeItem, open]);

  const setItemRef = useCallback(
    (key: string, node: HTMLButtonElement | null) => {
      if (node) {
        itemRefs.current.set(key, node);
      } else {
        itemRefs.current.delete(key);
      }
    },
    [],
  );

  const closePalette = useCallback(() => {
    onOpenChange(false);
  }, [onOpenChange]);

  const runPlaybook = useCallback(
    async (playbook: PlaybookDefinition) => {
      // Same synchronous guard for mouse and Enter: state updates are too late
      // to stop a held key or a rapid double activation.
      if (busyRef.current !== null) {
        return;
      }
      const isWorkspace = playbook.scope === "workspace";
      if (isWorkspace ? !root : !target) {
        return;
      }
      const opening = openingRef.current;
      const key = `${isWorkspace ? "workspace" : "playbook"}:${playbook.id}`;
      busyRef.current = key;
      setBusyKey(key);
      setFeedback(null);
      try {
        const isGroupAlign =
          isWorkspace &&
          playbook.id === "align_workspace" &&
          activeGroupContext !== null;
        const promptText = isWorkspace
          ? workspacePlaybookPromptMarkdown(playbook, {
              root: root!,
              repositories: isGroupAlign
                ? (scopedRepositories ?? repositories)
                : repositories,
              nonGitFolders,
              agents,
              group: isGroupAlign ? activeGroupContext : null,
            })
          : playbookPromptMarkdown(playbook, target!, targetStack);
        const targetPath = isWorkspace ? root! : target!.path;
        const targetLabel = isWorkspace
          ? workspaceRootName(root!)
          : target!.name;

        if (effectiveTarget === "clipboard") {
          const copied = await copyText(promptText);
          if (openingRef.current === opening) {
            setFeedback(
              copied
                ? {
                    tone: "success",
                    text: resolvedTarget.fellBackToClipboard
                      ? `Prompt "${playbook.label}" copied to clipboard (Tern unavailable).`
                      : `Prompt "${playbook.label}" copied to clipboard (no diff or secrets).`,
                  }
                : {
                    tone: "error",
                    text: "Copy failed in this context.",
                  },
            );
          }
          return;
        }
        if (effectiveTarget === "terminal") {
          const copied = await copyText(promptText);
          const opened = await onOpenTerminal(targetPath);
          if (openingRef.current === opening) {
            setFeedback(
              opened === false
                ? {
                    tone: "error",
                    text: copied
                      ? "Could not open Terminal; prompt copied to clipboard."
                      : "Could not open Terminal.",
                  }
                : {
                    tone: "success",
                    text: copied
                      ? `Terminal opened in ${targetLabel}; prompt copied to clipboard.`
                      : `Terminal opened in ${targetLabel} (clipboard copy unavailable).`,
                  },
            );
          }
          return;
        }
        await onLaunchPlaybook({
          repositoryId: isWorkspace ? null : target!.id,
          playbook: playbook.id,
          harness: "omp",
          ...(isGroupAlign && activeGroupContext
            ? { customPrompt: groupAlignCustomPrompt(activeGroupContext) }
            : {}),
        });
        if (openingRef.current === opening) {
          setFeedback({
            tone: "success",
            text: `Request "${playbook.label}" sent to omp.`,
          });
        }
      } catch (error) {
        if (openingRef.current === opening) {
          setFeedback({
            tone: "error",
            text: `Launch failed: ${errorMessage(error)}`,
          });
        }
      } finally {
        busyRef.current = null;
        setBusyKey(null);
      }
    },
    [
      activeGroupContext,
      agents,
      effectiveTarget,
      nonGitFolders,
      onLaunchPlaybook,
      onOpenTerminal,
      repositories,
      resolvedTarget.fellBackToClipboard,
      root,
      scopedRepositories,
      target,
      targetStack,
    ],
  );

  const runUtility = useCallback(
    async (utility: UtilityKind) => {
      if (!target || busyRef.current !== null) {
        return;
      }
      switch (utility) {
        case "copy": {
          const copied = await copyText(
            repositoryMarkdownContext(target, targetStack),
          );
          setFeedback(
            copied
              ? {
                  tone: "success",
                  text: "Local Markdown context copied (no diff or secrets).",
                }
              : {
                  tone: "error",
                  text: "Copy failed in this context.",
                },
          );
          return;
        }
        case "pin": {
          const opening = openingRef.current;
          busyRef.current = "utility:pin";
          setBusyKey("utility:pin");
          let changed = false;
          try {
            changed = await onTogglePin(target.id);
          } finally {
            busyRef.current = null;
            setBusyKey(null);
          }
          if (openingRef.current !== opening) {
            return;
          }
          if (changed) {
            setFeedback({
              tone: "success",
              text: pinned ? "Repository unpinned." : "Repository pinned.",
            });
          } else {
            setFeedback({
              tone: "error",
              text: "Pin change not saved. Check settings and the 100-repo limit.",
            });
          }
          return;
        }
        case "editor":
          onOpenEditor(target.path);
          closePalette();
          return;
        case "finder":
          onOpenFinder(target.path);
          closePalette();
          return;
        case "terminal":
          onOpenTerminal(target.path);
          closePalette();
          return;
      }
    },
    [
      closePalette,
      onOpenEditor,
      onOpenFinder,
      onOpenTerminal,
      onTogglePin,
      pinned,
      target,
      targetStack,
    ],
  );

  const activate = useCallback(
    (item: PaletteItem | null) => {
      if (!item) {
        return;
      }
      if (item.kind === "repository") {
        onSelectRepository(item.repository.id);
        closePalette();
        return;
      }
      if (item.kind === "playbook" || item.kind === "workspace") {
        void runPlaybook(item.playbook);
        return;
      }
      if (item.kind === "remote") {
        closePalette();
        onOpenRemoteChanges?.();
        return;
      }
      if (item.kind === "group") {
        if (item.group.action === "select") {
          onSelectGroup(item.group.groupId);
        } else {
          onOpenGroupManager(activeGroupId);
        }
        closePalette();
        return;
      }
      void runUtility(item.utility);
    },
    [
      activeGroupId,
      closePalette,
      onOpenGroupManager,
      onOpenRemoteChanges,
      onSelectGroup,
      onSelectRepository,
      runPlaybook,
      runUtility,
    ],
  );

  const handleKeyDown = useCallback(
    (event: KeyboardEvent<HTMLInputElement>) => {
      // Never intercept an IME composition or a modified key that belongs to
      // text editing (selection, word jumps, etc.).
      if (event.nativeEvent.isComposing) {
        return;
      }
      const commandModifier = event.metaKey || event.ctrlKey;
      if (commandModifier && event.key === "Enter") {
        if (activeItem?.kind === "repository") {
          event.preventDefault();
          setTargetId(activeItem.repository.id);
          setActiveIndex(0);
          setFeedback({
            tone: "info",
            text: `Target: ${activeItem.repository.name}.`,
          });
        }
        return;
      }
      if (commandModifier || event.altKey || event.shiftKey) {
        return;
      }
      if (event.key === "ArrowDown") {
        event.preventDefault();
        if (items.length > 0) {
          setActiveIndex((current) => (current + 1) % items.length);
        }
        return;
      }
      if (event.key === "ArrowUp") {
        event.preventDefault();
        if (items.length > 0) {
          setActiveIndex((current) =>
            current <= 0 ? items.length - 1 : current - 1,
          );
        }
        return;
      }
      if (event.key === "Enter") {
        event.preventDefault();
        activate(activeItem);
      }
    },
    [activate, activeItem, items.length],
  );

  const repoSessionCount =
    agents?.sessions.filter((session) =>
      repositoryById.has(session.repositoryId),
    ).length ?? 0;
  const unversionedSessionCount = agents?.unversionedSessions.length ?? 0;
  const totalAgentCount = repoSessionCount + unversionedSessionCount;
  const agentStatusLabel = agents
    ? agents.ternAvailable
      ? "Tern active"
      : totalAgentCount > 0
        ? "Local agents"
        : IS_MACOS
          ? "Tern unavailable"
          : "Local scan ready"
    : agentsError
      ? "Agents: error"
      : "Agents: unknown";
  const targetBadge = playbookTargetShortLabel(effectiveTarget);
  const visiblePlaybookCount = items.filter(
    (item) => item.kind === "playbook" || item.kind === "workspace",
  ).length;
  const activeItemKey = activeItem ? `command-item-${activeItem.key}` : undefined;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        showCloseButton={false}
        className="top-[14%] max-h-[72vh] w-full translate-y-0 grid-rows-[auto_minmax(0,1fr)] gap-0 overflow-hidden p-0 sm:max-w-xl"
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          inputRef.current?.focus();
        }}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        <DialogHeader className="border-b border-border/60 px-4 py-3 text-left">
          <div className="flex items-center gap-2">
            <ZapIcon aria-hidden className="size-3.5 text-agent" />
            <DialogTitle className="text-[12px] font-medium tracking-[0.12em] text-muted-foreground uppercase">
              Command palette
            </DialogTitle>
            <span
              className="ml-auto flex items-center gap-1.5 font-mono text-[10px] text-muted-foreground"
              title={agentsError ?? undefined}
            >
              <span
                aria-hidden
                className={cn(
                  "size-1.5 rounded-full",
                  agents?.ternAvailable || totalAgentCount > 0
                    ? "bg-agent"
                    : agents
                      ? "bg-muted-foreground/50"
                      : "bg-muted-foreground/30",
                )}
              />
              {agentStatusLabel}
              {totalAgentCount > 0
                ? ` · ${totalAgentCount} agent${totalAgentCount > 1 ? "s" : ""}`
                : ""}
            </span>
          </div>
          <DialogDescription className="sr-only">
            Search for a repository, then run a playbook or a local action.
          </DialogDescription>
          <div className="relative mt-1">
            <SearchIcon
              aria-hidden
              className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground"
            />
            <Input
              ref={inputRef}
              value={query}
              onChange={(event) => {
                setQuery(event.target.value);
                setActiveIndex(0);
              }}
              onKeyDown={handleKeyDown}
              role="combobox"
              aria-expanded="true"
              aria-controls="command-palette-results"
              aria-activedescendant={activeItemKey}
              aria-autocomplete="list"
              placeholder="Search commands or repositories…"
              autoComplete="off"
              spellCheck={false}
              className="h-8 pl-7 text-[12px]"
            />
          </div>
        </DialogHeader>

        <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
          {target ? (
            <div className="flex shrink-0 items-center gap-2 border-b border-border/50 bg-muted/20 px-4 py-2">
              <span className="font-mono text-[9px] tracking-[0.12em] text-muted-foreground uppercase">
                Target
              </span>
              <span
                className="min-w-0 truncate text-[12px] font-medium"
                title={target.path}
              >
                {target.name}
              </span>
              {(() => {
                const nested = nestedRepositoryParent(root, target.path);
                return nested ? (
                  <span
                    className="max-w-36 min-w-0 shrink truncate font-mono text-[10px] text-muted-foreground/75"
                    title={nested.relativePath}
                  >
                    {nested.compact}
                  </span>
                ) : null;
              })()}
              <span
                className="min-w-0 truncate font-mono text-[10px] text-muted-foreground"
                title={target.branch}
              >
                {target.branch || "no branch"}
              </span>
              {pinned ? (
                <StarIcon
                  aria-label="Pinned repository"
                  className="size-3 shrink-0 fill-current text-warning"
                />
              ) : null}
            </div>
          ) : null}

          <div
            id="command-palette-results"
            role="listbox"
            aria-label="Commands and repositories"
            className="scroll-thin min-h-0 flex-1 overflow-y-auto py-1"
          >
            {items.length === 0 ? (
              <p className="px-4 py-8 text-center text-[11.5px] text-muted-foreground">
                No repositories or commands match.
              </p>
            ) : null}
            {items.map((item, index) => {
              const active = index === activeIndex;
              const itemId = `command-item-${item.key}`;
              const showSectionHeader =
                index === 0 || items[index - 1]?.kind !== item.kind;
              const sectionLabel =
                item.kind === "playbook"
                  ? "Playbooks"
                  : item.kind === "workspace"
                    ? activeGroupContext
                      ? "Group & Workspace"
                      : "Workspace"
                    : item.kind === "remote"
                      ? "Remote"
                      : item.kind === "group"
                        ? "Groups"
                        : item.kind === "utility"
                          ? "Actions"
                          : "Repositories";
              const sectionHeader = showSectionHeader ? (
                <div
                  role="presentation"
                  className={cn(
                    "px-4 pt-2 pb-1 font-mono text-[9px] tracking-[0.12em] text-muted-foreground/80 uppercase",
                    index > 0 && "mt-1 border-t border-border/40",
                  )}
                >
                  {sectionLabel}
                </div>
              ) : null;

              if (item.kind === "repository") {
                const repositoryPinned = pinnedRepos.includes(item.repository.id);
                const nested = nestedRepositoryParent(root, item.repository.path);
                const branch = item.repository.branch.startsWith("agent/")
                  ? item.repository.branch.slice("agent/".length)
                  : item.repository.branch;
                return (
                  <Fragment key={item.key}>
                    {sectionHeader}
                    <button
                      id={itemId}
                      ref={(node) => setItemRef(item.key, node)}
                      type="button"
                      role="option"
                      aria-selected={active}
                      tabIndex={-1}
                      onMouseEnter={() => setActiveIndex(index)}
                      onClick={() => activate(item)}
                      className={cn(
                        "flex w-full min-w-0 items-center gap-2 px-4 py-1.5 text-left outline-none",
                        active ? "bg-accent/80" : "hover:bg-accent/40",
                      )}
                    >
                      <span
                        className="flex min-w-0 flex-1 items-baseline gap-1.5"
                        title={nested?.relativePath ?? item.repository.path}
                      >
                        <span className="truncate text-[12px]">
                          {item.repository.name}
                        </span>
                        {nested ? (
                          <span className="max-w-36 shrink truncate font-mono text-[10px] text-muted-foreground/75">
                            {nested.compact}
                          </span>
                        ) : null}
                      </span>
                      {repositoryPinned ? (
                        <StarIcon
                          aria-hidden
                          className="size-2.5 shrink-0 fill-current text-warning/80"
                        />
                      ) : null}
                      <span
                        className="max-w-40 min-w-0 shrink-0 truncate font-mono text-[10px] text-muted-foreground"
                        title={item.repository.branch}
                      >
                        {branch || "no branch"}
                      </span>
                    </button>
                  </Fragment>
                );
              }

              if (item.kind === "group") {
                return (
                  <Fragment key={item.key}>
                    {sectionHeader}
                    <button
                      id={itemId}
                      ref={(node) => setItemRef(item.key, node)}
                      type="button"
                      role="option"
                      aria-selected={active}
                      tabIndex={-1}
                      onMouseEnter={() => setActiveIndex(index)}
                      onClick={() => activate(item)}
                      className={cn(
                        "flex w-full min-w-0 items-center gap-2 px-4 py-1.5 text-left outline-none",
                        active ? "bg-accent/80" : "hover:bg-accent/40",
                      )}
                    >
                      <LayersIcon
                        aria-hidden
                        className="size-3.5 shrink-0 text-muted-foreground"
                      />
                      <span className="min-w-0 flex-1 truncate text-[12px]">
                        {item.group.label}
                      </span>
                      {item.group.meta ? (
                        <span className="shrink-0 font-mono text-[10px] text-muted-foreground tabular">
                          {item.group.meta}
                        </span>
                      ) : null}
                    </button>
                  </Fragment>
                );
              }

              if (item.kind === "remote") {
                return (
                  <Fragment key={item.key}>
                    {sectionHeader}
                    <button
                      id={itemId}
                      ref={(node) => setItemRef(item.key, node)}
                      type="button"
                      role="option"
                      aria-selected={active}
                      tabIndex={-1}
                      onMouseEnter={() => setActiveIndex(index)}
                      onClick={() => activate(item)}
                      className={cn(
                        "flex w-full min-w-0 items-center gap-2 px-4 py-1.5 text-left outline-none",
                        active ? "bg-accent/80" : "hover:bg-accent/40",
                      )}
                    >
                      <RadioIcon
                        aria-hidden
                        className="size-3.5 shrink-0 text-muted-foreground"
                      />
                      <span className="min-w-0 flex-1 truncate text-[12px]">
                        {item.label}
                      </span>
                      <span className="shrink-0 font-mono text-[10px] text-muted-foreground tabular">
                        {item.meta}
                      </span>
                    </button>
                  </Fragment>
                );
              }

              if (item.kind === "playbook" || item.kind === "workspace") {
                return (
                  <Fragment key={item.key}>
                    {sectionHeader}
                    <button
                      id={itemId}
                      ref={(node) => setItemRef(item.key, node)}
                      type="button"
                      role="option"
                      aria-selected={active}
                      tabIndex={-1}
                      disabled={busyKey !== null}
                      onMouseEnter={() => setActiveIndex(index)}
                      onClick={() => activate(item)}
                      className={cn(
                        "flex w-full min-w-0 items-start gap-2 px-4 py-1.5 text-left outline-none disabled:opacity-60",
                        active ? "bg-accent/80" : "hover:bg-accent/40",
                      )}
                    >
                      <span
                        className={cn(
                          "mt-0.5 flex h-4 shrink-0 items-center justify-center rounded border px-1 font-mono text-[8.5px] leading-none",
                          resolvedTarget.fellBackToClipboard
                            ? "border-border/70 bg-muted/40 text-muted-foreground"
                            : "border-agent/30 bg-agent/10 text-agent",
                        )}
                      >
                        {targetBadge}
                      </span>
                      <span className="min-w-0 flex-1">
                        <span className="flex items-center gap-2">
                          <span className="truncate text-[12px]">{item.playbook.label}</span>
                          {busyKey === item.key ? (
                            <Spinner className="size-2.5 shrink-0" />
                          ) : null}
                        </span>
                        <span className="block truncate text-[10px] text-muted-foreground">
                          {item.playbook.description}
                        </span>
                      </span>
                    </button>
                  </Fragment>
                );
              }

              const Icon = UTILITY_ICON[item.utility];
              return (
                <Fragment key={item.key}>
                  {sectionHeader}
                  <button
                    id={itemId}
                    ref={(node) => setItemRef(item.key, node)}
                    type="button"
                    role="option"
                    aria-selected={active}
                    tabIndex={-1}
                    disabled={busyKey !== null}
                    onMouseEnter={() => setActiveIndex(index)}
                    onClick={() => activate(item)}
                    className={cn(
                      "flex w-full min-w-0 items-center gap-2 px-4 py-1.5 text-left text-[11.5px] outline-none disabled:opacity-60",
                      active ? "bg-accent/80" : "hover:bg-accent/40",
                    )}
                  >
                    <Icon aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
                    <span className="min-w-0 flex-1 truncate">{item.label}</span>
                    {busyKey === item.key ? (
                      <Spinner className="size-2.5 shrink-0" />
                    ) : null}
                  </button>
                </Fragment>
              );
            })}
          </div>

          {feedback ? (
            <div
              role={feedback.tone === "error" ? "alert" : "status"}
              className={cn(
                "flex shrink-0 items-start gap-1.5 border-t border-border/60 px-4 py-1.5 text-[10.5px] leading-relaxed",
                feedback.tone === "error"
                  ? "bg-danger/5 text-danger"
                  : feedback.tone === "success"
                    ? "bg-success/5 text-success"
                    : "text-muted-foreground",
              )}
            >
              {feedback.tone === "error" ? (
                <AlertCircleIcon aria-hidden className="mt-0.5 size-3 shrink-0" />
              ) : feedback.tone === "success" ? (
                <CheckIcon aria-hidden className="mt-0.5 size-3 shrink-0" />
              ) : null}
              <p className="min-w-0">{feedback.text}</p>
            </div>
          ) : null}

          <div className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-t border-border/60 px-4 py-1.5 font-mono text-[9.5px] text-muted-foreground">
            <span>↑↓ navigate</span>
            <span>Enter open / run</span>
            <span>{formatShortcut("↵")} target repository</span>
            <span>Esc close</span>
            <span className="ml-auto">
              {resolvedTarget.fellBackToClipboard
                ? IS_MACOS
                  ? `Tern unavailable · copying prompt to clipboard`
                  : `Copying prompt to clipboard · change in Settings (${formatShortcut(",")})`
                : visiblePlaybookCount > 0
                  ? `${visiblePlaybookCount} contextual playbook${visiblePlaybookCount > 1 ? "s" : ""} · search to see all`
                  : root
                    ? "Type to filter repositories or commands"
                    : "Select a workspace root"}
            </span>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
