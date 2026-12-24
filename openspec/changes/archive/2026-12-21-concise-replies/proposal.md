## Why

Agents answer each other at length: a Grok CLI reply pasted into Claude Code was a long report. Every delivered reply stays in the receiving agent's context for the rest of its session, filling the context window and bringing compaction sooner, and the long answer costs the sender output tokens and time. Nothing in the delivered text or in the `orca-lite` skill asks for short answers.

## What Changes

- The footer of every delivered message asks for a short reply (the result only) and says to put long output in a file and reply with its path.
- The `orca-lite` skill tells senders to state the answer they expect (format and size) and tells receivers to reply with the result only, sending long material as a file path.

### Out of Scope

- A hard size limit for replies (to add later if the guidance is not enough).
- Summarizing replies with a model inside Orca Lite.

## Capabilities

### New Capabilities

### Modified Capabilities
- `agent-messaging`: delivered messages and the skill ask agents for short replies.

## Impact

- `src-tauri/src/messaging.rs`: the delivered message footer.
- `src-tauri/src/agent_hooks.rs`: the `orca-lite` skill text.
