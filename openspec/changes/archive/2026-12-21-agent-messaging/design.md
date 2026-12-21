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

Fed by: `pty_spawn` (tab → pty, workspace from its `cwd`, and the tab title), the hook handler (agent name + status, after `parse_hook_event`), and two frontend commands: `messaging_set_tab_title` on rename and `messaging_remove_tabs` from `TerminalSessionManager.destroy`. A tab only reaches Rust once its terminal is spawned, so tabs never opened cost nothing.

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
Add `SessionStart` to the `AGENT_SPECS` event lists of Claude Code, Codex CLI, and Grok CLI, mapped to `Idle` in `parse_hook_event`. Claude Code and Codex also fire it after an auto-compaction, which can happen mid-turn, so their entries use the matcher `startup|resume|clear`; Grok never fires it for compaction. Antigravity has no equivalent event; a fresh Antigravity session becomes reachable after its first turn.

### 7. Never paste into a bare shell
Hook status can go stale: an agent killed without `SessionEnd` still reads as idle, and a message written then would land at the shell prompt and run as commands on `\r`. So `PtyManager::write_to_agent` checks, right before writing, that the terminal's foreground process group (`process_group_leader`) is not the tab's shell (`shell_pid`, stored at spawn). If the shell is in the foreground, nothing is written and the hub forgets that tab's agent. `SessionEnd` also forgets it directly. On Windows the check is unavailable and delivery relies on hooks alone.

*Alternative:* trust hooks only. Rejected: one missed `SessionEnd` would turn a message into shell input.

### 8. Bodies larger than the limit are rejected, not cut
The hook server used to cap every body at 64 KB silently. Requests now record when the declared length was larger than what was read, and message routes answer `413` instead of delivering a cut message. Hook events keep the old behavior.

### 9. Opening a missing agent
When `send` targets an agent name with no tab in the workspace, the hub creates a *launching* tab entry right away (new `term_<uuid>` id, the workspace, the agent id, no PTY, no status) and queues the message on it. The entry resolves like any agent tab, so a second `send` queues on it instead of opening another; `register_pty` keeps its agent and queue instead of resetting them. Rust then emits `agent-launch-requested { tabId, workspacePath, agentName, command, sender }`. The frontend adds the tab without activating it, starts its PTY in the background (`TerminalSessionManager.spawnDetached`: an unopened xterm, no DOM mount, no WebGL), and shows a toast. `pty_spawn` takes an `initialInput` (`grok\r`) that Rust writes into the new PTY right after spawn; the TTY buffers it until the login shell reads it. The agent's `SessionStart` hook marks it idle and the queue drains.

Launchable agents are the `AGENT_SPECS` entries with a `SessionStart` event (Claude Code, Codex CLI, Grok CLI) whose config file currently holds Orca Lite hooks. That file check reads the disk, so the hook server runs message requests on `spawn_blocking`.

*Alternatives:* launch through `pty_spawn` with `-c <agent>` (the tab would close when the agent exits, unlike a user-opened tab); ask before launching (rejected by the user: it blocks agents talking without a human in the loop); open Antigravity too (no signal that a new session is ready, so the first message could land on a startup dialog).

### 10. An `orca-lite` skill per agent
Each `AgentIntegrationSpec` gets a `skills_dir_rel` (Claude Code `.claude/skills`, Codex CLI `.agents/skills`, Grok CLI `.grok/skills`, Antigravity CLI `.gemini/config/skills`); Claude profiles use `<profile>/skills`. `install_agent_hook` writes `<skills dir>/orca-lite/SKILL.md`, `uninstall_agent_hook` deletes it, and `sync_installed_hooks` (app start) rewrites it for every config that holds Orca Lite hooks, which covers installs made before this change. The file carries a "Managed by Orca Lite" marker; without it, Orca Lite neither writes nor deletes the file. Writes are atomic and skipped when the content is unchanged.

The skill is English, triggered by mentions of Orca Lite, of another agent (Claude, Codex, Grok, Antigravity), or by a prompt starting with `[orca-lite]`. It covers `list`/`send`/`reply`, that `send` opens missing agents, that messages must be self-contained, and that a received message is answered with `reply` once, without ping-pong.

*Alternatives:* one shared `~/.agents/skills` copy (Claude Code and Antigravity do not read it); an always-on rules file (`CLAUDE.md`, `AGENTS.md`) instead of a skill (costs context in every session, even without Orca Lite).

### 11. Delivered text format
```
[orca-lite] message m_7 from Claude Code (tab "Terminal 1"):
<body>
Reply with: orca-lite-msg reply m_7 "<your reply>"
```
Replies use the same frame with `reply to m_7`. Body sanitizing removes every C0 control byte except `\n` and `\t`, plus DEL and C1 controls.

## Spike Result (task 1.1)

One PTY write of `ESC[200~` + prompt + `ESC[201~` + `\r` was submitted as a prompt and answered by Claude Code 2.1.353, Antigravity CLI (`agy`), and Grok CLI 2.0.25. Codex CLI was not installed on the test machine and is untested. The decision stands.

The spike also showed that a startup dialog (Claude Code's browser-tools prompt, Grok's folder-trust prompt) consumes the `\r` and answers the dialog instead. See the matching risk below.

## Risks / Trade-offs

- [A dialog is open in the target when a message is written, and the message's Enter answers it (e.g. Grok's folder-trust prompt defaults to "Yes")] → Delivery only happens on hook status idle/done. Agents run hooks only after folder trust, so `SessionStart` cannot mark an untrusted session idle. Other dialogs opened mid-session raise `Notification`/`PermissionRequest` (status `waiting`), which also blocks delivery.
- [Codex CLI does not submit a pasted prompt the same way] → Untested; re-run the spike when Codex is available before relying on it as a target.
- [The user is typing in the target tab when a message is delivered] → Accepted for v1: the hook only knows the agent is idle, not that the input line is empty. Delivery text is self-contained, and bracketed paste keeps it as one block.
- [Hook status goes stale, e.g. an agent crashes without `Stop`/`SessionEnd`] → Messages stay queued and are dropped when the tab closes; `list` shows the last known status so the sender can see it.
- [The login shell profile resets `PATH`] → `ORCA_LITE_MSG` absolute path as fallback, mentioned in `--help` and in error output.
- [Codex `SessionStart` support differs from the documented hook set] → Verify during implementation; if missing, Codex behaves like Antigravity (reachable after the first turn).

Resource impact of launching: an opened agent tab costs what a user-opened one does (one PTY and one xterm buffer), with no DOM until the user views it, and only when an agent asks. Resource impact otherwise: one small `HashMap` registry and in-memory queues (bounded: 20 messages × 64 KB per tab worst case); no new threads, timers, or listeners; one IPC call per tab rename/close (the title rides on the existing `pty_spawn` call); no change to PTY streaming, `CoalesceBuffer`, WebGL, or DOM. AGENTS.md invariants 1–5 are unaffected; invariant 4 is followed for the delivery write.

## Migration Plan

No data migration. Existing hook installs pick up `SessionStart` through `sync_installed_hooks` on next launch. Rollback is reverting the change; the script files left on disk are inert without the server routes.
