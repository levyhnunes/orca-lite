# AGENTS.md — Orca Lite

Guidance for coding agents working in this repository.

## Mission & Core Priority

**Orca Lite** is a lightweight desktop workspace, tabbed terminal, and Git Worktree manager built with **Rust + Tauri v2 + React + xterm.js**.

The **primary goal** of this project is **extreme runtime performance and low resource footprint** (minimal RAM, CPU, GPU VRAM, DOM nodes, and IPC overhead) while keeping the codebase small and maintainable. Never trade away hot-path performance or introduce redundant background work for convenience.

---

## Tech Stack & Layout

- **Backend (`src-tauri/src/`)**: Rust (edition 2021), Tauri v2, `portable-pty`, `tokio` (`time`), `serde`/`serde_json`, `notify`, `tauri-plugin-dialog`, `tauri-plugin-opener`.
  - `src-tauri/src/lib.rs` — Tauri builder, plugin registration, `PtyManager` state, clean `kill_all()` on `RunEvent::Exit`.
  - `src-tauri/src/pty.rs` — `PtyManager`, per-session locking (`Arc<PtySession>`), binary IPC channel streaming, and `CoalesceBuffer` adaptive batching.
  - `src-tauri/src/git.rs` — `git` CLI wrappers (`git_inspect_repo`, `git_list_branches`, `git_create_worktree`, `git_remove_worktree`) and porcelain worktree parser.
  - `src-tauri/src/store.rs` — `state.json` persistence in `app_data_dir()` and `canonicalize_directory`.
  - `src-tauri/src/git_watcher.rs` — `notify`-based watchers (200ms debounce) that push branch/worktree changes to the UI instead of polling Git.
  - `src-tauri/src/agent_hooks.rs` — Agent status hooks: loopback HTTP hook server (also serving the `/msg/*` routes), the `orca-hook.sh` and `orca-lite-msg` scripts, `AGENT_SPECS` (Claude Code, Codex CLI, Antigravity CLI, Grok CLI) and install/uninstall into each agent's config.
  - `src-tauri/src/messaging.rs` — `MessagingHub`: tab registry, per-tab message queues, threads and target resolution for agent-to-agent messaging; `dispatch` writes deliveries off the async runtime.
- **Frontend (`src/`)**: React 19, TypeScript (strict), Vite 6, Tailwind CSS v4, Zustand v5, `@xterm/xterm` (+ `addon-fit`, `addon-web-links`, `addon-webgl`), `lucide-react`.
  - `src/lib/terminalSessions.ts` — Imperative `TerminalSessionManager` singleton owning all `xterm.js` instances and PTY sessions outside React.
  - `src/lib/tauri.ts` — Typed Tauri `invoke` wrappers and binary `Channel<ArrayBuffer>` decoder.
  - `src/lib/shortcuts.ts` — Single source of truth for global `Cmd` keyboard shortcuts.
  - `src/lib/paths.ts` — Shared path helpers (`baseName`).
  - `src/lib/agentSignals.ts` / `agentNotifications.ts` — Turn hook events into per-tab agent state and desktop notifications.
  - `src/store/useAppStore.ts` — Zustand store + single serialized reactive persistence subscription.
  - `src/components/TerminalViewport.tsx` — Thin React mount point attaching/detaching the single active `TerminalSession`.
  - `src/components/Sidebar.tsx`, `TabBar.tsx`, `Modal.tsx`, `CreateWorktreeModal.tsx`, `RemoveWorktreeModal.tsx`, `EmptyState.tsx`, `Toast.tsx`, `AgentHooksModal.tsx`, `AgentStatusBadge.tsx`, `GitPanel.tsx`, `GitDiffView.tsx`, and others in `src/components/`.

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

6. **Agent Status Comes From Hooks, Not From Parsing the Screen**
   - Each PTY gets `ORCA_LITE_HOOK_URL`, `ORCA_LITE_HOOK_TOKEN`, `ORCA_LITE_TAB_ID` and `ORCA_LITE_PTY_ID`. The agent CLI runs `orca-hook.sh` on its lifecycle events; the script POSTs to the loopback hook server, and `parse_hook_event` maps the event to `idle` / `working` / `waiting` / `done`.
   - Installing hooks into an agent's config is always an explicit user action (hooks modal). On startup, `sync_installed_hooks` only refreshes configs that already hold Orca Lite entries, and edits keep every hook the user wrote.
   - To support a new agent CLI, add an `AgentIntegrationSpec` to `AGENT_SPECS` (config path, events, format) and map any new event names in `parse_hook_event`, with unit tests. Prefer a file the agent merges on its own (e.g. `~/.grok/hooks/orca-lite.json`) over editing a shared config.
   - Some agents also load other vendors' hook files (Grok runs `~/.claude/settings.json` hooks). The script must report a session only under the agent that is really running it (see the `GROK_HOOK_EVENT` guard), or the tab gets duplicate, mislabeled events.

---

## Agent-to-Agent Messaging

Agents of different vendors running in Orca Lite tabs (Claude Code, Codex, Antigravity, Grok) can message each other within one project, with no cost while idle. Requirements: `openspec/specs/agent-messaging/spec.md`; design and decisions: `openspec/changes/archive/2026-12-21-agent-messaging/design.md`.

