# Proposal

## Why

Users run agent CLIs from different vendors (Claude Code, Codex CLI, Antigravity CLI, Grok CLI) side by side in Orca Lite tabs, but the agents cannot talk to each other: asking Grok to review what Claude wrote means copying text between tabs by hand. Orca Lite already knows each agent's state through its hook server, which is the hard part of safe message delivery, so it can route messages between tabs with no polling and no extra processes.

## What Changes

- Add an `orca-lite-msg` command, available in every Orca Lite terminal, that an agent runs to list the agent tabs of its project, send a message to one of them, and reply to a message it received.
- Keep a small in-memory tab registry in Rust (tab → PTY, project, title, agent, last hook status), fed by PTY spawn, hook events, and frontend notices on tab create/rename/close.
- Queue messages per target tab in Rust and deliver each one by writing it into the target's PTY (bracketed paste + Enter) only when the target agent is idle or done; otherwise deliver on the next idle/done hook event.
- Deliver replies to the sender tab the same way, threaded by message id, with a cap on exchanges per thread to stop endless agent ping-pong.
- When `send` names an agent (e.g. `grok`) that has no tab in the project, open a new tab in the sender's project running that agent, show a toast, and deliver the message once the agent is ready. Only agents with installed hooks and a session-start event (Claude Code, Codex CLI, Grok CLI) are opened this way; at most one such tab per agent and project is pending at a time.
- Install an English `orca-lite` skill into each agent's user skills folder whenever Orca Lite hooks are installed for it (and refresh it at app start for existing installs), so an agent knows `orca-lite-msg` as soon as the user mentions Orca Lite or another agent. Removing the hooks removes the skill. A user-written skill with the same name is never touched.
- Report a freshly started agent session as idle by adding the `SessionStart` hook event for agents that support it (Claude Code, Codex CLI, Grok CLI), so it can receive a first message.
- Strip control characters from message bodies before writing them into a terminal, and limit body size.

### Out of Scope

- Sending messages from the UI (selecting text or a "send to tab" action); the queue is designed so this can be added later.
- Messaging across projects or worktrees other than the sender's own workspace.
- Delivering to tabs whose agent has no installed hooks, or to plain shells.
- Opening Antigravity CLI automatically (it has no session-start event, so Orca Lite cannot tell when a new session is ready).
- Asking the user to confirm before an agent is opened; the toast and the visible new tab are the notice.
- Persisting queued messages across app restarts.
- Reading replies from the terminal screen, MCP-based messaging, headless agent subprocesses, and the A2A protocol (see `AGENTS.md`).

## Capabilities

### New Capabilities
- `agent-messaging`: Agent-initiated messaging between agent tabs of the same project: discovery, addressing, queued delivery gated by agent status, replies, and safety limits.

### Modified Capabilities

## Impact

- `src-tauri/src/agent_hooks.rs`: new message routes on the existing loopback hook server, `SessionStart` event specs and mapping, the `orca-lite-msg` script written next to `orca-hook.sh`.
- New Rust module for the tab registry and message queues; `src-tauri/src/pty.rs` gains access to a PTY's writer by tab and records tab → PTY on spawn, and adds the script folder to `PATH` plus `ORCA_LITE_MSG` in the PTY environment.
- `src-tauri/src/lib.rs`: new Tauri command(s) for the frontend to sync tab title/workspace and tab close.
- `src/store/useAppStore.ts` / `src/lib/tauri.ts` / `src/lib/terminalSessions.ts`: send tab metadata to Rust on spawn, rename, and close; create a background tab that starts its PTY without being shown when Rust asks to open an agent; show the toast.
- `src/App.tsx`: listen for the agent-launch event.
- `AGENTS.md`: mark the messaging design as implemented and document the new module.
