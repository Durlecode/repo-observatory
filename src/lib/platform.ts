import type { PlaybookTarget } from "@/lib/contracts";

/** Lightweight runtime OS detection for native chrome, shortcut labels, and path formatting. */

function detectIsMacOS(): boolean {
  if (typeof navigator === "undefined") {
    return true;
  }
  const platform = navigator.platform ?? "";
  const userAgent = navigator.userAgent ?? "";
  return /mac/i.test(platform) || /macintosh|mac os x/i.test(userAgent);
}

export const IS_MACOS: boolean = detectIsMacOS();

export const PLATFORM_LABEL: string = IS_MACOS ? "macOS" : "Windows";

export const DEFAULT_PLAYBOOK_TARGET: PlaybookTarget = IS_MACOS
  ? "tern"
  : "clipboard";

export const FILE_MANAGER_LABEL: string = IS_MACOS ? "Finder" : "Explorer";

export const TRAY_SETTING_LABEL: string = IS_MACOS
  ? "Menu bar icon"
  : "System tray icon";

export const EDITOR_SCAN_DESCRIPTION: string = IS_MACOS
  ? "Read-only detection in /Applications (Antigravity, Cursor, Zed, VS Code, IntelliJ IDEA). Open in Editor applies the same root confinement check as Finder and Terminal."
  : "Read-only detection of installed editors (Antigravity, Cursor, Zed, VS Code, IntelliJ IDEA). Open in Editor applies the same root confinement check as Explorer and Terminal.";

export function formatShortcut(key: string): string {
  return IS_MACOS ? `⌘${key}` : `Ctrl+${key}`;
}

/** Abbreviates macOS (`/Users/<name>`) and Windows (`C:\Users\<name>`) home prefixes to `~`. */
export function abbreviateRoot(path: string): string {
  const unixMatch = /^\/Users\/[^/]+/.exec(path);
  if (unixMatch) {
    return `~${path.slice(unixMatch[0].length)}`;
  }
  const winMatch = /^[A-Za-z]:[\\/]Users[\\/][^\\/]+/i.exec(path);
  if (winMatch) {
    return `~${path.slice(winMatch[0].length)}`;
  }
  return path;
}
