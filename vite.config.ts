import { fileURLToPath } from "node:url";

import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// React, ReactDOM and their scheduler are the only shared runtime dependencies:
// keep them in a stable vendor chunk so the entry stays under the size warning
// threshold and both chunks are fetched concurrently by the Tauri webview.
const reactChunkPattern =
  /[\\/]node_modules[\\/](?:react|react-dom|scheduler)[\\/]/;
const syntaxChunkPattern = /[\\/]node_modules[\\/]highlight\.js[\\/]/;

// Tauri loads the production bundle from `dist/` through its custom protocol.
// No HTTP dev server is configured: `pnpm dev` runs `tauri dev --no-dev-server`
// and the native config builds this bundle through `beforeDevCommand`.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  clearScreen: false,
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  build: {
    target: "safari15",
    outDir: "dist",
    emptyOutDir: true,
    sourcemap: false,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (reactChunkPattern.test(id)) return "react";
          if (syntaxChunkPattern.test(id)) return "syntax";
        },
      },
    },
  },
});
