## 1. Launch modes

- [x] 1.1 Add `AgentLaunch` (`command`, `first_message`) to `AGENT_SPECS` in `agent_hooks.rs` (`claude`, `codex`, `grok` after session start; `agy -i` for Antigravity) and derive launchable agents from it; remove the "cannot be opened" error

## 2. First prompt

- [x] 2.1 In `messaging.rs`, for a first-prompt agent, hand the framed first message to the caller instead of queueing it; add unit tests for the Antigravity launch, a second send queuing on its tab and draining after its first `Stop`, and `list` offering Antigravity (`cargo test --manifest-path src-tauri/Cargo.toml`)
- [x] 2.2 In the message route, write the first prompt to a private file under `<hooks dir>/messages/`, build the typed line from the agent's command, and delete stale files at app start; test that a long message survives the file and that the typed line stays short (`cargo test --manifest-path src-tauri/Cargo.toml`)

## 3. Texts and docs

- [x] 3.1 Update `orca-lite-msg --help`, the `orca-lite` skill, `AGENTS.md` and `README.md` so they say Antigravity opens automatically

## 4. Verification

- [x] 4.1 Run `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo build --manifest-path src-tauri/Cargo.toml` and confirm 0 errors and 0 warnings
- [ ] 4.2 In `pnpm tauri dev`, with no Antigravity tab open, have Claude run `orca-lite-msg send --to agy "..."` and confirm a background `agy` tab opens with the message as its first prompt and that its reply reaches Claude
