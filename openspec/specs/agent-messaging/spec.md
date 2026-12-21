# agent-messaging Specification

## Purpose

Lets agent CLIs running in Orca Lite tabs of the same project send messages to each other and reply, with delivery that never interrupts an agent in the middle of a turn.

## Requirements

### Requirement: Messaging command available in every terminal
The system SHALL make an `orca-lite-msg` command available to every process started inside an Orca Lite terminal, by name on `PATH` and by absolute path in the `ORCA_LITE_MSG` environment variable. The command SHALL describe its usage when run with `--help`.

#### Scenario: Agent runs the command by name
- **WHEN** an agent's shell tool inside an Orca Lite terminal runs `orca-lite-msg --help`
- **THEN** the command prints its subcommands (`list`, `send`, `reply`) and exits successfully

#### Scenario: Shell profile rewrites PATH
- **GIVEN** the user's login shell profile replaces `PATH`
- **WHEN** a process runs `"$ORCA_LITE_MSG" --help`
- **THEN** the command still runs

#### Scenario: Command used outside Orca Lite
- **WHEN** the command runs in a terminal not started by Orca Lite
- **THEN** it exits with a non-zero status and an error saying it only works inside Orca Lite

### Requirement: List agent tabs of the sender's project
The `list` subcommand SHALL print the agent tabs of the sender's own workspace, other than the sender, with each tab's id, title, agent name, and current status. Tabs without a known agent SHALL NOT be listed.

#### Scenario: Two agents in the same project
- **GIVEN** a Claude Code tab and a Grok CLI tab are open in the same workspace
- **WHEN** the Claude Code agent runs `orca-lite-msg list`
- **THEN** the output lists the Grok CLI tab with its id, title, agent name, and status, and does not list the sender

#### Scenario: Agent in another project
- **GIVEN** a Grok CLI tab is open in a different workspace
- **WHEN** an agent runs `orca-lite-msg list`
- **THEN** that tab is not listed

### Requirement: Address a target tab
The `send` subcommand SHALL accept a target given as a tab id, an agent name, or a tab title, resolved only among the tabs `list` would show. When the target matches no tab or more than one tab, the command SHALL fail without queuing anything and print the matching candidates, if any.

#### Scenario: Unique agent name
- **GIVEN** exactly one Grok CLI tab exists in the sender's workspace
- **WHEN** the sender runs `orca-lite-msg send --to grok "review pty.rs"`
- **THEN** the message is accepted for that tab and the command prints the new message id

#### Scenario: Ambiguous agent name
- **GIVEN** two Grok CLI tabs exist in the sender's workspace
- **WHEN** the sender runs `orca-lite-msg send --to grok "review pty.rs"`
- **THEN** the command exits with a non-zero status, lists both tabs with their ids, and nothing is queued

#### Scenario: Target without agent hooks
- **WHEN** the sender targets a tab that runs a plain shell or an agent without installed hooks
- **THEN** the command exits with a non-zero status explaining that the target cannot receive messages

### Requirement: Deliver only to an idle agent
The system SHALL write a message into the target tab's terminal only while the target agent's status is idle or done. Messages for a busy or waiting agent SHALL be queued and delivered in order once the agent becomes idle or done.

#### Scenario: Target is idle
- **GIVEN** the target agent's status is idle
- **WHEN** a message is sent to it
- **THEN** the message is written into the target terminal as a pasted prompt and submitted

#### Scenario: Target is working
- **GIVEN** the target agent is in the middle of a turn
- **WHEN** a message is sent to it
- **THEN** nothing is written into the target terminal until the agent reports the end of its turn, and then the message is delivered

#### Scenario: Several queued messages
- **GIVEN** two messages are queued for a busy target
- **WHEN** the target becomes idle
- **THEN** only the first message is delivered, and the second waits for the next time the target becomes idle

#### Scenario: Target tab closes
- **WHEN** the target tab closes while messages are queued for it
- **THEN** its queued messages are dropped

### Requirement: Delivered message identifies sender and reply path
A delivered message SHALL include the message id, the sender's agent name and tab title, the message body, the exact command to reply, and a short instruction to keep the reply brief and to send long output as a file path.

