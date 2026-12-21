## MODIFIED Requirements

### Requirement: Open a missing agent on send
When `send` names an agent (by agent id, alias, or name) that has no tab in the sender's workspace, the system SHALL open a new tab in that workspace running the agent's own command and deliver the message to it. This SHALL apply only to agents with installed Orca Lite hooks. For agents that report session start (Claude Code, Codex CLI, Grok CLI), the message SHALL be queued and delivered once the agent reports it is ready.

#### Scenario: Grok is not open
- **GIVEN** Grok CLI hooks are installed and no Grok CLI tab exists in the sender's workspace
- **WHEN** the sender runs `orca-lite-msg send --to grok "review pty.rs"`
- **THEN** a new tab running `grok` opens in that workspace, the command prints that the agent is being opened and the message id, and the message is delivered when Grok reports its session started

#### Scenario: Antigravity is not open
- **GIVEN** Antigravity CLI hooks are installed and no Antigravity CLI tab exists in the sender's workspace
- **WHEN** the sender runs `orca-lite-msg send --to agy "review pty.rs"`
- **THEN** a new tab opens in that workspace running `agy -i` with the framed message as its first prompt, and the command prints that the agent is being opened and the message id

#### Scenario: Agent hooks not installed
- **GIVEN** Codex CLI hooks are not installed
- **WHEN** the sender runs `orca-lite-msg send --to codex "hi"`
- **THEN** no tab is opened and the command exits with a non-zero status saying the agent's hooks must be installed first

#### Scenario: Target given as a tab title or id
- **WHEN** the target is not an agent name and matches no tab
- **THEN** no tab is opened and the command fails as for any unknown target

### Requirement: List shows agents that can be opened
The `list` subcommand SHALL also name the agents that are not open in the sender's workspace but that `send` can open, including Antigravity CLI when its hooks are installed.

#### Scenario: Grok can be opened
- **GIVEN** Grok CLI hooks are installed and no Grok CLI tab is open in the workspace
- **WHEN** an agent runs `orca-lite-msg list`
- **THEN** the output says Grok CLI is not open and that `send --to grok` opens it

#### Scenario: Antigravity can be opened
- **GIVEN** Antigravity CLI hooks are installed and no Antigravity CLI tab is open in the workspace
- **WHEN** an agent runs `orca-lite-msg list`
- **THEN** the output says Antigravity CLI is not open and that `send --to antigravity` opens it

## ADDED Requirements

### Requirement: Antigravity opens with the message as its first prompt
Antigravity CLI does not report session start, so when `send` opens it the system SHALL pass the message as the first prompt of the new session (`agy -i`) and SHALL queue later messages for delivery when its turns end.

#### Scenario: Long first prompt
- **GIVEN** no Antigravity CLI tab exists in the sender's workspace
- **WHEN** the sender sends a 10 KB message to `antigravity`
- **THEN** the line typed into the new tab is short and the whole message reaches `agy` uncut

#### Scenario: Second message before the first turn ends
- **GIVEN** a send just opened an Antigravity CLI tab with its message as the first prompt
- **WHEN** the sender sends another message to `antigravity`
- **THEN** no second tab opens, and the message is delivered after Antigravity's first turn ends
