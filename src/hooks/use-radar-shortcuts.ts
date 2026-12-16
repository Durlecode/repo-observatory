import { useEffect } from "react";

import { RADAR_FILTER_OPTIONS, type RadarFilter } from "@/lib/activity";

export interface UseRadarShortcutsOptions {
  settingsOpen: boolean;
  paletteOpen: boolean;
  selectedId: string | null;
  cursorId: string | null;
  query: string;
  canRefresh: boolean;
  hasBaseline?: boolean;
  onCaptureBaseline?: () => void;
  onBaselinePeekChange?: (peeking: boolean) => void;
  onOpenPalette: () => void;
  onOpenSettings: () => void;
  onRefresh: () => void;
  onCloseInspector: () => void;
  onClearQuery: () => void;
  onFocusSearch: () => void;
  onMoveCursor: (delta: number) => void;
  onSelectRepository: (id: string) => void;
  onSelectFilter: (filter: RadarFilter) => void;
}

export function useRadarShortcuts({
  settingsOpen,
  paletteOpen,
  selectedId,
  cursorId,
  query,
  canRefresh,
  hasBaseline = false,
  onCaptureBaseline,
  onBaselinePeekChange,
  onOpenPalette,
  onOpenSettings,
  onRefresh,
  onCloseInspector,
  onClearQuery,
  onFocusSearch,
  onMoveCursor,
  onSelectRepository,
  onSelectFilter,
}: UseRadarShortcutsOptions) {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
      if (settingsOpen || paletteOpen) {
        return;
      }

      const target = event.target;
      const typing =
        target instanceof HTMLElement &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable);
      const inRadixOverlay =
        target instanceof HTMLElement &&
        target.closest("[role='listbox'], [role='menu'], [role='dialog']") !==
          null;
      const modifier = event.metaKey || event.ctrlKey;
      const key = event.key.toLowerCase();

      if (inRadixOverlay) {
        return;
      }

      if (modifier && key === "k") {
        event.preventDefault();
        onOpenPalette();
        return;
      }
      if (modifier && key === ",") {
        event.preventDefault();
        onOpenSettings();
        return;
      }
      if (modifier && key === "r") {
        event.preventDefault();
        if (canRefresh) {
          onRefresh();
        }
        return;
      }

      if (event.key === "Escape") {
        // The palette handles its own Escape and never reaches this handler.
        // Elsewhere: close the inspector, then clear search, then defocus.
        if (selectedId !== null) {
          onCloseInspector();
          return;
        }
        if (query !== "") {
          onClearQuery();
          return;
        }
        if (typing) {
          (target as HTMLElement).blur();
          return;
        }
        return;
      }

      if (typing || modifier || event.altKey || event.shiftKey) {
        return;
      }

      if (event.key === "/") {
        event.preventDefault();
        if (selectedId !== null) {
          onCloseInspector();
          window.requestAnimationFrame(onFocusSearch);
        } else {
          onFocusSearch();
        }
        return;
      }

      if (selectedId !== null) {
        return;
      }

      const onControl =
        target instanceof HTMLElement && target.closest("button, a") !== null;

      if (event.key === "ArrowDown" || key === "j") {
        event.preventDefault();
        onMoveCursor(1);
        return;
      }
      if (event.key === "ArrowUp" || key === "k") {
        event.preventDefault();
        onMoveCursor(-1);
        return;
      }
      if (event.key === "Enter") {
        if (!onControl && cursorId !== null) {
          event.preventDefault();
          onSelectRepository(cursorId);
        }
        return;
      }
      if (key === "b" && !onControl && onCaptureBaseline) {
        event.preventDefault();
        onCaptureBaseline();
        return;
      }
      if (
        event.code === "Space" &&
        !onControl &&
        hasBaseline &&
        onBaselinePeekChange
      ) {
        event.preventDefault();
        if (!event.repeat) {
          onBaselinePeekChange(true);
        }
        return;
      }
      if (event.key >= "1" && event.key <= "6") {
        const option = RADAR_FILTER_OPTIONS[Number(event.key) - 1];
        if (option) {
          event.preventDefault();
          onSelectFilter(option.value);
        }
      }
    };

    const onKeyUp = (event: KeyboardEvent) => {
      if (event.code === "Space" && hasBaseline && onBaselinePeekChange) {
        onBaselinePeekChange(false);
      }
    };

    const onBlur = () => {
      if (hasBaseline && onBaselinePeekChange) {
        onBaselinePeekChange(false);
      }
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onBlur);
    };
  }, [
    canRefresh,
    cursorId,
    hasBaseline,
    onBaselinePeekChange,
    onCaptureBaseline,
    onClearQuery,
    onCloseInspector,
    onFocusSearch,
    onMoveCursor,
    onOpenPalette,
    onOpenSettings,
    onRefresh,
    onSelectFilter,
    onSelectRepository,
    paletteOpen,
    query,
    selectedId,
    settingsOpen,
  ]);
}
