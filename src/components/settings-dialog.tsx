import { useEffect, useId, useMemo, useState } from "react";
import {
  AlertCircleIcon,
  Code2Icon,
  FolderOpenIcon,
  LayersIcon,
  MonitorIcon,
  MoonIcon,
  PlusIcon,
  SaveIcon,
  StarIcon,
  SunIcon,
  Trash2Icon,
  ZapIcon,
} from "lucide-react";

import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { Spinner } from "@/components/ui/spinner";
import { Switch } from "@/components/ui/switch";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import {
  ACTIVITY_THRESHOLD_OPTIONS,
  type ActivityThreshold,
} from "@/lib/activity";
import { PLAYBOOK_TARGET_OPTIONS } from "@/lib/agents";
import {
  EDITOR_SCAN_DESCRIPTION,
  formatShortcut,
  IS_MACOS,
  PLATFORM_LABEL,
  TRAY_SETTING_LABEL,
} from "@/lib/platform";
import type {
  EditorPreference,
  InstalledEditor,
  NonGitFolder,
  PlaybookTarget,
  Settings,
  SettingsPatch,
  Theme,
  UnversionedAgentSession,
} from "@/lib/contracts";
import { pluralize } from "@/lib/format";

const THEME_OPTIONS: readonly {
  value: Theme;
  label: string;
  icon: typeof MonitorIcon;
}[] = [
  { value: "system", label: "System", icon: MonitorIcon },
  { value: "light", label: "Light", icon: SunIcon },
  { value: "dark", label: "Dark", icon: MoonIcon },
];

function isActivityThreshold(value: string): value is ActivityThreshold {
  return ACTIVITY_THRESHOLD_OPTIONS.some((option) => option.value === value);
}

const EDITOR_OPTIONS: readonly {
  value: Exclude<EditorPreference, "auto">;
  label: string;
}[] = [
  { value: "antigravity", label: "Antigravity" },
  { value: "cursor", label: "Cursor" },
  { value: "zed", label: "Zed" },
  { value: "vscode", label: "Visual Studio Code" },
  { value: "intellij", label: "IntelliJ IDEA" },
];

function isEditorPreference(value: string): value is EditorPreference {
  return (
    value === "auto" ||
    EDITOR_OPTIONS.some((option) => option.value === value)
  );
}

function isTheme(value: string): value is Theme {
  return THEME_OPTIONS.some((option) => option.value === value);
}

function isPlaybookTarget(value: string): value is PlaybookTarget {
  return PLAYBOOK_TARGET_OPTIONS.some((option) => option.value === value);
}

/** One folder per line, trimmed, empty lines ignored; Unicode is preserved. */
function parseExcludedFolders(draft: string): string[] {
  return draft
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
}

