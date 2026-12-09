import { useEffect, useState } from "react";

const DEFAULT_INTERVAL_MS = 15_000;

/**
 * Re-renders periodically so relative timestamps and activity thresholds advance without a reload.
 * Pauses the timer while the desktop window is minimized or hidden and refreshes immediately on
 * restore.
 */
export function useNow(
  intervalMs = DEFAULT_INTERVAL_MS,
  active = true,
): number {
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    if (!active) {
      return;
    }
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [intervalMs, active]);

  return now;
}
