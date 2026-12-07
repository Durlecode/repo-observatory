import type { RefObject } from "react";
import {
  CheckIcon,
  ChevronDownIcon,
  FolderOpenIcon,
  RefreshCwIcon,
  SearchIcon,
  Settings2Icon,
  Trash2Icon,
  ZapIcon,
} from "lucide-react";

import { WatcherLiveDot } from "@/components/status-dot";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Spinner } from "@/components/ui/spinner";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type { LiveStatus } from "@/hooks/use-observatory";
import type { WatcherStatus } from "@/lib/contracts";
import { abbreviateRoot, formatShortcut, IS_MACOS } from "@/lib/platform";
import { cn } from "@/lib/utils";

export interface TitleBarProps {
  root: string | null;
  recentRoots: readonly string[];
  busy: boolean;
  settingsBusy: boolean;
  canRefresh: boolean;
  liveStatus: LiveStatus;
  watcher: WatcherStatus;
  query: string;
  selectedId: string | null;
  cursorId: string | null;
  searchRef: RefObject<HTMLInputElement | null>;
  onSelectRecentRoot: (nextRoot: string) => void;
  onChooseRoot: () => void;
  onClearRoot: () => void;
  onQueryChange: (value: string) => void;
  onSelectRepository: (id: string) => void;
  onOpenPalette: (targetId?: string | null, trigger?: HTMLElement | null) => void;
  onRefresh: () => void;
  onOpenSettings: () => void;
}

export function TitleBar({
  root,
  recentRoots,
  busy,
  settingsBusy,
  canRefresh,
  liveStatus,
  watcher,
  query,
  selectedId,
  cursorId,
  searchRef,
  onSelectRecentRoot,
  onChooseRoot,
  onClearRoot,
  onQueryChange,
  onSelectRepository,
  onOpenPalette,
  onRefresh,
  onOpenSettings,
}: TitleBarProps) {
  const rootLabel = root ? abbreviateRoot(root) : "Choose a root…";

  return (
    <header
      data-tauri-drag-region={IS_MACOS ? "deep" : undefined}
      className={cn(
        "flex h-11 shrink-0 items-center gap-2 border-b border-border/70 pr-2 select-none",
        IS_MACOS ? "pl-[78px]" : "pl-2.5",
      )}
    >
      <div className="flex min-w-0 items-center gap-1.5">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <button
              type="button"
              title={root ?? "Choose the projects root"}
              className="flex h-7 min-w-0 max-w-60 items-center gap-1.5 rounded-md border border-transparent px-1.5 text-muted-foreground transition-colors outline-none hover:border-border/60 hover:bg-accent/50 hover:text-foreground focus-visible:border-ring focus-visible:ring-1 focus-visible:ring-ring/40"
            >
              <FolderOpenIcon aria-hidden className="size-3.5 shrink-0" />
              <span className="truncate font-mono text-[11px]">
                {rootLabel}
              </span>
              <ChevronDownIcon
                aria-hidden
                className="size-3 shrink-0 opacity-50"
              />
            </button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start" className="w-72">
            {recentRoots.length > 0 ? (
              <>
                <DropdownMenuLabel>Recent roots</DropdownMenuLabel>
                {recentRoots.map((entry) => {
                  const active = entry === root;
                  return (
                    <DropdownMenuItem
                      key={entry}
                      disabled={busy}
                      title={entry}
                      onSelect={() => onSelectRecentRoot(entry)}
                      className="gap-2 font-mono text-[11px]"
                    >
                      <CheckIcon
                        aria-hidden
                        className={cn(
                          "size-3 shrink-0",
                          active ? "opacity-100" : "opacity-0",
                        )}
                      />
                      <span className="min-w-0 flex-1 truncate">
                        {abbreviateRoot(entry)}
                      </span>
                    </DropdownMenuItem>
                  );
                })}
                <DropdownMenuSeparator />
              </>
            ) : null}
            <DropdownMenuItem disabled={busy} onSelect={onChooseRoot}>
              <FolderOpenIcon aria-hidden />
              Choose folder…
            </DropdownMenuItem>
            {root !== null ? (
              <DropdownMenuItem
                disabled={busy || settingsBusy}
                onSelect={onClearRoot}
              >
                <Trash2Icon aria-hidden />
                Clear root
              </DropdownMenuItem>
            ) : null}
          </DropdownMenuContent>
        </DropdownMenu>
        <WatcherLiveDot status={liveStatus} watcher={watcher} />
      </div>

      <div className="ml-auto flex min-w-0 items-center justify-end gap-1">
        <div className="relative w-44 min-w-0 sm:w-64">
          <SearchIcon
            aria-hidden
            className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            ref={searchRef}
            value={query}
            onChange={(event) => onQueryChange(event.target.value)}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) {
                return;
              }
              if (
                event.metaKey ||
                event.ctrlKey ||
                event.altKey ||
                event.shiftKey
              ) {
                return;
              }
              if (
                event.key === "Enter" &&
                selectedId === null &&
                cursorId !== null
              ) {
                event.preventDefault();
                onSelectRepository(cursorId);
              }
            }}
            placeholder="Search repositories…"
            aria-label="Search repositories"
            autoComplete="off"
            spellCheck={false}
            className="h-7 rounded-md border-border/60 bg-muted/30 pr-7 pl-7 text-[11.5px] shadow-none focus-visible:border-border focus-visible:ring-1 focus-visible:ring-ring/40 md:text-[11.5px] dark:bg-muted/30"
          />
          <kbd className="pointer-events-none absolute top-1/2 right-1.5 -translate-y-1/2 rounded border border-border/50 bg-background/70 px-1 font-mono text-[9px] text-muted-foreground">
            /
          </kbd>
        </div>

        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label={`Command palette (${formatShortcut("K")})`}
              onClick={(event) => onOpenPalette(undefined, event.currentTarget)}
            >
              <ZapIcon />
            </Button>
          </TooltipTrigger>
          <TooltipContent side="bottom" className="text-[11px]">
            Actions and playbooks · {formatShortcut("K")}
          </TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label={`Rescan the root (${formatShortcut("R")})`}
              disabled={!canRefresh}
              onClick={onRefresh}
            >
              {busy ? <Spinner className="size-3" /> : <RefreshCwIcon />}
            </Button>
          </TooltipTrigger>
          <TooltipContent side="bottom" className="text-[11px]">
            Rescan · {formatShortcut("R")}
          </TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label={`Settings (${formatShortcut(",")})`}
              onClick={onOpenSettings}
            >
              <Settings2Icon />
            </Button>
          </TooltipTrigger>
          <TooltipContent side="bottom" className="text-[11px]">
            Settings · {formatShortcut(",")}
          </TooltipContent>
        </Tooltip>
      </div>
    </header>
  );
}