#### Scenario: Message text seen by the target
- **WHEN** a message from the Claude Code tab "Terminal 1" is delivered
- **THEN** the target receives text that names Claude Code and "Terminal 1", contains the body, and shows `orca-lite-msg reply <message-id> "..."`

#### Scenario: Reply length guidance
- **WHEN** any message or reply is delivered
- **THEN** its last lines ask for a short answer with the result only, and say that long output goes in a file whose path is sent instead

### Requirement: Reply to a received message
The `reply` subcommand SHALL deliver its body to the tab that sent the referenced message, under the same delivery rules as `send`. A reply SHALL fail when the message id is unknown or when the original sender's tab no longer exists.

#### Scenario: Agent replies
- **GIVEN** Grok CLI received message `m_7` from a Claude Code tab
- **WHEN** Grok runs `orca-lite-msg reply m_7 "found two issues"`
- **THEN** the reply is delivered to the Claude Code tab once that agent is idle or done

#### Scenario: Sender tab closed
- **GIVEN** the tab that sent `m_7` was closed
- **WHEN** an agent runs `orca-lite-msg reply m_7 "..."`
- **THEN** the command exits with a non-zero status and nothing is queued

### Requirement: Limit exchanges to prevent endless loops
The system SHALL allow at most 10 messages in one thread (the first message and the replies that follow it) and at most 20 queued messages per target tab. A `send` or `reply` past either limit SHALL fail with an explanatory error.

#### Scenario: Thread reaches its limit
- **GIVEN** a thread already holds 10 messages
- **WHEN** either agent runs `orca-lite-msg reply` on it
- **THEN** the command exits with a non-zero status saying the thread limit was reached

#### Scenario: Target queue is full
- **GIVEN** 20 messages are queued for a tab
- **WHEN** another message is sent to it
- **THEN** the command exits with a non-zero status and the message is not queued

### Requirement: Sanitize and bound message bodies
The system SHALL remove control characters other than newline and tab from a message body before writing it into a terminal, and SHALL reject bodies that are empty or larger than 64 KB.

#### Scenario: Body contains escape sequences
- **WHEN** a body contains an ESC byte or other control characters
- **THEN** they are removed and cannot trigger key presses or terminal commands in the target

#### Scenario: Body too large
- **WHEN** a body is larger than 64 KB
- **THEN** the command exits with a non-zero status and nothing is queued

### Requirement: Only Orca Lite terminals can message
The system SHALL accept list, send, and reply requests only when they carry the per-launch secret token that Orca Lite places in its own terminals' environment.

#### Scenario: Request without the token
- **WHEN** a local process posts a send request without the correct token
- **THEN** the request is rejected and nothing is queued

### Requirement: Newly started agent sessions are reachable
For agents whose CLI reports a session-start event (Claude Code, Codex CLI, Grok CLI), the system SHALL treat a newly started agent session as idle, so it can receive a message before its first turn.

#### Scenario: Fresh Grok session
- **GIVEN** Grok CLI hooks are installed and the user just started `grok` in a tab
- **WHEN** another agent sends it a message before Grok has run any turn
- **THEN** the message is delivered without waiting for a first turn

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

### Requirement: One pending opened tab per agent and project
A tab opened by `send` SHALL be the target of later messages to the same agent in that workspace, even before the agent is ready, so repeated sends never open more than one tab for that agent.

#### Scenario: Two sends before Grok is ready
- **GIVEN** a send just opened a Grok CLI tab that has not reported yet
- **WHEN** the sender sends another message to `grok`
- **THEN** no second tab opens, and both messages are delivered to the opened tab in order, one per turn end

### Requirement: The user is told when an agent opens a tab
The system SHALL show a toast naming the opened agent and the sender when `send` opens a tab, and SHALL NOT move the user's focus to the new tab.

#### Scenario: Toast on launch
- **WHEN** a Claude Code agent's send opens a Grok CLI tab
- **THEN** a toast says that Grok CLI was opened in a new tab for a message from Claude Code, and the currently active tab stays active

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
