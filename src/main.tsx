import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import "@fontsource/ibm-plex-sans/400.css";
import "@fontsource/ibm-plex-sans/500.css";
import "@fontsource/ibm-plex-sans/600.css";
import "@fontsource/ibm-plex-mono/400.css";
import "@fontsource/ibm-plex-mono/500.css";

import { App } from "@/App";
import "@/styles/globals.css";

const container = document.getElementById("root");

if (!container) {
  throw new Error("Root element not found.");
}

// Seed the system theme before the first render; the persisted setting is
// applied by `useTheme` as soon as IPC returns. A bundled module respects the
// native CSP (`script-src 'self'`), unlike an inline script in index.html.
document.documentElement.classList.toggle(
  "dark",
  window.matchMedia("(prefers-color-scheme: dark)").matches,
);

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