- **Command:** every Orca Lite terminal has `orca-lite-msg` on `PATH` (and its absolute path in `ORCA_LITE_MSG`): `list`, `send --to <tab id | agent name | tab title> <message>`, `open --agent <name> [--cwd <path>] [--command <program and flags>] [--title <name>] [message]`, `reply <message-id> <message>`, `--json`, `-` to read the message from stdin. It is a `sh` + `curl` script written next to `orca-hook.sh`, and it talks to the same loopback server and token (`POST /msg/list|send|open|reply`).
- **Registry and queues (`messaging.rs`):** Rust keeps, per tab, the PTY, workspace, title, agent and last hook status, plus a queue (max 20) and thread counts (max 10 messages per thread). The title and workspace arrive with `pty_spawn`; renames and closes come from `TerminalSessionManager`. `list` shows agent tabs in every open workspace. `send --to <agent name>` stays inside the sender's git project (main checkout and linked worktrees, `git::project_workspace_paths`) and opens a missing agent there. `send --to` a tab id or title can reach a tab in another project.
- **Delivery:** only while the target's hook status is `idle`/`done`; one message per turn end; the target is marked `working` right after a write. Written from Rust as bracketed paste, then Enter about 150 ms later, through `PtyManager::write_to_agent`, which refuses when the tab's shell (not an agent) holds the terminal foreground, so a stale status can never turn a message into shell commands. If the agent does not report the prompt as submitted within 2 s, Enter is written once more. The pause exists because Claude Code can absorb an Enter that arrives in the same write as the paste.
- **Opening missing agents:** `send --to <agent>` with no such tab in the project registers a *launching* tab in the hub (message queued on it, later sends reuse it) and emits `agent-launch-requested`. `App.tsx` adds the tab without activating it, `TerminalSessionManager.spawnDetached` starts its PTY with `initialInput` (the agent's `AgentLaunch.command` + `\r`) and no DOM/WebGL, and a toast tells the user. Only agents with installed hooks are opened. Claude Code, Codex CLI and Grok CLI get the queued message once `SessionStart` reports idle. Antigravity CLI has no `SessionStart`, so it starts with the message as its first prompt (`FirstMessage::AsInitialPrompt`): the hook server writes it to a `0600` file under `<hooks dir>/messages/` and types `agy -i "$(cat <file> && rm -f <file>)"`, because macOS cuts a line typed before the shell starts at 1024 bytes. `list` names the agents `send` can open. Design: `openspec/changes/archive/2026-12-21-antigravity-launch/design.md`.
- **Opening a chosen session:** `open --agent` always starts a new tab, even when that agent is already open. `--cwd` resolves to the worktree or folder root of any existing directory, including another repository; `--command` may only be a program name and flags (wrappers such as `claude-trilogo --dangerously-skip-permissions`); `--title` names the tab. An optional message is queued like `send`. If that project is not in the sidebar yet, the UI adds it without changing the active workspace.
- **Skill:** installing an agent's hooks also writes an English `orca-lite` skill (`SKILL_CONTENT` in `agent_hooks.rs`) to the folder where that agent reads user skills: Claude Code `~/.claude/skills` (profiles: `<profile>/skills`), Codex CLI `~/.agents/skills`, Grok CLI `~/.grok/skills`, Antigravity CLI `~/.gemini/config/skills`. App start refreshes it for every config holding Orca Lite hooks; removing the hooks removes it. Only a `SKILL.md` with the "Managed by Orca Lite" line is ever written or deleted, so a user's own `orca-lite` skill is safe. Update the skill whenever `orca-lite-msg` changes.
- **Safety:** control characters are stripped from bodies and titles; bodies over 64 KB are rejected (`413`), never cut; launch commands reject shell metacharacters; only processes holding the per-launch token (Orca Lite terminals) can send.

Rejected, and why:
- **Reading replies off the terminal screen:** only xterm (JS side) holds the rendered screen; Rust sees raw ANSI bytes. It would need a VT parser per session in the hot path, or IPC round trips.
- **MCP server for messaging:** agents only pull from MCP, so an idle agent never notices a new message and still has to be woken through its PTY; stdio MCP also costs one process per agent.
- **Headless subprocess (`<agent> -p`):** cold start on every message, no shared context, invisible to the user. Fine only for one-off tasks.
- **A2A protocol:** none of these CLIs speak it natively.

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

# Production bundle (.app / .dmg on macOS; .exe / .msi on Windows; .deb on Linux)
pnpm tauri build
```

---

## Verification Before Finishing Any Change

1. Run `pnpm build` — confirm TypeScript strict check (`tsc`) and Vite chunk build pass with **0 errors and 0 warnings**.
2. Run `cargo test --manifest-path src-tauri/Cargo.toml` — confirm all Rust unit tests pass (add/update unit tests for changes to `git.rs` or `pty.rs` coalescing logic).
3. Run `cargo build --manifest-path src-tauri/Cargo.toml` — confirm clean linking with **0 compiler warnings**.
