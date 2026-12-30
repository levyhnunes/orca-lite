# AGENTS.md — Orca Lite

Guidance for coding agents working in this repository.

## Mission & Core Priority

**Orca Lite** is a lightweight desktop workspace, tabbed terminal, and Git Worktree manager built with **Rust + GPUI + `alacritty_terminal`**.

The **primary goal** of this project is **extreme runtime performance and low resource footprint** (minimal RAM, CPU, and GPU use) while keeping the codebase small and maintainable. Never trade away hot-path performance or introduce redundant background work for convenience.

---

## Tech Stack & Layout

A single Rust crate (edition 2021): a native window with no WebView, plus, on Unix, one small process that owns the terminals. `gpui` and `gpui_platform` are pinned to an exact version, because they break between releases.

- **Window**
  - `src/main.rs` — Opens the window. Arguments: `[[--claude] <folder>]...`.
  - `src/workspace.rs` — `Workspace`: the window's state and every action on it.
  - `src/chrome.rs`, `src/sidebar.rs` — Classic layout: title bar, activity bar, tabs, status bar, explorer. `src/minimal.rs` — Minimal layout. Only the layout in use has panels mounted.
  - `src/git_panel.rs`, `src/diff.rs`, `src/comments.rs` — Changes, history, full-window review, and review comments for agents.
  - `src/modals/` — Dialogs, each its own view. `src/ui.rs`, `src/text_field.rs`, `src/icons.rs` — Shared pieces.
  - `src/theme.rs` — Themes, read from `assets/themes.json`. `src/shortcuts.rs` — Configurable shortcuts. `src/commands.rs` — Fixed commands and the menu bar.
- **Terminal**
  - `src/session.rs` — `Session`: one PTY (`portable-pty`), in the PTY host or in the app, and its grid (`alacritty_terminal`), with a reader and a writer thread.
  - `src/pty_host/` — Detached PTY host (Unix): `server.rs` (host process), `client.rs` (app side), `protocol.rs` (wire format), `replay.rs` (bounded output history).
  - `src/view.rs` — `TerminalView`: keyboard, IME, mouse, scrolling, selection, links. `src/element.rs` — Paints the visible grid. `src/boxes.rs`, `src/keys.rs`, `src/links.rs`, `src/wheel.rs` — Helpers.
  - `src/agent.rs`, `src/osc.rs`, `src/notifications.rs` — Per-tab agent state and desktop notifications.
  - `src/foreground.rs` — Which agent runs in a terminal, from its foreground process (macOS).
- **Behind the window**
  - `src/host.rs` — `Services` and `AppHandle` (folders, events to the window, hook server, messaging hub, `PtyManager`), and `async_runtime`, the single-worker Tokio runtime for background work.
  - `src/git.rs` — `git` CLI wrappers and porcelain parsers. `src/git_watcher.rs` — `notify`-based watchers (200ms debounce) that push branch/worktree changes instead of polling Git.
  - `src/agent_hooks.rs` — Agent status hooks: loopback HTTP hook server (also serving the `/msg/*` routes), the `orca-hook.sh` and `orca-lite-msg` scripts, `AGENT_SPECS` (Claude Code, Codex CLI, Antigravity CLI, Grok CLI) and install/uninstall into each agent's config.
  - `src/messaging.rs` — `MessagingHub`: tab registry, per-tab message queues, threads and target resolution for agent-to-agent messaging; `dispatch` writes deliveries off the async runtime.
  - `src/store.rs` — Shape of the saved state, and path normalization. `src/persist.rs` — Reads and writes it.
- **Around the crate:** `packaging/` (macOS script, Windows WiX template and icon), `bench/` (performance runs, macOS), `tests/` (macOS only: they drive a real window).

---

## Architecture & Performance Invariants

Preserve these invariants when making changes:

1. **PTY Output Never Goes Through the UI Thread**
   - The reader thread in `session.rs` parses bytes straight into the grid. It wakes the view at most once until the next frame clears `dirty`, so bursts need no batching.
   - Background tabs keep parsing but never call `cx.notify()`. Only the visible terminal is painted.
   - PTY writes and resizes can block, so they run on the session's writer thread.

2. **Short Locks**
   - `element.rs` holds the terminal lock only while it copies the visible cells.
   - `PtyManager` never holds its map lock across a PTY call: clone the `Arc<AgentPort>` first.

3. **Nothing Blocks the UI Thread**
   - Subprocesses and filesystem work run through `host::async_runtime::spawn_blocking` or GPUI's background executor.

4. **No Idle Work**
   - No polling timers. Git state is read when a worktree is selected, when the window gets focus, when an agent finishes, and when the watcher reports a change.
   - The "working" spinner moves 60 times a second (`ui::until_spin`), by request of the project's owner. Only while the window is active and an agent works, and only the panes with a spinner redraw: the terminal is a cached view, so whatever changes what it shows must notify it. Do not add other continuous animations.

