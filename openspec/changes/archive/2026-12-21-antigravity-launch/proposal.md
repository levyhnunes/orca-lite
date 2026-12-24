## Why

`orca-lite-msg send --to antigravity` refuses when no Antigravity CLI tab is open, so the user has to open `agy` by hand and let it answer once before other agents can reach it. Claude Code, Codex CLI and Grok CLI are opened automatically because they report `SessionStart`; Antigravity has no such event. Its CLI does accept a first prompt on the command line (`agy -i "<prompt>"`), which removes the need to know when a new session is ready.

## What Changes

- `send` to Antigravity with no tab in the project opens `agy` in a background tab, passing the message as its first prompt with `-i`. Later messages queue on that tab and are delivered when its turns end, as for any agent.
- Each agent gets its own launch command (`claude`, `codex`, `grok`, `agy`) instead of reusing its id: the id `antigravity` is not a command.
- The message reaches `agy` through a private temporary file read by command substitution (`agy -i "$(cat <file> && rm -f <file>)"`), so the typed line stays short. macOS cuts lines typed into a terminal before the shell starts at 1024 bytes.
- `list`, `orca-lite-msg --help`, the `orca-lite` skill and the docs name Antigravity as an agent `send` can open.

### Out of Scope

- Opening agents whose Orca Lite hooks are not installed (unchanged).

## Capabilities

### New Capabilities

### Modified Capabilities
- `agent-messaging`: Antigravity CLI joins the agents `send` can open, through a first prompt instead of a session-start signal.

## Impact

- `src-tauri/src/agent_hooks.rs`: per-agent launch command and first-message mode in `AGENT_SPECS`; the message route writes the first-prompt file and builds the typed command; skill and `--help` text.
- `src-tauri/src/messaging.rs`: a launch for a first-prompt agent takes the message out of the queue and hands it to the caller.
- `AGENTS.md`, `README.md`.
