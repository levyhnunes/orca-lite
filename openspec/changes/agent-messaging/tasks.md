# Tasks

## 1. Spike: pasted prompt delivery

- [x] 1.1 In a dev build, write `ESC[200~` + a short prompt + `ESC[201~` + `\r` into a tab running each of Claude Code, Codex CLI, Antigravity CLI, and Grok CLI (temporary debug command, not committed), and record in `design.md` which agents submit it as a prompt; if any agent leaves it unsent, update the delivery decision before continuing

## 2. Session start reported as idle

- [x] 2.1 In `src-tauri/src/agent_hooks.rs`, add `SessionStart` to the Claude Code, Codex CLI, and Grok CLI entries of `AGENT_SPECS` (confirm Codex supports it; drop it there if not) and map it to `Idle` in `parse_hook_event`; extend the per-agent parse tests and the `grok_install_writes_its_own_hook_file` test, and verify with `cargo test --manifest-path src-tauri/Cargo.toml`

## 3. Messaging hub: registry, queues, threads

- [x] 3.1 Create `src-tauri/src/messaging.rs` with `MessagingHub` (tab registry, per-tab `VecDeque` capped at 20, message/thread maps with the 10-message thread cap), target resolution (tab id → agent id/alias/name → title, same workspace, excludes sender, errors list candidates), and body sanitizing/size checks; add unit tests for resolution (unique, ambiguous, other workspace, no hooks), both caps, sanitizing, and reply to an unknown id or closed sender tab (`cargo test --manifest-path src-tauri/Cargo.toml`)
- [x] 3.2 Add the delivery step: on a status change to idle/done (or on enqueue for an idle target) pop one message under the hub lock, release it, mark the target `working`, and write the framed bracketed-paste text through `PtyManager` on `spawn_blocking` without holding the sessions map lock; add unit tests that a busy target receives nothing, an idle target receives exactly one message, and the framed text contains the id, sender, body, and reply command (`cargo test --manifest-path src-tauri/Cargo.toml`)
- [x] 3.3 Register `MessagingHub` as Tauri state in `src-tauri/src/lib.rs`, record tab → PTY in `pty_spawn`, and add `messaging_sync_tab(tab_id, workspace, title)` and `messaging_remove_tab(tab_id)` commands (dropping the closed tab's queue); verify with `cargo build --manifest-path src-tauri/Cargo.toml` (0 warnings)

## 4. Hook server routes and status feed

- [x] 4.1 In `agent_hooks.rs`, pass every parsed hook event (agent name + status) to `MessagingHub`, and add `POST /msg/list`, `/msg/send`, `/msg/reply` behind the existing token check, returning JSON results or 4xx errors; extend the loopback end-to-end tests to cover a send to an idle target, a rejected request without the token, and an ambiguous target (`cargo test --manifest-path src-tauri/Cargo.toml`)

## 5. `orca-lite-msg` command

- [x] 5.1 Add the `orca-lite-msg` POSIX `sh` + `curl` script (subcommands `list`, `send --to <target> <body>`, `reply <id> <body>`, `--help`, `--json`; reads the body from stdin when given `-`; clear error outside Orca Lite), written by `ensure_hook_script` next to `orca-hook.sh`; add a loopback test that runs the real script for `list`, `send`, and the outside-Orca-Lite error (`cargo test --manifest-path src-tauri/Cargo.toml`)
- [x] 5.2 In `pty_spawn`, prepend the script folder to `PATH` and set `ORCA_LITE_MSG`; verify in `pnpm tauri dev` that `orca-lite-msg --help` and `"$ORCA_LITE_MSG" --help` both run in a new tab

## 6. Frontend tab sync

- [x] 6.1 Send the tab title with `pty_spawn` (the workspace already goes as `cwd`), add typed wrappers in `src/lib/tauri.ts` for `messaging_set_tab_title` (called from `renameTab` through `terminalSessions.setTitle`) and `messaging_remove_tabs` (called from `terminalSessions.destroy`, which every tab removal goes through); no new subscriptions, no extra re-renders; verify with `pnpm build` (0 errors, 0 warnings)

## 7. Open missing agents

- [x] 7.1 In `messaging.rs`, when `send` targets an agent name with no tab, create a launching tab entry (queue kept across `register_pty`, resolvable by later sends) and return a launch request; reject Antigravity and agents whose hooks are not installed with explicit errors; add launchable agents to `list`; add unit tests for launch, the second send reusing the launching tab, both rejections, and `list` (`cargo test --manifest-path src-tauri/Cargo.toml`)
- [x] 7.2 In `agent_hooks.rs`, check installed hooks per agent from its config, run message requests on `spawn_blocking`, emit `agent-launch-requested`, and report the launch in the `send` response (text and JSON); extend the route tests (`cargo test --manifest-path src-tauri/Cargo.toml`)
- [x] 7.3 Add `initialInput` to `pty_spawn` (written right after spawn), `TerminalSessionManager.spawnDetached`, a store action that adds a tab without activating it, the `agent-launch-requested` listener in `App.tsx`, and the toast; verify with `pnpm build` (0 errors, 0 warnings)

## 8. Agent skill

- [x] 8.1 Add the English `orca-lite` skill content and `skills_dir_rel` to `AGENT_SPECS` in `agent_hooks.rs`; write it on `install_agent_hook`, remove it on `uninstall_agent_hook`, refresh it in `sync_installed_hooks`, and never touch a same-named skill without the Orca Lite marker; add unit tests for install, refresh of an existing install, uninstall, Claude profiles, and a user-written skill left alone (`cargo test --manifest-path src-tauri/Cargo.toml`)

## 9. Documentation

- [x] 9.1 Update `AGENTS.md`: describe `messaging.rs` in the layout, change the "Agent-to-Agent Messaging" section from "agreed design" to implemented behavior (including opening missing agents), and add a README feature line for `orca-lite-msg`; verify the documented commands match `orca-lite-msg --help`
- [x] 9.2 Document the `orca-lite` skill (locations per agent, managed marker) in `AGENTS.md` and README

## 10. Integration check

- [x] 10.1 In `pnpm tauri dev`, open Claude Code and Grok CLI tabs in one project with hooks installed, have Claude run `orca-lite-msg send --to grok "..."` while Grok is busy and then idle, have Grok reply, and confirm the reply reaches Claude only after Claude's turn ends; repeat with the target tab in the background; then close the Grok tab and confirm `send --to grok` opens a new one with a toast and delivers the message; finally, in a fresh Claude session, ask "ask grok via orca lite to review the README" without naming the command and confirm Claude uses the skill
- [x] 10.2 Run `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo build --manifest-path src-tauri/Cargo.toml` and confirm 0 errors and 0 warnings

## Workflow follow-up

- Archive the change after implementation is verified.