5. **Single Sources of Truth**
   - **Shortcuts:** defined once in `src/shortcuts.rs`. Their ids are saved in users' state: do not rename them.
   - **Persistence:** `persist::Saver` is the only writer of `state.gpui.json`, and renames the file into place. `state.json` belongs to version 0.2 and earlier: it is only read, on the first run.
   - **App data folder and identifier:** `dev.arcadesunlabs.orca-lite`, and the MSI `UpgradeCode` in `packaging/windows.wxs`. Changing any of them breaks updates or loses the user's state.
   - **Paths & worktree layout:** normalize paths with `store::normalize_path_clean` so workspace keys match Git's output. The default worktree directory (`../<repo>.worktrees/<sanitized_branch>`) is owned by `git.rs` and exposed through `RepoInfo`.

6. **Terminals Outlive the App (Detached PTY Host, Unix)**
   - PTYs live in a separate process: a private copy of the app binary run with `--pty-host <dir>`, with one Unix socket connection per terminal. Dropping a `Session` detaches; only `Session::close` (closing a tab, or removing its worktree or project) ends the shell. The host exits 30s after its last terminal and client are gone.
   - A running host outlives app updates. Never change the wire format in place: bump `PROTOCOL_VERSION` and keep a way to reach the terminals of older hosts.
   - Launch policy (shell, env, cwd) stays in `session.rs`; the host stays thin. It keeps at most 1 MiB of raw output per terminal, plus the terminal modes set by whatever was dropped.
   - While `Replay::on` is set, history must not answer queries, ring, notify, or copy.
   - The host is the source of truth for which terminals are alive; the saved `terminalTabs` only add order, titles and the active tab. A terminal shown by another window is left to it.
   - Hook scripts read the current URL and token from `hooks/endpoints/<pty id>`, written by the window that shows the terminal, because terminals outlive the port in their environment.
   - If the host cannot run (and always on Windows), PTYs run inside the app and end with it. Tests and `ORCA_BENCH_TABS` runs do the same unless they ask for a host.

7. **Agent Status Comes From Hooks, Not From Parsing the Screen**
   - Each PTY gets `ORCA_LITE_HOOK_URL`, `ORCA_LITE_HOOK_TOKEN`, `ORCA_LITE_TAB_ID` and `ORCA_LITE_PTY_ID`. The agent CLI runs `orca-hook.sh` on its lifecycle events; the script POSTs to the loopback hook server, and `parse_hook_event` maps the event to `idle` / `working` / `waiting` / `done`.
   - Which agent a tab shows (its mark) also comes from the terminal's foreground process, so it is right before the first hook, without hooks, and after a restart. It is read off the UI thread and only after something that may start or end an agent (Enter, Ctrl+C/D/Z, a title from a tab with no known agent, a session's end, a terminal that connects): never poll it. It tells who runs, never the status. The one exception: when the shell is back in the foreground, the agent is gone, so its `working` or `waiting` is dropped.
   - The last status outlives the app next to the terminal's endpoint, in `hooks/endpoints/<pty id>.last`. The app writes it while it runs, and `orca-hook.sh` when the app cannot be reached. It is only read when a terminal is restored.
   - A tab still called "Terminal N" shows the title its agent gives the terminal. A name the user gave always wins; `TerminalView::label` decides, and only the user's name is saved.
   - Installing hooks into an agent's config is always an explicit user action (hooks modal). On startup, `sync_installed_hooks` only refreshes configs that already hold Orca Lite entries, and edits keep every hook the user wrote.
   - To support a new agent CLI, add an `AgentIntegrationSpec` to `AGENT_SPECS` (config path, events, format) and map any new event names in `parse_hook_event`, with unit tests. Prefer a file the agent merges on its own (e.g. `~/.grok/hooks/orca-lite.json`) over editing a shared config.
   - Some agents also load other vendors' hook files (Grok runs `~/.claude/settings.json` hooks). The script must report a session only under the agent that is really running it (see the `GROK_HOOK_EVENT` guard), or the tab gets duplicate, mislabeled events.

---

## Agent-to-Agent Messaging

Agents of different vendors running in Orca Lite tabs (Claude Code, Codex, Antigravity, Grok) can message each other within one project, with no cost while idle. Requirements: `openspec/specs/agent-messaging/spec.md`; design and decisions: `openspec/changes/archive/2026-12-21-agent-messaging/design.md`.

