## Context

`send` opens a missing agent by registering a *launching* tab in `MessagingHub`, queuing the message on it, and asking the frontend to start the tab's PTY with `<agent id>\r` typed in. The queue drains when the agent's `SessionStart` hook reports idle. Antigravity CLI has no `SessionStart`, and its id (`antigravity`) is not its command (`agy`).

## Goals / Non-Goals

**Goals:** open Antigravity on `send` like the other agents; type the right command for every agent.

**Non-Goals:** detecting when an Antigravity session is ready by other means (screen reading, timers).

## Decisions

### 1. A launch mode per agent
`AgentIntegrationSpec` gains `launch: Option<AgentLaunch { command, first_message }>`, where `first_message` is `AfterSessionStart` (Claude Code, Codex CLI, Grok CLI) or `AsInitialPrompt { flag: "-i" }` (Antigravity CLI). Launchable agents are those with `launch` set, instead of those with a `SessionStart` event.

*Alternative:* map `antigravity` to `agy` in the frontend (spreads agent knowledge across two layers).

### 2. The first message rides on the command line
For `AsInitialPrompt`, the hub does not queue the first message: it returns its framed text (header, body and reply hint, without bracketed-paste markers or Enter) in the launch request. Later messages queue on the launching tab; the agent's first `Stop` marks it done, which clears `launching` and drains the queue one message per turn.

### 3. Through a private file, not the typed line
The frontend types the launch line into the PTY before the login shell runs, while the terminal is in canonical mode, where macOS cuts a line at 1024 bytes (`MAX_CANON`). The message route therefore writes the text to `<hooks dir>/messages/<message id>.txt` (folder `0700`, file `0600`, on the blocking thread) and the typed line becomes `agy -i "$(cat '<file>' && rm -f '<file>')"`. Inside double quotes the substituted text is not expanded again, so the message cannot run shell code. Files left by a tab that never started are deleted at app start.

*Alternatives:* type the message itself (cut at 1024 bytes); pass it through an environment variable of `pty_spawn` (needs a new IPC field and leaks into every child of that shell).

## Risks / Trade-offs

- [`agy` shows a dialog before running the first prompt] → the prompt waits behind it on screen, visible to the user; nothing is typed into the dialog.
- [The user's shell is not POSIX-like] → `$(...)` and `&&` work in zsh, bash and fish 3.4+, the shells Orca Lite users run.
