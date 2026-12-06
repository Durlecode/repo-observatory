import { useEffect, useState } from "react";

const DEFAULT_INTERVAL_MS = 15_000;

/** Re-renders periodically so relative timestamps and activity thresholds advance without a reload. */
export function useNow(intervalMs = DEFAULT_INTERVAL_MS): number {
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [intervalMs]);

  return now;
}
