# Repo Observatory — Agent Guidelines

- Native macOS Tauri v2 application. The Rust engine (`src-tauri/`) is **strictly read-only and offline**: never add Git write commands (`fetch`, `pull`, `checkout`, `commit`, `push`, index mutation, worktree creation) or network requests.
- Frontend is a Vite + React 19 + strict TypeScript + Tailwind CSS v4 + Radix UI SPA. No local HTTP server, no development port, and no HMR.
- `pnpm dev` runs `tauri dev --no-dev-server`; Vite emits `dist/` via `pnpm build`, which Tauri loads from `frontendDist: ../dist`.
- The headless CLI and stdio MCP server share the same read-only Rust engine (`pnpm build:cli` -> `src-tauri/target/release/repo-observatory-cli`).
- Verification gates: `pnpm typecheck`, `pnpm lint`, `pnpm test:parser`, `pnpm test:activity`, `pnpm test:rust`, `cargo check --manifest-path src-tauri/Cargo.toml --all-targets`, `pnpm build`, and `pnpm build:cli`.
- IPC commands, payloads, and events are defined in `src/lib/contracts.ts` and `src/lib/tauri-api.ts`. Errors crossing IPC or MCP boundaries must remain sanitized, user-safe strings.
- See `docs/ARCHITECTURE.md` for the full security model, discovery bounds, and protocol contracts. Do not commit local ignored artifacts or personal paths.
