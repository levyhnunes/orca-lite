## MODIFIED Requirements

### Requirement: Delivered message identifies sender and reply path
A delivered message SHALL include the message id, the sender's agent name and tab title, the message body, the exact command to reply, and a short instruction to keep the reply brief and to send long output as a file path.

#### Scenario: Message text seen by the target
- **WHEN** a message from the Claude Code tab "Terminal 1" is delivered
- **THEN** the target receives text that names Claude Code and "Terminal 1", contains the body, and shows `orca-lite-msg reply <message-id> "..."`

#### Scenario: Reply length guidance
- **WHEN** any message or reply is delivered
- **THEN** its last lines ask for a short answer with the result only, and say that long output goes in a file whose path is sent instead

### Requirement: Agents learn messaging from an installed skill
When Orca Lite hooks are installed for an agent, the system SHALL also install an English skill named `orca-lite` in that agent's user skills folder that explains `orca-lite-msg`, how to answer received messages, and how to keep messages and replies short. The system SHALL refresh that skill at app start for every agent whose hooks are installed, and SHALL remove it when the hooks are removed. A skill named `orca-lite` that Orca Lite did not write SHALL NOT be overwritten or removed.

#### Scenario: Hooks installed for Grok
- **WHEN** the user installs Grok CLI hooks from Orca Lite
- **THEN** `~/.grok/skills/orca-lite/SKILL.md` exists and describes `list`, `send`, and `reply`

#### Scenario: Skill asks for short exchanges
- **WHEN** an agent reads the `orca-lite` skill
- **THEN** it tells senders to state the answer they expect, and receivers to reply with the result only and send long output as a file path

#### Scenario: Existing install gets the skill
- **GIVEN** Claude Code hooks were installed by an earlier Orca Lite version without the skill
- **WHEN** Orca Lite starts
- **THEN** `~/.claude/skills/orca-lite/SKILL.md` is created

#### Scenario: Hooks removed
- **WHEN** the user removes Codex CLI hooks from Orca Lite
- **THEN** the Orca Lite-written `orca-lite` skill is removed from Codex's skills folder

#### Scenario: User's own skill with the same name
- **GIVEN** `~/.claude/skills/orca-lite/SKILL.md` was written by the user, not by Orca Lite
- **WHEN** hooks are installed or removed, or Orca Lite starts
- **THEN** that file is left unchanged
