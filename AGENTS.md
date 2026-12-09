# AGENTS.md — Orca Lite

Guidance for coding agents working in this repository.

## Mission & Core Priority

**Orca Lite** is a lightweight desktop workspace, tabbed terminal, and Git Worktree manager built with **Rust + Tauri v2 + React + xterm.js**.

The **primary goal** of this project is **extreme runtime performance and low resource footprint** (minimal RAM, CPU, GPU VRAM, DOM nodes, and IPC overhead) while keeping the codebase small and maintainable. Never trade away hot-path performance or introduce redundant background work for convenience.

---

## Tech Stack & Layout

- **Backend (`src-tauri/src/`)**: Rust (edition 2021), Tauri v2, `portable-pty`, `tokio` (`time`), `serde`/`serde_json`, `tauri-plugin-dialog`, `tauri-plugin-opener`.
  - `src-tauri/src/lib.rs` — Tauri builder, plugin registration, `PtyManager` state, clean `kill_all()` on `RunEvent::Exit`.
  - `src-tauri/src/pty.rs` — `PtyManager`, per-session locking (`Arc<PtySession>`), binary IPC channel streaming, and `CoalesceBuffer` adaptive batching.
  - `src-tauri/src/git.rs` — `git` CLI wrappers (`git_inspect_repo`, `git_list_branches`, `git_create_worktree`, `git_remove_worktree`) and porcelain worktree parser.
  - `src-tauri/src/store.rs` — `state.json` persistence in `app_data_dir()` and `canonicalize_directory`.
- **Frontend (`src/`)**: React 19, TypeScript (strict), Vite 6, Tailwind CSS v4, Zustand v5, `@xterm/xterm` (+ `addon-fit`, `addon-web-links`, `addon-webgl`), `lucide-react`.
  - `src/lib/terminalSessions.ts` — Imperative `TerminalSessionManager` singleton owning all `xterm.js` instances and PTY sessions outside React.
  - `src/lib/tauri.ts` — Typed Tauri `invoke` wrappers and binary `Channel<ArrayBuffer>` decoder.
  - `src/lib/shortcuts.ts` — Single source of truth for global `Cmd` keyboard shortcuts.
  - `src/lib/paths.ts` — Shared path helpers (`baseName`).
  - `src/store/useAppStore.ts` — Zustand store + single serialized reactive persistence subscription.
  - `src/components/TerminalViewport.tsx` — Thin React mount point attaching/detaching the single active `TerminalSession`.
  - `src/components/Sidebar.tsx`, `TabBar.tsx`, `Modal.tsx`, `CreateWorktreeModal.tsx`, `RemoveWorktreeModal.tsx`, `EmptyState.tsx`, `Toast.tsx`.

---

## Architecture & Performance Invariants

Preserve these invariants when making changes:

1. **Terminal Lifecycle Lives Outside React (`TerminalSessionManager`)**
   - `src/lib/terminalSessions.ts` is the sole owner of `Terminal` instances, `FitAddon`, `WebglAddon`, `ResizeObserver`, and PTY lifecycle (`attach`, `detach`, `restart`, `destroy`, `destroyMany`).
   - `App.tsx` must render **at most 1** `<TerminalViewport>` in the DOM. Inactive tabs are detached (`hostEl.remove()`), never kept mounted with `display: none`.
   - Every PTY spawn mints a fresh `ptyId` (`pty_<uuid>`); restarting a tab reuses the existing `Terminal` instance without destroying DOM or recreating WebGL.

2. **At Most One Active WebGL Context**
   - `WebglAddon` is attached only when a session is active (`attach`) and disposed immediately on `detach` (with fallback to the default renderer on `onContextLoss` or error). Never allocate WebGL contexts for background tabs.

3. **Zero-Base64 Binary PTY Streaming & Adaptive Coalescing**
   - PTY output streams over `tauri::ipc::Channel<InvokeResponseBody>` using raw binary frames:
     - `0` (`FRAME_DATA`) + raw PTY bytes
     - `1` (`FRAME_EXIT`) + optional 4-byte little-endian `u32` exit code
   - `CoalesceBuffer` in `pty.rs` sends immediately (0ms delay) when idle (`>= 16ms`) for crisp typing latency, coalesces bursts up to `4ms` or `64 KB`, and flushes strictly before `FRAME_EXIT` under a single lock to guarantee FIFO ordering.
   - On the JS side, active tabs flush output on `requestAnimationFrame`; detached background tabs flush on a `120ms` timer and flush immediately on `attach`.

4. **Non-Blocking Rust Commands & Per-Session Locking**
   - All Tauri commands performing subprocesses, filesystem I/O, or PTY syscalls must be `pub async fn` using `tauri::async_runtime::spawn_blocking`.
   - Never hold `PtyManager.sessions`'s map mutex across blocking PTY `write_all`/`flush`/`resize`/`kill` calls; clone the `Arc<PtySession>` and release the map guard first.

5. **Single Sources of Truth**
   - **Global shortcuts:** Defined once in `src/lib/shortcuts.ts` and intercepted once in `App.tsx` via a capture-phase `window` `keydown` listener (disabled when a modal is open or focus is in a non-terminal form control). Never duplicate global shortcut lists inside xterm's `attachCustomKeyEventHandler` or check private xterm CSS classes.
   - **Persistence:** `state.json` is written exclusively via the single `useAppStore.subscribe` queue in `src/store/useAppStore.ts` (active after `initialized`). Do not scatter imperative `savePersistedState` calls inside store actions.
   - **Paths & Worktree layout:** Canonicalize directory paths at the Rust boundary (`canonicalize_directory`) so workspace keys match Git's output. The default worktree directory convention (`../<repo>.worktrees/<sanitized_branch>`) is owned by Rust (`git.rs`) and exposed to the UI via `RepoInfo.worktreesDir`.
   - **Render isolation:** Keep store subscriptions narrow (`useShallow`), isolate ephemeral UI state (like `Toast`), memoize layout components (`Sidebar`, `TabBar`, `TerminalViewport`), and avoid passing unstable inline closures to memoized children.

---

## Commands

```bash
# Install dependencies (pnpm v12; allowBuilds for esbuild is in pnpm-workspace.yaml)
pnpm install

# Run desktop app in development
pnpm tauri dev

# Typecheck + production frontend build (must succeed with 0 warnings)
pnpm build

# Rust tests & check
cargo test --manifest-path src-tauri/Cargo.toml
cargo check --manifest-path src-tauri/Cargo.toml

# Production bundle (.app / .dmg on macOS; .exe / .msi on Windows)
pnpm tauri build
```

---

## Verification Before Finishing Any Change

1. Run `pnpm build` — confirm TypeScript strict check (`tsc`) and Vite chunk build pass with **0 errors and 0 warnings**.
2. Run `cargo test --manifest-path src-tauri/Cargo.toml` — confirm all Rust unit tests pass (add/update unit tests for changes to `git.rs` or `pty.rs` coalescing logic).
3. Run `cargo build --manifest-path src-tauri/Cargo.toml` — confirm clean linking with **0 compiler warnings**.
