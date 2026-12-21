# Design

## Context

See `proposal.md` for motivation and `specs/agent-messaging/spec.md` for the required behavior.

Current state that shapes the approach:

- The loopback hook server (`agent_hooks.rs`) authenticates each POST with a per-launch token, turns it into an `AgentStatusEvent`, emits it to the UI, and keeps nothing. Agent state per tab lives only in the frontend store.
- `PtyManager` keys sessions by `ptyId`. `pty_spawn` receives `tab_id` but only exports it as `ORCA_LITE_TAB_ID`; Rust keeps no tab → PTY mapping.
- Tab title and workspace exist only in the frontend (`TerminalTab`). Titles default to `Terminal N` and can be renamed.
- Every Orca Lite PTY already carries `ORCA_LITE_HOOK_URL`, `ORCA_LITE_HOOK_TOKEN`, `ORCA_LITE_TAB_ID`, `ORCA_LITE_PTY_ID`, and `ORCA_LITE_HOOK_SCRIPT`.

```
 sender tab                        Rust                                target tab
 orca-lite-msg send  --POST-->  hook server --> messaging hub        
                                               | registry: tab -> {pty, workspace,
                                               |   title, agent, status}
                                               | queue per tab, threads
 hook events ------------------------------->  | on idle/done: pop 1, write PTY --> pasted prompt
 UI: tab created/renamed/closed --invoke---->  |
```

## Goals / Non-Goals

**Goals:**
- Zero cost while idle: no timers, no polling, no new processes or threads.
- Rust alone decides when to deliver, so delivery works for detached background tabs and needs no frontend round trip.
- Reuse the hook server, its token, and its script folder.

**Non-Goals:**
- A general RPC between agents (structured payloads, attachments, streaming).
- Status for agents without hooks (the frontend terminal heuristics stay UI-only).

## Decisions

### 1. A `MessagingHub` in Rust owns the registry and queues
New module `src-tauri/src/messaging.rs`, managed as Tauri state, holding behind one `Mutex`:
- `tabs: HashMap<TabId, TabEntry { pty_id, workspace, title, agent, status }>`
- `queues: HashMap<TabId, VecDeque<Message>>` (max 20 per tab)
- `messages: HashMap<MsgId, MessageMeta { thread_id, from_tab }>` and `threads: HashMap<ThreadId, u8>` (max 10)

Fed by: `pty_spawn` (tab → pty), the hook handler (agent name + status, after `parse_hook_event`), and a new `messaging_sync_tab` / `messaging_remove_tab` command pair from the frontend (title, workspace, close).

*Alternative:* keep status and titles in the frontend and route through it. Rejected: every delivery decision would need a Rust → JS → Rust round trip, and background tabs would depend on the webview being responsive.

### 2. Delivery writes to the PTY through `PtyManager`, outside the hub lock
On an idle/done hook event (or on `send` when the target is already idle), the hub pops one message under its lock, releases the lock, then clones the target's `Arc<PtySession>` and writes on `spawn_blocking`, following AGENTS.md invariant 4. The write is `ESC[200~` + text + `ESC[201~` + `\r`. After a write the hub sets the target's status to `working` itself, so a second queued message cannot be written before the agent's own `UserPromptSubmit` hook arrives.

*Alternative:* deliver all queued messages at once. Rejected: they would merge into one prompt or land mid-turn.

### 3. Message routes on the existing hook server
Add `POST /msg/list`, `/msg/send`, `/msg/reply` to the same listener, same `X-Orca-Token` and `X-Orca-Tab-Id` headers; the sender is always the tab in the header. Responses are small JSON (`list` results, `{ "id": "m_…" }`, or `{ "error": … }` with 4xx). The 64 KB body limit already enforced by the server matches the spec.

*Alternative:* a separate socket or MCP server. Rejected: a second listener and token for no gain; MCP cannot wake an idle agent.

### 4. `orca-lite-msg` is a POSIX `sh` + `curl` script
Written by `ensure_hook_script` next to `orca-hook.sh` (same rewrite-if-changed logic). `pty_spawn` prepends that folder to `PATH` and sets `ORCA_LITE_MSG` to the script's absolute path. Output is plain text for agents; `--json` is available. Same dependencies as the existing hook script (`sh`, `curl`).

*Alternative:* a Rust binary sidecar. Rejected for now: one more artifact to bundle and sign per platform. Windows support follows whatever the hook script supports today.

### 5. Target resolution
Among tabs with the same workspace as the sender, an agent known, and not the sender: exact tab id first, then case-insensitive agent id/alias/name, then exact title. Zero or several matches → error with candidates.

### 6. Session start counts as idle
Add `SessionStart` to the `AGENT_SPECS` event lists of Claude Code, Codex CLI, and Grok CLI, mapped to `Idle` in `parse_hook_event`. Antigravity has no equivalent event; a fresh Antigravity session becomes reachable after its first turn.

### 7. Delivered text format
```
[orca-lite] message m_7 from Claude Code (tab "Terminal 1"):
<body>
Reply with: orca-lite-msg reply m_7 "<your reply>"
```
Replies use the same frame with `reply to m_7`. Body sanitizing removes every C0 control byte except `\n` and `\t`, plus DEL and C1 controls.

## Risks / Trade-offs

- [An agent TUI treats the pasted text as unsent input instead of submitting it] → Spike first: verify bracketed paste + `\r` submits a prompt in Claude Code, Codex, Antigravity, and Grok before building the rest (task 1).
- [The user is typing in the target tab when a message is delivered] → Accepted for v1: the hook only knows the agent is idle, not that the input line is empty. Delivery text is self-contained, and bracketed paste keeps it as one block.
- [Hook status goes stale, e.g. an agent crashes without `Stop`/`SessionEnd`] → Messages stay queued and are dropped when the tab closes; `list` shows the last known status so the sender can see it.
- [The login shell profile resets `PATH`] → `ORCA_LITE_MSG` absolute path as fallback, mentioned in `--help` and in error output.
- [Codex `SessionStart` support differs from the documented hook set] → Verify during implementation; if missing, Codex behaves like Antigravity (reachable after the first turn).

Resource impact: one small `HashMap` registry and in-memory queues (bounded: 20 messages × 64 KB per tab worst case); no new threads, timers, or listeners; one IPC call per tab create/rename/close; no change to PTY streaming, `CoalesceBuffer`, WebGL, or DOM. AGENTS.md invariants 1–5 are unaffected; invariant 4 is followed for the delivery write.

## Migration Plan

No data migration. Existing hook installs pick up `SessionStart` through `sync_installed_hooks` on next launch. Rollback is reverting the change; the script files left on disk are inert without the server routes.