export function SettingsDialog({
  open,
  onOpenChange,
  settings,
  availableEditors,
  nonGitFolders,
  unversionedSessionsByPath,
  loading,
  error,
  busy,
  onUpdate,
  onExcludeFolder,
  onChooseRoot,
  onClearRoot,
  groupsCount = 0,
  onOpenGroupManager,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  settings: Settings | null;
  availableEditors: readonly InstalledEditor[];
  nonGitFolders: readonly NonGitFolder[];
  unversionedSessionsByPath: ReadonlyMap<string, UnversionedAgentSession[]>;
  loading: boolean;
  error: string | null;
  busy: boolean;
  onUpdate: (patch: SettingsPatch) => Promise<boolean>;
  onExcludeFolder: (folderName: string) => Promise<boolean>;
  onChooseRoot: () => Promise<boolean>;
  onClearRoot: () => Promise<boolean>;
  groupsCount?: number;
  onOpenGroupManager?: () => void;
}) {
  const trayId = useId();
  const watcherId = useId();
  const agentsId = useId();
  const exclusionsId = useId();
  const autoDetectedEditor = useMemo(
    () => availableEditors.find((editor) => editor.installed) ?? null,
    [availableEditors],
  );
  const installedById = useMemo(() => {
    const map = new Map<string, boolean>();
    for (const editor of availableEditors) {
      map.set(editor.id, editor.installed);
    }
    return map;
  }, [availableEditors]);
  const savedExclusions = settings?.excludedFolders ?? [];
  const savedExclusionsKey = savedExclusions.join("\n");
  const [excludedDraft, setExcludedDraft] = useState(savedExclusionsKey);
  const [excludedDirty, setExcludedDirty] = useState(false);
  const [excludedSaving, setExcludedSaving] = useState(false);
  const [excludedSaved, setExcludedSaved] = useState(false);
  const [excludedError, setExcludedError] = useState(false);

  useEffect(() => {
    if (!excludedDirty && !excludedSaving) {
      setExcludedDraft(savedExclusionsKey);
    }
  }, [excludedDirty, excludedSaving, savedExclusionsKey]);

  const excludedFolders = useMemo(
    () => parseExcludedFolders(excludedDraft),
    [excludedDraft],
  );
  const exclusionsChanged =
    excludedFolders.length !== savedExclusions.length ||
    excludedFolders.some(
      (folder, index) => folder !== savedExclusions[index],
    );

  const saveExclusions = async () => {
    setExcludedSaving(true);
    setExcludedSaved(false);
    setExcludedError(false);
    let saved = false;
    try {
      saved = await onUpdate({ excludedFolders });
    } catch {
      saved = false;
    } finally {
      setExcludedSaving(false);
    }
    if (saved) {
      setExcludedDirty(false);
      setExcludedSaved(true);
    } else {
      setExcludedError(true);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[calc(100vh_-_2rem)] overflow-y-auto supports-[height:100dvh]:max-h-[calc(100dvh_-_2rem)] sm:max-w-md">
        <DialogHeader>
          <DialogTitle className="text-base">Settings</DialogTitle>
          <DialogDescription className="text-[11.5px] leading-relaxed">
            Native preferences persisted locally on this machine. No data is
            sent over the network.
          </DialogDescription>
        </DialogHeader>

        {error ? (
          <Alert variant="destructive">
            <AlertCircleIcon />
            <AlertTitle>Settings unavailable</AlertTitle>
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        ) : null}

        {!settings && loading ? (
          <div className="flex flex-col gap-3" role="status">
            <Skeleton className="h-4 w-32" />
            <Skeleton className="h-8 w-full" />
            <Skeleton className="h-4 w-40" />
            <Skeleton className="h-8 w-full" />
          </div>
        ) : null}

        {settings ? (
          <div className="flex flex-col gap-5">
            <section className="flex flex-col gap-2">
              <span className="text-[11px] font-medium tracking-[0.08em] text-muted-foreground uppercase">
                Appearance
              </span>
              <ToggleGroup
                type="single"
                value={settings.theme}
                onValueChange={(value) => {
                  if (isTheme(value)) {
                    void onUpdate({ theme: value });
                  }
                }}
                variant="outline"
                size="sm"
                className="grid w-full grid-cols-3"
                disabled={busy}
              >
                {THEME_OPTIONS.map((option) => {
                  const Icon = option.icon;
                  return (
                    <ToggleGroupItem
                      key={option.value}
                      value={option.value}
                      className="gap-1.5 px-2 text-[11px]"
                    >
                      <Icon aria-hidden />
                      {option.label}
                    </ToggleGroupItem>
                  );
                })}
              </ToggleGroup>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                System follows the {PLATFORM_LABEL} preference live.
              </p>
            </section>

            <Separator />

            <section className="flex flex-col gap-2">
              <span className="text-[11px] font-medium tracking-[0.08em] text-muted-foreground uppercase">
                Activity threshold
              </span>
              <ToggleGroup
                type="single"
                value={settings.activityThreshold}
                onValueChange={(value) => {
                  if (isActivityThreshold(value)) {
                    void onUpdate({ activityThreshold: value });
                  }
                }}
                variant="outline"
                size="sm"
                className="grid w-full grid-cols-3"
                disabled={busy}
              >
                {ACTIVITY_THRESHOLD_OPTIONS.map((option) => (
                  <ToggleGroupItem
                    key={option.value}
                    value={option.value}
                    className="px-2 font-mono text-[11px] tabular"
                  >
                    {option.label}
                  </ToggleGroupItem>
                ))}
              </ToggleGroup>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                Exact boundary between Active and repositories without recent
                activity. The green dot&apos;s 2-minute filter stays independent.
              </p>
            </section>

            <Separator />

            <section className="flex flex-col gap-2">
              <div className="flex items-center gap-2">
                <Code2Icon
                  aria-hidden
                  className="size-3.5 text-muted-foreground"
                />
                <span className="text-[11px] font-medium tracking-[0.08em] text-muted-foreground uppercase">
                  Preferred editor
                </span>
              </div>
              <Select
                value={settings.preferredEditor}
                onValueChange={(value) => {
                  if (isEditorPreference(value)) {
                    void onUpdate({ preferredEditor: value });
                  }
                }}
                disabled={busy}
              >
                <SelectTrigger
                  size="sm"
                  className="w-full text-xs"
                  aria-label="Preferred editor"
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectGroup>
                    <SelectItem value="auto">
                      Auto
                      {autoDetectedEditor
                        ? ` (${autoDetectedEditor.name})`
                        : " (none detected)"}
                    </SelectItem>
                    {EDITOR_OPTIONS.map((option) => {
                      const installed = installedById.get(option.value);
                      return (
                        <SelectItem key={option.value} value={option.value}>
                          {option.label}
                          {installed === false ? " (not installed)" : ""}
                        </SelectItem>
                      );
                    })}
                  </SelectGroup>
                </SelectContent>
              </Select>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                {EDITOR_SCAN_DESCRIPTION}
              </p>
            </section>

            <Separator />

            <section className="flex flex-col gap-2">
              <div className="flex items-center gap-2">
                <ZapIcon
                  aria-hidden
                  className="size-3.5 text-muted-foreground"
                />
                <span className="text-[11px] font-medium tracking-[0.08em] text-muted-foreground uppercase">
                  Command palette playbook target
                </span>
              </div>
              <ToggleGroup
                type="single"
                value={settings.playbookTarget}
                onValueChange={(value) => {
                  if (isPlaybookTarget(value)) {
                    void onUpdate({ playbookTarget: value });
                  }
                }}
                variant="outline"
                size="sm"
                className="grid w-full grid-cols-3"
                disabled={busy}
              >
                {PLAYBOOK_TARGET_OPTIONS.map((option) => (
                  <ToggleGroupItem
                    key={option.value}
                    value={option.value}
                    className="px-2 text-[11px]"
                  >
                    {option.label}
                  </ToggleGroupItem>
                ))}
              </ToggleGroup>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                {IS_MACOS
                  ? `Choose how ${formatShortcut("K")} playbooks run: launch omp in Tern, copy a structured Markdown prompt for any agent, or open Terminal with the prompt copied.`
                  : `Choose how ${formatShortcut("K")} playbooks run: copy a structured Markdown prompt for any agent, or open Terminal with the prompt copied. Tern / omp is macOS-only.`}
              </p>
            </section>

            <Separator />

            <section className="flex items-center justify-between gap-4">
              <div className="flex min-w-0 flex-col gap-1">
                <Label htmlFor={trayId} className="text-xs">
                  {TRAY_SETTING_LABEL}
                </Label>
                <p className="text-[11px] leading-relaxed text-muted-foreground">
                  Shows repository status and quick actions near the clock,
                  without a restart.
                </p>
              </div>
              <Switch
                id={trayId}
                checked={settings.showTrayIcon}
                onCheckedChange={(checked) => {
                  void onUpdate({ showTrayIcon: checked });
                }}
                disabled={busy}
              />
            </section>

            <Separator />

            <section className="flex flex-col gap-3">
              <span className="text-[11px] font-medium tracking-[0.08em] text-muted-foreground uppercase">
                Background monitoring
              </span>
              <div className="flex items-center justify-between gap-4">
                <div className="flex min-w-0 flex-col gap-1">
                  <Label htmlFor={watcherId} className="text-xs">
                    Live file watcher
                  </Label>
                  <p className="text-[11px] leading-relaxed text-muted-foreground">
                    Watches the workspace root for live changes. Turn off to
                    refresh manually with {formatShortcut("R")}.
                  </p>
                </div>
                <Switch
                  id={watcherId}
                  checked={settings.watchWorkspace}
                  onCheckedChange={(checked) => {
                    void onUpdate({ watchWorkspace: checked });
                  }}
                  disabled={busy}
                />
              </div>
              <div className="flex items-center justify-between gap-4">
                <div className="flex min-w-0 flex-col gap-1">
                  <Label htmlFor={agentsId} className="text-xs">
                    Local agent detection
                  </Label>
                  <p className="text-[11px] leading-relaxed text-muted-foreground">
                    Detects running local coding agent processes inside the
                    workspace. Turn off to skip periodic process queries.
                  </p>
                </div>
                <Switch
                  id={agentsId}
                  checked={settings.detectLocalAgents}
                  onCheckedChange={(checked) => {
                    void onUpdate({ detectLocalAgents: checked });
                  }}
                  disabled={busy}
                />
              </div>
            </section>

            <Separator />

            <section className="flex flex-col gap-2">
              <div className="flex items-center gap-2">
                <LayersIcon
                  aria-hidden
                  className="size-3.5 text-muted-foreground"
                />
                <span className="text-[11px] font-medium tracking-[0.08em] text-muted-foreground uppercase">
                  Workspace root
                </span>
              </div>
              <p
                className="truncate font-mono text-[11px] text-foreground"
                title={settings.root ?? undefined}
              >
                {settings.root ?? "No root selected"}
              </p>
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={busy}
                  onClick={() => {
                    void onChooseRoot();
                  }}
                >
                  {busy ? (
                    <Spinner data-icon="inline-start" />
                  ) : (
                    <FolderOpenIcon data-icon="inline-start" />
                  )}
                  Choose…
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={busy || settings.root === null}
                  onClick={() => {
                    void onClearRoot();
                  }}
                >
                  <Trash2Icon data-icon="inline-start" />
                  Clear
                </Button>
              </div>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                Choosing a folder starts a scan of the new root. Clear removes
                the root without touching files.
              </p>
            </section>

            <Separator />

            <section className="flex flex-col gap-2">
              <Label htmlFor={exclusionsId} className="text-xs">
                Excluded folders
              </Label>
              <textarea
                id={exclusionsId}
                value={excludedDraft}
                onChange={(event) => {
                  setExcludedDraft(event.target.value);
                  setExcludedDirty(true);
                  setExcludedSaved(false);
                  setExcludedError(false);
                }}
                disabled={busy || excludedSaving}
                spellCheck={false}
                placeholder={"venv\nassets/generated\nOld Projects"}
                className="min-h-24 w-full resize-y rounded-md border border-border/70 bg-background px-2 py-1.5 font-mono text-[11px] leading-relaxed outline-none focus-visible:ring-2 focus-visible:ring-ring/40 disabled:opacity-60"
              />
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                One folder per line, Unicode accepted. A bare name matches any
                folder with that name; a relative path must stay under the root.
                Saving is explicit and triggers a new authoritative scan in
                Rust; errors keep this draft.
              </p>
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={busy || excludedSaving || !exclusionsChanged}
                  onClick={() => {
                    void saveExclusions();
                  }}
                >
                  {excludedSaving ? (
                    <Spinner data-icon="inline-start" />
                  ) : (
                    <SaveIcon data-icon="inline-start" />
                  )}
                  Save exclusions
                </Button>
                <span className="font-mono text-[10px] text-muted-foreground tabular">
                  {pluralize(excludedFolders.length, "exclusion", "exclusions")}
                </span>
              </div>
              {excludedError ? (
                <p className="text-[10.5px] leading-relaxed text-danger">
                  Failed to save exclusions; the draft is kept.
                </p>
              ) : excludedSaved ? (
                <p className="text-[10.5px] leading-relaxed text-success">
                  Exclusions saved; the scan restarted.
                </p>
              ) : null}
              {nonGitFolders.length > 0 ? (
                <div className="mt-1 flex flex-col gap-1.5 rounded-md border border-border/60 bg-muted/20 p-2">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[10px] font-medium tracking-[0.08em] text-muted-foreground uppercase">
                      Unversioned folders in root (no .git)
                    </span>
                    <span className="font-mono text-[10px] text-muted-foreground tabular">
                      {nonGitFolders.length}
                    </span>
                  </div>
                  <ul className="m-0 flex list-none flex-col gap-1 p-0">
                    {nonGitFolders.map((folder) => {
                      const folderSessions =
                        unversionedSessionsByPath.get(folder.path) ?? [];
                      const alreadyExcluded =
                        savedExclusions.includes(folder.name) ||
                        excludedFolders.includes(folder.name);
                      return (
                        <li
                          key={folder.path}
                          className="flex items-center gap-2 text-[11px]"
                        >
                          <span
                            className="min-w-0 flex-1 truncate font-mono"
                            title={folder.path}
                          >
                            {folder.name}
                          </span>
                          {folderSessions.length > 0 ? (
                            <span className="shrink-0 rounded border border-agent/30 bg-agent/10 px-1 font-mono text-[9px] uppercase text-agent">
                              {folderSessions
                                .map((session) => session.harness)
                                .join(" · ")}
                            </span>
                          ) : null}
                          <Button
                            type="button"
                            size="xs"
                            variant="outline"
                            disabled={busy || excludedSaving || alreadyExcluded}
                            onClick={() => {
                              if (excludedDirty) {
                                setExcludedDraft((draft) =>
                                  draft.trim().length > 0
                                    ? `${draft.trimEnd()}\n${folder.name}`
                                    : folder.name,
                                );
                                setExcludedSaved(false);
                                setExcludedError(false);
                              } else {
                                void onExcludeFolder(folder.name);
                              }
                            }}
                            className="h-5 shrink-0 gap-1 px-1.5 text-[10px]"
                          >
                            <PlusIcon className="size-2.5" />
                            Exclude
                          </Button>
                        </li>
                      );
                    })}
                  </ul>
                </div>
              ) : null}
            </section>

            <Separator />

            <section className="flex flex-col gap-2">
              <div className="flex items-center gap-2">
                <LayersIcon
                  aria-hidden
                  className="size-3.5 text-muted-foreground"
                />
                <span className="text-[11px] font-medium tracking-[0.08em] text-muted-foreground uppercase">
                  Repository groups
                </span>
                <span className="ml-auto font-mono text-[10px] text-muted-foreground tabular">
                  {pluralize(groupsCount, "group", "groups")}
                </span>
              </div>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                Group related repositories (such as a shared submodule and its
                consumers) in release order for the radar, CLI{" "}
                <span className="font-mono text-[10.5px]">--group</span>, and
                MCP agents.
              </p>
              {onOpenGroupManager ? (
                <div>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={busy || !settings.root}
                    onClick={() => {
                      onOpenChange(false);
                      onOpenGroupManager();
                    }}
                  >
                    <LayersIcon data-icon="inline-start" />
                    Manage groups…
                  </Button>
                </div>
              ) : null}
            </section>

            <Separator />

            <section className="flex flex-col gap-2">
              <div className="flex items-center gap-2">
                <StarIcon
                  aria-hidden
                  className="size-3.5 text-muted-foreground"
                />
                <span className="text-[11px] font-medium tracking-[0.08em] text-muted-foreground uppercase">
                  Pinned repositories
                </span>
                <span className="ml-auto font-mono text-[10px] text-muted-foreground tabular">
                  {settings.pinnedRepos.length}/100
                </span>
              </div>
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                Pin from ☆ on a radar row, in the inspector, or from{" "}
                {formatShortcut("K")}. Pin order is priority order, preserved in
                every filter. Stable ids are persisted by Rust.
              </p>
            </section>
          </div>
        ) : null}
      </DialogContent>
    </Dialog>
  );
}
