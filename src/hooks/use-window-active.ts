import { useEffect, useState } from "react";

import { subscribeWindowActive } from "@/lib/tauri-api";

/**
 * Tracks whether the desktop window is visible and not minimized, combining browser
 * `document.visibilityState` with Tauri's native `observatory:window-active` signal (which also
 * catches Windows taskbar minimization where WebView2 keeps `visibilityState === "visible"`).
 *
 * Sets `data-window-inactive="true"` on `<html>` while inactive so CSS animations stop completely.
 */
export function useWindowActive(): boolean {
  const [docVisible, setDocVisible] = useState(
    () => typeof document === "undefined" || document.visibilityState !== "hidden",
  );
  const [nativeActive, setNativeActive] = useState(true);

  useEffect(() => {
    if (typeof document === "undefined") {
      return;
    }
    const handleVisibility = () => {
      setDocVisible(document.visibilityState !== "hidden");
    };
    document.addEventListener("visibilitychange", handleVisibility);
    return () => {
      document.removeEventListener("visibilitychange", handleVisibility);
    };
  }, []);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    void subscribeWindowActive((nextActive) => {
      if (active) {
        setNativeActive(nextActive);
      }
    })
      .then((cleanup) => {
        if (active) {
          unlisten = cleanup;
        } else {
          cleanup();
        }
      })
      .catch(() => {
        // Non-Tauri environments fall back cleanly to `visibilitychange`.
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const windowActive = docVisible && nativeActive;

  useEffect(() => {
    if (typeof document === "undefined") {
      return;
    }
    if (windowActive) {
      delete document.documentElement.dataset.windowInactive;
    } else {
      document.documentElement.dataset.windowInactive = "true";
    }
    return () => {
      delete document.documentElement.dataset.windowInactive;
    };
  }, [windowActive]);

  return windowActive;
}