- **Command:** every Orca Lite terminal has `orca-lite-msg` on `PATH` (and its absolute path in `ORCA_LITE_MSG`): `list`, `send --to <tab id | agent name | tab title> <message>`, `open --agent <name> [--cwd <path>] [--command <program and flags>] [--title <name>] [message]`, `reply <message-id> <message>`, `--json`, `-` to read the message from stdin. It is a `sh` + `curl` script written next to `orca-hook.sh`, and it talks to the same loopback server and token (`POST /msg/list|send|open|reply`).
- **Registry and queues (`messaging.rs`):** Rust keeps, per tab, the PTY, workspace, title, agent and last hook status, plus a queue (max 20) and thread counts (max 10 messages per thread). The title and workspace arrive when `TerminalView::start` registers the PTY; renames and closes come from `Workspace`. `list` shows agent tabs in every open workspace. `send --to <agent name>` stays inside the sender's git project (main checkout and linked worktrees, `git::project_workspace_paths`) and opens a missing agent there. `send --to` a tab id or title can reach a tab in another project.
- **Delivery:** only while the target's hook status is `idle`/`done`; one message per turn end; the target is marked `working` right after a write. Written from Rust as bracketed paste, then Enter about 150 ms later, through `PtyManager::write_to_agent`, which refuses when the tab's shell (not an agent) holds the terminal foreground, so a stale status can never turn a message into shell commands. If the agent does not report the prompt as submitted within 2 s, Enter is written once more. The pause exists because Claude Code can absorb an Enter that arrives in the same write as the paste.
- **Opening missing agents:** `send --to <agent>` with no such tab in the project registers a *launching* tab in the hub (message queued on it, later sends reuse it) and emits `HostEvent::Launch`. `Workspace::launch` adds the tab without activating it and starts its PTY in the background with the agent's command typed in, and a toast tells the user. Only agents with installed hooks are opened. Claude Code, Codex CLI and Grok CLI get the queued message once `SessionStart` reports idle. Antigravity CLI has no `SessionStart`, so it starts with the message as its first prompt (`FirstMessage::AsInitialPrompt`): the hook server writes it to a `0600` file under `<hooks dir>/messages/` and types `agy -i "$(cat <file> && rm -f <file>)"`, because macOS cuts a line typed before the shell starts at 1024 bytes. `list` names the agents `send` can open. Design: `openspec/changes/archive/2026-12-21-antigravity-launch/design.md`.
- **Opening a chosen session:** `open --agent` always starts a new tab, even when that agent is already open. `--cwd` resolves to the worktree or folder root of any existing directory, including another repository; `--command` may only be a program name and flags (wrappers such as `claude-trilogo --dangerously-skip-permissions`); `--title` names the tab. An optional message is queued like `send`. If that project is not in the sidebar yet, the UI adds it without changing the active workspace.
- **Skill:** installing an agent's hooks also writes an English `orca-lite` skill (`SKILL_CONTENT` in `agent_hooks.rs`) to the folder where that agent reads user skills: Claude Code `~/.claude/skills` (profiles: `<profile>/skills`), Codex CLI `~/.agents/skills`, Grok CLI `~/.grok/skills`, Antigravity CLI `~/.gemini/config/skills`. App start refreshes it for every config holding Orca Lite hooks; removing the hooks removes it. Only a `SKILL.md` with the "Managed by Orca Lite" line is ever written or deleted, so a user's own `orca-lite` skill is safe. Update the skill whenever `orca-lite-msg` changes.
- **Safety:** control characters are stripped from bodies and titles; bodies over 64 KB are rejected (`413`), never cut; launch commands reject shell metacharacters; only processes holding the per-launch token (Orca Lite terminals) can send.

Rejected, and why:
- **Reading replies off the terminal screen:** each agent draws its replies differently and redraws them at will, so there is no reliable way to tell where a reply starts and ends.
- **MCP server for messaging:** agents only pull from MCP, so an idle agent never notices a new message and still has to be woken through its PTY; stdio MCP also costs one process per agent.
- **Headless subprocess (`<agent> -p`):** cold start on every message, no shared context, invisible to the user. Fine only for one-off tasks.
- **A2A protocol:** none of these CLIs speak it natively.

---

## Commands

```bash
# Run the app (add --release to judge performance)
cargo run

# Unit tests, plus the window tests on macOS
cargo test

# Lint and format
cargo clippy --all-targets -- -D warnings
cargo fmt

# Release script tests
node --test .github/scripts/release-version.test.mjs

# Installers, in target/bundle
packaging/macos.sh                                      # .app and .dmg
cargo build --release && cargo packager --release       # .msi (cargo install cargo-packager)
```

---

## Verification Before Finishing Any Change

1. Run `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`.
2. Run `cargo test` — add or update unit tests for the behavior you change. This also runs `tests/pty_host.rs` on Unix (the host as a real process) and, on macOS, `tests/visual.rs` (real shell and vim, drawn off screen; images in `target/visual`) and `tests/window.rs` (opens a window). CI only runs `cargo test --lib`.
3. Code behind `cfg(unix)` or `cfg(target_os = "macos")` is not even compiled on the other systems: CI checks macOS and Windows, so wait for both.
