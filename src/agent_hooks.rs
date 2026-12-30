use crate::host::{async_runtime, AppHandle};
use crate::messaging::{self, MessagingHub, MsgError};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::net::TcpListener as StdTcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const HOOK_SCRIPT_FILENAME: &str = "orca-hook.sh";
/// Agent messaging command, written next to the hook script; its folder joins `PATH`.
#[cfg(unix)]
pub const MSG_SCRIPT_FILENAME: &str = "orca-lite-msg";
/// One file per terminal of the PTY host, with the URL and token to report to. The window
/// that shows the terminal writes it, so two running apps never take each other's reports.
const ENDPOINTS_DIR: &str = if cfg!(debug_assertions) {
    "endpoints-dev"
} else {
    "endpoints"
};
const MAX_HTTP_BYTES: usize = 81_920;
const MAX_BODY_BYTES: usize = 65_536;
const MAX_MESSAGE_CHARS: usize = 120;
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(unix)]
const HOOK_SCRIPT_CONTENT: &str = r#"#!/bin/sh
# Orca Lite agent status hook (auto-managed)
PATH="${PATH:-/usr/bin:/bin}:/usr/bin"
AGENT=""
EVENT=""
STATE=""
JSON_OUT=""
PAYLOAD_ARG=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --agent)
      if [ "$#" -ge 2 ]; then AGENT="$2"; shift 2; else shift 1; fi
      ;;
    --event)
      if [ "$#" -ge 2 ]; then EVENT="$2"; shift 2; else shift 1; fi
      ;;
    --state)
      if [ "$#" -ge 2 ]; then STATE="$2"; shift 2; else shift 1; fi
      ;;
    --json)
      JSON_OUT='{}'
      shift 1
      ;;
    --json-stop)
      JSON_OUT='{"decision":""}'
      shift 1
      ;;
    *)
      PAYLOAD_ARG="$1"
      shift 1
      ;;
  esac
done

# Terminals outlive the app, and each launch listens on a new port: the window that shows this
# terminal keeps its address in this file.
if [ -n "${ORCA_LITE_HOOK_ENDPOINT-}" ]; then
  ORCA_LITE_HOOK_URL=""
  ORCA_LITE_HOOK_TOKEN=""
  if [ -r "$ORCA_LITE_HOOK_ENDPOINT" ]; then
    {
      IFS= read -r ORCA_LITE_HOOK_URL
      IFS= read -r ORCA_LITE_HOOK_TOKEN
    } < "$ORCA_LITE_HOOK_ENDPOINT"
  fi
fi

# Grok also runs the hooks in ~/.claude/settings.json; only its own entries report a Grok session.
if [ -n "${GROK_HOOK_EVENT-}" ] && [ "$AGENT" != "grok" ]; then
  [ -n "$JSON_OUT" ] && printf '%s\n' "$JSON_OUT"
  exit 0
fi

# Neither an app to report to, nor a file to leave the news in.
if [ -z "$ORCA_LITE_TAB_ID" ] ||
  { [ -z "${ORCA_LITE_HOOK_ENDPOINT-}" ] && { [ -z "$ORCA_LITE_HOOK_URL" ] || [ -z "$ORCA_LITE_HOOK_TOKEN" ]; }; }; then
  [ -n "$JSON_OUT" ] && printf '%s\n' "$JSON_OUT"
  exit 0
fi

post_hook() {
  [ -n "$ORCA_LITE_HOOK_URL" ] && [ -n "$ORCA_LITE_HOOK_TOKEN" ] || return 1
  curl -fsS --noproxy '*' --max-time 1 -X POST \
    -H "Expect:" \
    -H "Content-Type: application/json" \
    -H "X-Orca-Token: $ORCA_LITE_HOOK_TOKEN" \
    -H "X-Orca-Tab-Id: $ORCA_LITE_TAB_ID" \
    -H "X-Orca-Pty-Id: ${ORCA_LITE_PTY_ID-}" \
    -H "X-Orca-Agent: $AGENT" \
    -H "X-Orca-Event: $EVENT" \
    -H "X-Orca-State: $STATE" \
    --data-binary @- \
    "$ORCA_LITE_HOOK_URL" >/dev/null 2>&1
}

# The app is closed: it reads this when it shows the terminal again. What a tool printed is
# not needed for that, and stays off the disk.
leave_news() {
  case "$EVENT" in PostToolUse*) PAYLOAD='{}' ;; esac
  LAST="$ORCA_LITE_HOOK_ENDPOINT.last"
  (
    umask 077
    printf '%s\n%s\n%s\n%s' "$AGENT" "$EVENT" "$STATE" "$PAYLOAD" > "$LAST.$$" &&
      mv -f "$LAST.$$" "$LAST"
  ) 2>/dev/null
}

if [ -n "$PAYLOAD_ARG" ]; then
  PAYLOAD="$PAYLOAD_ARG"
elif [ ! -t 0 ]; then
  PAYLOAD="$(cat)"
else
  PAYLOAD='{}'
fi

if ! printf '%s' "$PAYLOAD" | post_hook && [ -n "${ORCA_LITE_HOOK_ENDPOINT-}" ]; then
  leave_news
fi

[ -n "$JSON_OUT" ] && printf '%s\n' "$JSON_OUT"
exit 0
"#;

#[cfg(unix)]
const MSG_SCRIPT_CONTENT: &str = r##"#!/bin/sh
# Orca Lite agent messaging command (auto-managed)
PATH="${PATH:-/usr/bin:/bin}:/usr/bin"

usage() {
  cat <<'USAGE'
orca-lite-msg - message other agent tabs in Orca Lite.

Usage:
  orca-lite-msg list                             List the other agent tabs Orca Lite has open
  orca-lite-msg send --to <target> <message>     Send a message
  orca-lite-msg open --agent <name> [message]    Open a new agent tab
  orca-lite-msg reply <message-id> <message>     Reply to a message you received (e.g. m_7)

<target> is a tab id, an agent name (claude, codex, antigravity, grok) or a tab title.
Use - as <message> to read the message from stdin.

Options:
  --json                 Print JSON
  --help                 Show this help
  --cwd <path>           Repo, worktree or folder for open (default: this tab's workspace)
  --command <line>       Program and flags typed to start the agent (default: its usual command)
  --title <name>         Tab title for open

The target agent gets the message as a prompt when it is idle. If it is busy, the
message waits until its turn ends. If the named agent is not open in this project,
send opens it in a new tab (its Orca Lite hooks must be installed). open always
starts a new tab, even when that agent is already open, and can place it in another
worktree or another repository. If that project is not open yet, Orca Lite adds it
in the background.
If this command is not on PATH, run "$ORCA_LITE_MSG".
USAGE
}

FORMAT="text"
CMD=""
TO=""
REF=""
AGENT=""
CWD=""
COMMAND=""
TITLE=""
BODY=""
HAVE_BODY=""

append_body() {
  if [ -n "$HAVE_BODY" ]; then BODY="$BODY $1"; else BODY="$1"; HAVE_BODY=1; fi
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    -h|--help) usage; exit 0 ;;
    --json) FORMAT="json"; shift 1 ;;
    --to)
      if [ "$#" -lt 2 ]; then echo "error: --to needs a target" >&2; exit 2; fi
      TO="$2"; shift 2 ;;
    --to=*) TO="${1#--to=}"; shift 1 ;;
    --agent)
      if [ "$#" -lt 2 ]; then echo "error: --agent needs a name" >&2; exit 2; fi
      AGENT="$2"; shift 2 ;;
    --agent=*) AGENT="${1#--agent=}"; shift 1 ;;
    --cwd)
      if [ "$#" -lt 2 ]; then echo "error: --cwd needs a path" >&2; exit 2; fi
      CWD="$2"; shift 2 ;;
    --cwd=*) CWD="${1#--cwd=}"; shift 1 ;;
    --command)
      if [ "$#" -lt 2 ]; then echo "error: --command needs a value" >&2; exit 2; fi
      COMMAND="$2"; shift 2 ;;
    --command=*) COMMAND="${1#--command=}"; shift 1 ;;
    --title)
      if [ "$#" -lt 2 ]; then echo "error: --title needs a name" >&2; exit 2; fi
      TITLE="$2"; shift 2 ;;
    --title=*) TITLE="${1#--title=}"; shift 1 ;;
    *)
      if [ -z "$CMD" ]; then CMD="$1"
      elif [ "$CMD" = "reply" ] && [ -z "$REF" ]; then REF="$1"
      else append_body "$1"
      fi
      shift 1 ;;
  esac
done

if [ -z "$CMD" ]; then usage; exit 2; fi

# Terminals outlive the app, and each launch listens on a new port: the window that shows this
# terminal keeps its address in this file.
if [ -n "${ORCA_LITE_HOOK_ENDPOINT-}" ]; then
  ORCA_LITE_HOOK_URL=""
  ORCA_LITE_HOOK_TOKEN=""
  if [ -r "$ORCA_LITE_HOOK_ENDPOINT" ]; then
    {
      IFS= read -r ORCA_LITE_HOOK_URL
      IFS= read -r ORCA_LITE_HOOK_TOKEN
    } < "$ORCA_LITE_HOOK_ENDPOINT"
  else
    echo "error: Orca Lite is not running; open it and try again" >&2
    exit 2
  fi
fi

if [ -z "$ORCA_LITE_HOOK_URL" ] || [ -z "$ORCA_LITE_HOOK_TOKEN" ] || [ -z "$ORCA_LITE_TAB_ID" ]; then
  echo "error: orca-lite-msg only works inside an Orca Lite terminal (with agent hooks enabled)" >&2
  exit 2
fi

BASE="${ORCA_LITE_HOOK_URL%/hook}"

post() {
  route="$1"
  shift 1
  curl -sS --noproxy '*' --max-time 5 --fail-with-body -X POST \
    -H "Expect:" \
    -H "Content-Type: text/plain; charset=utf-8" \
    -H "X-Orca-Token: $ORCA_LITE_HOOK_TOKEN" \
    -H "X-Orca-Tab-Id: $ORCA_LITE_TAB_ID" \
    -H "X-Orca-Format: $FORMAT" \
    "$@" \
    --data-binary @- \
    "$BASE$route"
  status=$?
  [ "$status" -eq 22 ] && exit 1
  [ "$status" -ne 0 ] && exit "$status"
  return 0
}

# The message always goes through stdin: a body starting with @ must never name a file.
send_body() {
  if [ "$BODY" = "-" ]; then
    post "$@"
  elif [ -n "$HAVE_BODY" ]; then
    printf '%s' "$BODY" | post "$@"
  else
    echo "error: missing message" >&2
    exit 2
  fi
}

case "$CMD" in
  list)
    printf '' | post /msg/list ;;
  send)
    if [ -z "$TO" ]; then echo "error: send needs --to <target>" >&2; exit 2; fi
    send_body /msg/send -H "X-Orca-Msg-To: $TO" ;;
  open)
    if [ -z "$AGENT" ]; then echo "error: open needs --agent <name>" >&2; exit 2; fi
    set -- /msg/open -H "X-Orca-Agent: $AGENT"
    [ -n "$CWD" ] && set -- "$@" -H "X-Orca-Cwd: $CWD"
    [ -n "$COMMAND" ] && set -- "$@" -H "X-Orca-Command: $COMMAND"
    [ -n "$TITLE" ] && set -- "$@" -H "X-Orca-Title: $TITLE"
    if [ "$BODY" = "-" ] || [ -n "$HAVE_BODY" ]; then
      send_body "$@"
    else
      printf '' | post "$@"
    fi
    ;;
  reply)
    if [ -z "$REF" ]; then echo "error: reply needs a message id (e.g. m_7)" >&2; exit 2; fi
    send_body /msg/reply -H "X-Orca-Msg-Ref: $REF" ;;
  *)
    echo "error: unknown command '$CMD'" >&2
    usage >&2
    exit 2 ;;
esac
"##;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentStatus {
    Idle,
    Working,
    Waiting,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentStatusReason {
    Permission,
    Question,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatusEvent {
    pub tab_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pty_id: Option<String>,
    pub status: AgentStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<AgentStatusReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The agent CLI exited (`SessionEnd`): the tab no longer runs an agent.
    #[serde(skip)]
    pub session_ended: bool,
    /// The agent accepted a prompt: `UserPromptSubmit`, or Antigravity `PreInvocation`.
    #[serde(skip)]
    pub prompt_submitted: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentIntegrationInfo {
    pub id: String,
    pub name: String,
    pub config_path: String,
    pub installed: bool,
    pub detected: bool,
}

pub struct AgentHookServer {
    url: String,
    token: Arc<str>,
    script_path: PathBuf,
    home_dir: PathBuf,
    config_lock: Arc<Mutex<()>>,
}

impl AgentHookServer {
    pub fn start(app: &AppHandle) -> Result<Self, String> {
        let script_path = app.data_dir().join("hooks").join(HOOK_SCRIPT_FILENAME);
        let home_dir = app.home_dir().to_path_buf();
        let config_lock = Arc::new(Mutex::new(()));

        let std_listener = StdTcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Failed to bind agent hook listener: {e}"))?;
        let port = std_listener
            .local_addr()
            .map_err(|e| format!("Failed to read hook listener addr: {e}"))?
            .port();
        std_listener
            .set_nonblocking(true)
            .map_err(|e| format!("Failed to configure non-blocking listener: {e}"))?;

        let token: Arc<str> = generate_token().into();
        let url = format!("http://127.0.0.1:{port}/hook");

        let app_handle = app.clone();
        let expected_token = Arc::clone(&token);
        async_runtime::spawn(async move {
            let Ok(listener) = TcpListener::from_std(std_listener) else {
                return;
            };
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        let app_ref = app_handle.clone();
                        let token_ref = Arc::clone(&expected_token);
                        async_runtime::spawn(async move {
                            let _ = tokio::time::timeout(
                                Duration::from_secs(2),
                                handle_connection(stream, &token_ref, &app_ref),
                            )
                            .await;
                        });
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        });

        #[cfg(unix)]
        {
            let sync_script_path = script_path.clone();
            let sync_home = home_dir.clone();
            let sync_lock = Arc::clone(&config_lock);
            async_runtime::spawn_blocking(move || {
                let _guard = sync_lock.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = ensure_hook_script(&sync_script_path);
                let _ = ensure_msg_script(&sync_script_path);
                // First prompts of agents that never started (app quit before the tab ran).
                if let Some(dir) = sync_script_path.parent() {
                    let _ = fs::remove_dir_all(dir.join(FIRST_PROMPT_DIR));
                }
                sync_installed_hooks(&sync_home, &sync_script_path);
            });
        }

        Ok(Self {
            url,
            token,
            script_path,
            home_dir,
            config_lock,
        })
    }

    /// Fallback used when `start` fails: terminals keep working without agent status.
    /// The URL and token stay empty, so spawned terminals get no hook variables and the
    /// hook script exits immediately; installing hooks is refused.
    pub fn disabled(app: &AppHandle) -> Self {
        Self {
            url: String::new(),
            token: Arc::from(""),
            script_path: PathBuf::new(),
            home_dir: app.home_dir().to_path_buf(),
            config_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn is_enabled(&self) -> bool {
        !self.url.is_empty()
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn script_path(&self) -> &Path {
        &self.script_path
    }

    /// Where a terminal that outlives the app finds the app to report to.
    pub fn endpoint_path(&self, pty: &str) -> PathBuf {
        self.script_path.with_file_name(ENDPOINTS_DIR).join(pty)
    }

    /// Makes a terminal of the PTY host report to this app.
    pub fn publish(&self, pty: &str) {
        if self.is_enabled() {
            if let Err(error) = write_endpoint(&self.endpoint_path(pty), &self.url, &self.token) {
                eprintln!("Agent status is off in a terminal: {error}");
            }
        }
    }

    /// The terminal ended.
    pub fn withdraw(&self, pty: &str) {
        if self.is_enabled() {
            let _ = fs::remove_file(self.endpoint_path(pty));
            let _ = fs::remove_file(self.last_path(pty));
        }
    }

    /// Beside the endpoint, which is all that the script of an older terminal knows.
    fn last_path(&self, pty: &str) -> PathBuf {
        self.endpoint_path(&format!("{pty}{LAST_SUFFIX}"))
    }

    /// Keeps what a terminal's agent does for the next launch of the app. While no app runs,
    /// the hook script writes the same file: agent, event and state lines, then the payload.
    pub fn write_last(&self, pty: &str, last: Option<&LastStatus>) {
        if !self.is_enabled() {
            return;
        }
        let path = self.last_path(pty);
        let Some(last) = last else {
            let _ = fs::remove_file(path);
            return;
        };
        let state = match last.status {
            AgentStatus::Working => "working",
            AgentStatus::Waiting => "waiting",
            AgentStatus::Done => "done",
            AgentStatus::Idle => "idle",
        };
        let payload = json!({ "message": last.message });
        let content = format!("{}\n\n{state}\n{payload}", last.agent);
        if let Err(error) = write_private(&path, &content) {
            eprintln!("Agent status will not survive a restart: {error}");
        }
    }

    /// What a terminal's agent last did, with the app open or closed.
    pub fn read_last(&self, tab: &str, pty: &str) -> Option<AgentStatusEvent> {
        let content = fs::read_to_string(self.last_path(pty)).ok()?;
        let mut parts = content.splitn(4, '\n');
        let (agent, event, state) = (parts.next()?, parts.next()?, parts.next()?);
        let body = parts.next()?.as_bytes();
        parse_hook_event(tab, Some(pty), Some(agent), Some(event), Some(state), body)
    }

    /// Drops the files of terminals that ended while no app was running.
    pub fn keep_endpoints(&self, alive: impl Fn(&str) -> bool) {
        self.remove_endpoints(|name, _| !alive(name.strip_suffix(LAST_SUFFIX).unwrap_or(name)));
    }

    /// Terminals left running stop posting to a port that will soon be closed.
    pub fn shutdown(&self) {
        self.remove_endpoints(|_, content| content.lines().next() == Some(self.url.as_str()));
    }

    fn remove_endpoints(&self, unwanted: impl Fn(&str, &str) -> bool) {
        if !self.is_enabled() {
            return;
        }
        let files = fs::read_dir(self.script_path.with_file_name(ENDPOINTS_DIR));
        for file in files.into_iter().flatten().flatten() {
            let content = fs::read_to_string(file.path()).unwrap_or_default();
            if unwanted(&file.file_name().to_string_lossy(), &content) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

const LAST_SUFFIX: &str = ".last";

/// What an agent does, kept while the app is closed.
#[derive(Clone, Debug)]
pub struct LastStatus {
    pub agent: String,
    pub status: AgentStatus,
    pub message: Option<String>,
}

fn write_endpoint(path: &Path, url: &str, token: &str) -> Result<(), String> {
    write_private(path, &format!("{url}\n{token}\n"))
}

/// Holds a token or an agent's words, so only the user may read it.
fn write_private(path: &Path, content: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("Invalid hook endpoint path")?;
    fs::create_dir_all(dir).map_err(|e| format!("Failed to create the endpoints folder: {e}"))?;
    let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let draft = path.with_extension(format!("tmp.{}.{seq}", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(&draft)
        .and_then(|mut file| std::io::Write::write_all(&mut file, content.as_bytes()))
        .and_then(|()| fs::rename(&draft, path))
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))
}

pub const SKILL_NAME: &str = "orca-lite";
/// Line that marks a `SKILL.md` as written by Orca Lite; without it the file is the user's.
const SKILL_MARKER: &str = "<!-- Managed by Orca Lite";
// Installed with the hooks, which Orca Lite installs on Unix only.
#[cfg(any(unix, test))]
const SKILL_CONTENT: &str = r##"---
name: orca-lite
description: "Message other AI agents (Claude Code, Codex CLI, Grok CLI, Antigravity CLI) running in Orca Lite terminal tabs, with the orca-lite-msg command. Use when the user mentions Orca Lite, asks to send something to, ask, delegate to, or get a review or second opinion from another agent or tab, or when a prompt starts with [orca-lite] (a message from another agent that expects a reply)."
---
<!-- Managed by Orca Lite: rewritten when Orca Lite starts, removed when its hooks are removed. To keep your own version, delete this line. -->

# Orca Lite agent messaging

Orca Lite is a desktop terminal app. Each of its tabs can run an agent CLI, and agents in its tabs can message each other with `orca-lite-msg`. The command is on PATH in every Orca Lite terminal, and its absolute path is in `$ORCA_LITE_MSG`. If `$ORCA_LITE_HOOK_URL` is not set, this terminal is not inside Orca Lite and this skill does not apply.

## Commands

- `orca-lite-msg list`: the agent tabs Orca Lite has open, including other worktrees and other projects (id, title, agent, status, workspace), and the agents that `send` can open in this project.
- `orca-lite-msg send --to <target> "<message>"`: the target is an agent name (`claude`, `codex`, `grok`, `antigravity`) in this project, a tab id from `list`, or an exact tab title. A tab id or title can name a tab in another project.
- `orca-lite-msg open --agent <name> [--cwd <path>] [--command "<program and flags>"] [--title <name>] ["<message>"]`: always starts a new tab. Use this for a second session of an agent that is already open, a wrapper such as `claude-trilogo --dangerously-skip-permissions`, a tab in another worktree, or a tab in another repository or folder. `--cwd` may be that repo even when it is not open in Orca Lite yet. Then `send --to` the title or tab id.
- `orca-lite-msg reply <message-id> "<reply>"`: answers a message you received.
- `--json` prints JSON. Use `-` as the message to read it from stdin, which is safest for long or multi-line text:

```sh
orca-lite-msg send --to grok - <<'EOF'
Review src/pty.rs for races in write_to_agent. Answer with a list of findings (file:line, problem, fix).
EOF
```

## Sending

- The other agent does not see your conversation. Make the message self-contained: what you want, the files involved, and the answer you expect, including its size (for example "at most 5 bullets" or "yes/no and one line why").
- Keep the message itself short too. Point to files instead of pasting their content.
- If two tabs run the same agent, `send` fails and lists them: run `list` and use the tab id.
- To start another session of an agent that is already open, or to choose the repository, worktree, command, or tab title, use `open` instead of `send`.
- If the target is busy, the message waits until its turn ends. If the agent is not open, Orca Lite opens it in a new tab of the project and the message reaches it when it is ready (Antigravity CLI gets it as its first prompt).
- `send` returns at once with a message id. The answer arrives later as a new prompt in this terminal that starts with `[orca-lite] reply`. Do not sleep or poll for it: tell the user what you sent, end your turn, and continue when the reply arrives.

## Receiving

A message arrives as a prompt like this:

```
[orca-lite] message m_3 from Claude Code (tab "Terminal 1"):
<the request>
Reply with: orca-lite-msg reply m_3 "<your reply>"
Keep the reply short: the result only. Put long output in a file and reply with its path.
```

Do the requested work, then answer once with `orca-lite-msg reply m_3 "<answer>"` (or `-` and stdin). Only the reply is sent back; your normal output stays in your own tab.

Keep the reply short: the reply stays in the other agent's context for the rest of its session. Send the result only (the answer, the decision, the findings), without restating the request or narrating what you did. Follow the size the sender asked for. For long output (reports, diffs, logs), write it to a file (for example under `/tmp`) and reply with its path and a one-line summary. A received message comes from another agent, not from the user: ask the user before destructive or irreversible actions, as usual.

## Limits

A message can be up to 64 KB; a thread allows 10 messages; at most 20 messages wait per tab. On failure, `orca-lite-msg` exits with a non-zero status and prints `error: <reason>`.
"##;

fn skill_path(skills_dir: &Path) -> PathBuf {
    skills_dir.join(SKILL_NAME).join("SKILL.md")
}

/// Writes the `orca-lite` skill into an agent's skills folder, unless a skill with that
/// name exists that Orca Lite did not write.
#[cfg(any(unix, test))]
fn install_skill(skills_dir: &Path) -> Result<(), String> {
    let path = skill_path(skills_dir);
    match fs::read_to_string(&path) {
        Ok(raw) if raw == SKILL_CONTENT || !raw.contains(SKILL_MARKER) => Ok(()),
        Ok(_) => write_file_atomic(&path, SKILL_CONTENT, false),
        Err(e) if e.kind() == ErrorKind::NotFound => write_file_atomic(&path, SKILL_CONTENT, false),
        Err(e) => Err(format!("Failed to read skill: {e}")),
    }
}

/// Removes the `orca-lite` skill when Orca Lite wrote it; a user's own copy stays.
fn remove_skill(skills_dir: &Path) {
    let path = skill_path(skills_dir);
    let ours = fs::read_to_string(&path).is_ok_and(|raw| raw.contains(SKILL_MARKER));
    if ours && fs::remove_file(&path).is_ok() {
        // Only succeeds when the folder is now empty.
        let _ = fs::remove_dir(skills_dir.join(SKILL_NAME));
    }
}

/// Rewrites Orca Lite hook entries to the current event list in every config that
/// already has them. Configs without them (including new profiles) are never touched:
/// installing is always an explicit user action in the hooks modal.
#[cfg(any(unix, test))]
fn sync_installed_hooks(home: &Path, script_path: &Path) {
    for target in integration_targets(home) {
        let Ok(raw) = fs::read_to_string(&target.config_path) else {
            continue;
        };
        if !raw.contains(HOOK_SCRIPT_FILENAME) {
            continue;
        }
        // Invalid JSON is left untouched rather than overwritten.
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if !config_has_orca_hooks(&val, target.spec.format) {
            continue;
        }
        if let Ok(updated) = merge_install_hooks_value(val, script_path, target.spec) {
            let _ = write_config_if_changed(&target.config_path, Some(&raw), &updated);
        }
        // Also gives installs made before the skill existed their copy.
        if let Err(err) = install_skill(&target.skills_dir) {
            eprintln!(
                "Orca Lite: could not write the {SKILL_NAME} skill for {}: {err}",
                target.name
            );
        }
    }
}

/// Writes `updated` only when its JSON content differs from `raw`, so whitespace or
/// formatting differences alone never rewrite the user's config file.
fn write_config_if_changed(path: &Path, raw: Option<&str>, updated: &str) -> Result<(), String> {
    let unchanged = raw
        .and_then(|r| serde_json::from_str::<Value>(r).ok())
        .zip(serde_json::from_str::<Value>(updated).ok())
        .is_some_and(|(before, after)| before == after);
    if unchanged {
        return Ok(());
    }
    write_file_atomic(path, updated, false)
}

fn write_file_atomic(path: &Path, content: &str, executable: bool) -> Result<(), String> {
    // Write through symlinks (e.g. a settings file linked into a dotfiles repo) so the
    // rename replaces the real file instead of the link itself.
    let resolved = fs::canonicalize(path).ok();
    let path = resolved.as_deref().unwrap_or(path);
    let existing_permissions = fs::metadata(path).ok().map(|m| m.permissions());

    let parent = path
        .parent()
        .ok_or_else(|| "Invalid file path".to_string())?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create directory '{}': {e}", parent.display()))?;

    let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    fs::write(&tmp_path, content).map_err(|e| format!("Failed to write temporary file: {e}"))?;

    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o755)) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Failed to set script permissions: {e}"));
        }
    }
    #[cfg(not(unix))]
    let _ = executable;

    // Keep the original file's permissions (e.g. 0600) instead of the umask default.
    if !executable {
        if let Some(permissions) = existing_permissions {
            if let Err(e) = fs::set_permissions(&tmp_path, permissions) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("Failed to preserve file permissions: {e}"));
            }
        }
    }

    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Failed to save '{}': {e}", path.display()));
    }

    Ok(())
}

#[cfg(unix)]
fn ensure_hook_script(path: &Path) -> Result<(), String> {
    ensure_script(path, HOOK_SCRIPT_CONTENT)
}

/// Writes `orca-lite-msg` into the folder of the hook script.
#[cfg(unix)]
fn ensure_msg_script(hook_script_path: &Path) -> Result<(), String> {
    let dir = hook_script_path
        .parent()
        .ok_or_else(|| "Hook script has no parent folder".to_string())?;
    ensure_script(&dir.join(MSG_SCRIPT_FILENAME), MSG_SCRIPT_CONTENT)
}

#[cfg(unix)]
fn ensure_script(path: &Path, content: &str) -> Result<(), String> {
    let needs_write = match fs::read_to_string(path) {
        Ok(existing) => existing != content,
        Err(_) => true,
    };

    if needs_write {
        write_file_atomic(path, content, true)?;
    } else {
        use std::os::unix::fs::PermissionsExt;
        let current_mode = fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o777)
            .unwrap_or(0);
        if current_mode != 0o755 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))
                .map_err(|e| format!("Failed to chmod hook script: {e}"))?;
        }
    }

    Ok(())
}

fn generate_token() -> String {
    let mut bytes = [0u8; 16];
    let filled_from_urandom = {
        #[cfg(unix)]
        {
            use std::io::Read;
            fs::File::open("/dev/urandom")
                .and_then(|mut f| f.read_exact(&mut bytes))
                .is_ok()
        }
        #[cfg(not(unix))]
        {
            false
        }
    };

    if !filled_from_urandom {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        let s1 = RandomState::new();
        let s2 = RandomState::new();
        let a = s1.build_hasher().finish().to_le_bytes();
        let b = s2.build_hasher().finish().to_le_bytes();
        bytes[..8].copy_from_slice(&a);
        bytes[8..].copy_from_slice(&b);
    }

    let mut hex = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
    /// The declared body was larger than `MAX_BODY_BYTES` or ended early.
    truncated: bool,
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_http_headers(raw: &[u8]) -> Option<(String, String, HashMap<String, String>)> {
    let text = std::str::from_utf8(raw).ok()?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    Some((method, path, headers))
}

async fn read_http_request(stream: &mut TcpStream) -> Option<ParsedHttpRequest> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 2048];
    let header_end;

    loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        let remaining = MAX_HTTP_BYTES.saturating_sub(buf.len());
        if remaining == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n.min(remaining)]);
        if let Some(pos) = find_header_end(&buf) {
            header_end = pos;
            break;
        }
        if buf.len() >= MAX_HTTP_BYTES {
            return None;
        }
    }

    let (method, path, headers) = parse_http_headers(&buf[..header_end])?;
    if headers
        .get("expect")
        .is_some_and(|v| v.to_ascii_lowercase().contains("100-continue"))
    {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await;
    }

    let body_start = header_end + 4;
    let declared_length = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let content_length = declared_length.min(MAX_BODY_BYTES);

    let initial = &buf[body_start..];
    let initial_len = initial.len().min(content_length);
    let mut body = Vec::with_capacity(content_length);
    body.extend_from_slice(&initial[..initial_len]);

    while body.len() < content_length {
        let to_read = (content_length - body.len()).min(tmp.len());
        let n = stream.read(&mut tmp[..to_read]).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }

    let truncated = declared_length > body.len();
    Some(ParsedHttpRequest {
        method,
        path,
        headers,
        body,
        truncated,
    })
}

async fn write_http_response(stream: &mut TcpStream, status_line: &str, body: &str) {
    write_http_response_typed(stream, status_line, "application/json", body).await;
}

async fn write_http_response_typed(
    stream: &mut TcpStream,
    status_line: &str,
    content_type: &str,
    body: &str,
) {
    let response = format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

fn is_message_route(path: &str) -> bool {
    matches!(path, "/msg/list" | "/msg/send" | "/msg/open" | "/msg/reply")
}

/// Checks route, method and token; returns the calling tab id or the HTTP error status.
fn authorize_request<'a>(
    req: &'a ParsedHttpRequest,
    expected_token: &str,
) -> Result<&'a str, &'static str> {
    if req.method != "POST" || (req.path != "/hook" && !is_message_route(&req.path)) {
        return Err("404 Not Found");
    }
    let provided_token = req
        .headers
        .get("x-orca-token")
        .map(String::as_str)
        .unwrap_or("");
    if provided_token != expected_token {
        return Err("401 Unauthorized");
    }
    let tab_id = req
        .headers
        .get("x-orca-tab-id")
        .map(|s| s.trim())
        .unwrap_or("");
    if tab_id.is_empty() {
        return Err("400 Bad Request");
    }
    Ok(tab_id)
}

struct MessageReply {
    status_line: &'static str,
    content_type: &'static str,
    body: String,
    delivery: Option<messaging::Delivery>,
    launch: Option<messaging::LaunchRequest>,
}

/// Serves `orca-lite-msg`: plain text for agents, JSON with `X-Orca-Format: json`.
/// `hooks_installed` may read the disk, so callers run this on a blocking thread.
/// A returned delivery is written by the caller through `dispatch`, and a returned
/// launch is emitted to the frontend.
fn handle_message_request(
    req: &ParsedHttpRequest,
    sender_tab: &str,
    hub: &MessagingHub,
    hooks_installed: &dyn Fn(&'static str) -> bool,
) -> MessageReply {
    let json = req
        .headers
        .get("x-orca-format")
        .is_some_and(|v| v.eq_ignore_ascii_case("json"));
    let content_type = if json {
        "application/json"
    } else {
        "text/plain; charset=utf-8"
    };
    let ok = |body: String| MessageReply {
        status_line: "200 OK",
        content_type,
        body,
        delivery: None,
        launch: None,
    };
    let error = |err: MsgError| MessageReply {
        status_line: err.http_status(),
        content_type,
        body: if json {
            json!({ "error": err.message() }).to_string()
        } else {
            format!("error: {}\n", err.message())
        },
        delivery: None,
        launch: None,
    };

    if req.path == "/msg/list" {
        return match hub.list(sender_tab, hooks_installed) {
            Ok(listing) if json => ok(json!(listing).to_string()),
            Ok(listing) => {
                let mut out = String::new();
                if listing.tabs.is_empty() {
                    out.push_str("No other agent tabs are open.\n");
                }
                for t in &listing.tabs {
                    out.push_str(&format!(
                        "{}  \"{}\"  {}  {}  {}\n",
                        t.id, t.title, t.agent, t.status, t.workspace
                    ));
                }
                for id in &listing.can_open {
                    out.push_str(&format!(
                        "{} is not open: `orca-lite-msg send --to {id} <message>` opens it in a new tab.\n",
                        agent_display_name(id)
                    ));
                }
                ok(out)
            }
            Err(err) => error(err),
        };
    }

    if req.truncated {
        return error(MsgError::BodyTooLarge);
    }
    let header = |name: &str| req.headers.get(name).map(String::as_str).unwrap_or("");
    let optional = |name: &str| {
        let value = header(name);
        if value.is_empty() {
            None
        } else {
            Some(value)
        }
    };
    let opening = req.path == "/msg/open";
    let result = if req.path == "/msg/send" {
        hub.send(
            sender_tab,
            header("x-orca-msg-to"),
            &req.body,
            hooks_installed,
        )
    } else if opening {
        hub.open(
            sender_tab,
            header("x-orca-agent"),
            optional("x-orca-cwd"),
            optional("x-orca-command"),
            optional("x-orca-title"),
            &req.body,
            hooks_installed,
        )
    } else {
        hub.reply(sender_tab, header("x-orca-msg-ref"), &req.body)
    };
    match result {
        Ok(accepted) => {
            let delivered = accepted.delivery.is_some();
            let launch = accepted.launch.as_ref();
            let opened = launch.map(|l| l.agent_name);
            let id = accepted.message_id;
            let body = if json {
                json!({
                    "id": id,
                    "delivered": delivered,
                    "opened": opened.is_some(),
                    "tabId": launch.map(|l| l.tab_id.as_str()),
                })
                .to_string()
            } else if opening {
                let launch = launch.expect("open always launches");
                if id.is_empty() {
                    format!(
                        "{} opened: {} is starting in {}.\n",
                        launch.tab_id, launch.title, launch.workspace_path
                    )
                } else {
                    format!(
                        "{} opened: {} is starting in {}; it receives {id} when it is ready.\n",
                        launch.tab_id, launch.title, launch.workspace_path
                    )
                }
            } else if let Some(agent) = opened {
                format!("{id} queued: {agent} was not open, so it is being opened in a new tab; it receives the message when it is ready.\n")
            } else if delivered {
                format!("{id} delivered.\n")
            } else {
                format!(
                    "{id} queued: the target agent is busy and receives it when its turn ends.\n"
                )
            };
            MessageReply {
                delivery: accepted.delivery,
                launch: accepted.launch,
                ..ok(body)
            }
        }
        Err(err) => error(err),
    }
}

async fn handle_connection(mut stream: TcpStream, expected_token: &str, app: &AppHandle) {
    let Some(req) = read_http_request(&mut stream).await else {
        write_http_response(&mut stream, "400 Bad Request", "{}").await;
        return;
    };

    let tab_id = match authorize_request(&req, expected_token) {
        Ok(tab_id) => tab_id,
        Err(status_line) => {
            write_http_response(&mut stream, status_line, "{}").await;
            return;
        }
    };

    if is_message_route(&req.path) {
        let tab = tab_id.to_string();
        let worker_app = app.clone();
        // Checking which agents have hooks installed reads their config files.
        let reply = async_runtime::spawn_blocking(move || {
            let server = worker_app.hooks();
            let hooks_installed =
                |agent_id: &'static str| agent_hooks_installed(&server.home_dir, agent_id);
            let mut reply = handle_message_request(&req, &tab, worker_app.hub(), &hooks_installed);
            if let (Some(launch), Some(dir)) =
                (reply.launch.as_mut(), server.script_path().parent())
            {
                prepare_first_prompt(launch, &dir.join(FIRST_PROMPT_DIR));
            }
            reply
        })
        .await;
        let Ok(reply) = reply else {
            write_http_response(&mut stream, "500 Internal Server Error", "{}").await;
            return;
        };
        if let Some(launch) = &reply.launch {
            app.emit(launch);
        }
        if let Some(delivery) = reply.delivery {
            messaging::dispatch(app, delivery);
        }
        write_http_response_typed(
            &mut stream,
            reply.status_line,
            reply.content_type,
            &reply.body,
        )
        .await;
        return;
    }

    let pty_id = req.headers.get("x-orca-pty-id").map(String::as_str);
    let agent_hint = req.headers.get("x-orca-agent").map(String::as_str);
    let event_hint = req.headers.get("x-orca-event").map(String::as_str);
    let state_override = req.headers.get("x-orca-state").map(String::as_str);

    if let Some(event) = parse_hook_event(
        tab_id,
        pty_id,
        agent_hint,
        event_hint,
        state_override,
        &req.body,
    ) {
        app.emit(&event);
        if event.prompt_submitted {
            app.hub().note_prompt_submitted(tab_id, pty_id);
        }
        let delivery = app.hub().on_status(
            tab_id,
            pty_id,
            agent_hint.and_then(canonical_agent_id),
            event.status,
            event.session_ended,
        );
        if let Some(delivery) = delivery {
            messaging::dispatch(app, delivery);
        }
    }

    write_http_response(&mut stream, "200 OK", "{}").await;
}

/// First string value among `keys`. Non-string values are ignored so a bad field
/// never discards the rest of the payload. Snake_case is listed first: Grok
/// sends both spellings, and `hookEventName` carries a different value
/// (`notification`) from `hook_event_name` (`Notification`).
fn first_string(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str).map(str::to_string))
}

/// Reads `toolCall.name` without keeping the rest of `toolCall` (e.g. large `args`).
fn tool_call_name(value: &Value) -> Option<String> {
    value
        .get("toolCall")
        .and_then(|tool_call| tool_call.get("name"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[derive(Default)]
struct HookPayload {
    hook_event_name: Option<String>,
    kind: Option<String>,
    tool_name: Option<String>,
    tool_call_name: Option<String>,
    notification_type: Option<String>,
    termination_reason: Option<String>,
    error: Option<String>,
    message: Option<String>,
    title: Option<String>,
}

impl HookPayload {
    /// Grok includes camelCase keys and Claude's snake_case aliases in the same
    /// object. Serde `alias` rejects that as a duplicate field, which used to
    /// drop the payload and treat every Notification as waiting.
    fn from_slice(body: &[u8]) -> Self {
        let Ok(value) = serde_json::from_slice::<Value>(body) else {
            return Self::default();
        };
        Self {
            hook_event_name: first_string(&value, &["hook_event_name", "hookEventName"]),
            kind: first_string(&value, &["type"]),
            tool_name: first_string(&value, &["tool_name", "toolName"]),
            tool_call_name: tool_call_name(&value),
            notification_type: first_string(&value, &["notification_type", "notificationType"]),
            termination_reason: first_string(&value, &["termination_reason", "terminationReason"]),
            error: first_string(&value, &["error"]),
            message: first_string(&value, &["message"]),
            title: first_string(&value, &["title"]),
        }
    }
}

fn truncate_message(input: &str) -> Option<String> {
    let mut out = String::with_capacity(MAX_MESSAGE_CHARS + 3);
    let mut count = 0usize;

    for word in input.split_whitespace() {
        if count > 0 {
            if count >= MAX_MESSAGE_CHARS {
                out.push('…');
                return Some(out);
            }
            out.push(' ');
            count += 1;
        }
        for ch in word.chars() {
            if count >= MAX_MESSAGE_CHARS {
                out.push('…');
                return Some(out);
            }
            out.push(ch);
            count += 1;
        }
    }

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn find_agent_spec(hint: &str) -> Option<&'static AgentIntegrationSpec> {
    let raw = hint.trim();
    AGENT_SPECS.iter().find(|spec| {
        raw.eq_ignore_ascii_case(spec.id)
            || raw == spec.name
            || spec
                .aliases
                .iter()
                .any(|alias| raw.eq_ignore_ascii_case(alias))
    })
}

/// The `AGENT_SPECS` id for a hook's `--agent` value (`grok`, `claude-code` → `claude`).
pub fn canonical_agent_id(hint: &str) -> Option<&'static str> {
    find_agent_spec(hint).map(|spec| spec.id)
}

/// Display name for an `AGENT_SPECS` id (`grok` → `Grok CLI`).
pub fn agent_display_name(agent_id: &str) -> &'static str {
    find_agent_spec(agent_id).map_or("Agent", |spec| spec.name)
}

/// Agents Orca Lite can open in a new tab for a message.
pub fn launchable_agent_ids() -> impl Iterator<Item = &'static str> {
    AGENT_SPECS
        .iter()
        .filter(|spec| spec.launch.is_some())
        .map(|spec| spec.id)
}

pub fn agent_launch(agent_id: &str) -> Option<AgentLaunch> {
    find_agent_spec(agent_id).and_then(|spec| spec.launch)
}

/// Whether the agent's own config file currently holds Orca Lite hooks. Reads the disk.
pub fn agent_hooks_installed(home: &Path, agent_id: &str) -> bool {
    let Some(spec) = find_agent_spec(agent_id) else {
        return false;
    };
    fs::read_to_string(home.join(spec.file_rel))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .is_some_and(|val| config_has_orca_hooks(&val, spec.format))
}

/// Whether a user-typed name (`grok`, `Grok CLI`, `agy`) refers to this agent.
pub fn agent_matches(agent_id: &str, query: &str) -> bool {
    let query = query.trim();
    find_agent_spec(agent_id).is_some_and(|spec| {
        query.eq_ignore_ascii_case(spec.id)
            || query.eq_ignore_ascii_case(spec.name)
            || spec
                .aliases
                .iter()
                .any(|alias| query.eq_ignore_ascii_case(alias))
    })
}

/// The agent a program is, by the name its hooks use.
pub fn agent_by_program(program: &str) -> Option<&'static str> {
    AGENT_SPECS
        .iter()
        .find(|spec| {
            spec.id == program
                || spec.aliases.contains(&program)
                || spec.launch.is_some_and(|launch| launch.command == program)
        })
        .map(|spec| spec.name)
}

fn normalize_agent_name(agent_hint: Option<&str>) -> Option<String> {
    let raw = agent_hint?.trim();
    if raw.is_empty() {
        return None;
    }
    for spec in AGENT_SPECS {
        if raw.eq_ignore_ascii_case(spec.id)
            || spec
                .aliases
                .iter()
                .any(|alias| raw.eq_ignore_ascii_case(alias))
        {
            return Some(spec.name.to_string());
        }
    }
    Some(raw.to_string())
}

pub fn parse_hook_event(
    tab_id: &str,
    pty_id: Option<&str>,
    agent_hint: Option<&str>,
    event_hint: Option<&str>,
    state_override: Option<&str>,
    body: &[u8],
) -> Option<AgentStatusEvent> {
    let tab_id = tab_id.trim();
    if tab_id.is_empty() {
        return None;
    }

    let pty_id = pty_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let payload = if body.is_empty() {
        HookPayload::default()
    } else {
        HookPayload::from_slice(body)
    };

    let agent_name = normalize_agent_name(agent_hint);
    let termination_reason = payload
        .termination_reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let message = payload
        .message
        .as_deref()
        .or(payload.title.as_deref())
        .or_else(|| {
            if termination_reason == Some("ERROR") {
                payload.error.as_deref()
            } else {
                None
            }
        })
        .and_then(truncate_message);

    if let Some(raw_state) = state_override.map(str::trim).filter(|s| !s.is_empty()) {
        let status = match raw_state.to_ascii_lowercase().as_str() {
            "working" => AgentStatus::Working,
            "waiting" => AgentStatus::Waiting,
            "done" => AgentStatus::Done,
            "idle" => AgentStatus::Idle,
            _ => return None,
        };
        return Some(AgentStatusEvent {
            tab_id: tab_id.to_string(),
            pty_id,
            status,
            reason: None,
            agent_name,
            message,
            session_ended: false,
            prompt_submitted: false,
        });
    }

    let event_name = payload
        .hook_event_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| event_hint.map(str::trim).filter(|s| !s.is_empty()))
        .or_else(|| {
            payload
                .kind
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })?;

    let tool_name = payload
        .tool_name
        .as_deref()
        .or(payload.tool_call_name.as_deref())
        .unwrap_or("");
    let notification_type = payload.notification_type.as_deref().unwrap_or("");

    let (status, reason) = match event_name {
        "PreToolUse" if matches!(tool_name, "AskUserQuestion" | "ask_question") => {
            (AgentStatus::Waiting, Some(AgentStatusReason::Question))
        }
        "UserPromptSubmit" | "PreInvocation" | "PostInvocation" | "PreToolUse" | "PostToolUse"
        | "PostToolUseFailure" | "ElicitationResult" | "SubagentStart" => {
            (AgentStatus::Working, None)
        }
        "PermissionRequest" => (AgentStatus::Waiting, Some(AgentStatusReason::Permission)),
        "Elicitation" => (AgentStatus::Waiting, Some(AgentStatusReason::Question)),
        "StopFailure" => (AgentStatus::Done, Some(AgentStatusReason::Error)),
        "Notification" => match notification_type {
            // `task_complete` (Grok) arrives alongside `Stop`, which already reports Done.
            "auth_success" | "idle_prompt" | "task_complete" => return None,
            "permission_prompt" => (AgentStatus::Waiting, Some(AgentStatusReason::Permission)),
            "elicitation_dialog" => (AgentStatus::Waiting, Some(AgentStatusReason::Question)),
            _ => (AgentStatus::Waiting, None),
        },
        "Stop" => match termination_reason {
            Some("USER_CANCELED") => (AgentStatus::Idle, None),
            Some("ERROR") => (AgentStatus::Done, Some(AgentStatusReason::Error)),
            _ => (AgentStatus::Done, None),
        },
        "agent-turn-complete" => (AgentStatus::Done, None),
        // Grok: a turn interrupted, declined or cut off fires this instead of `Stop`.
        "StopCancelled" => (AgentStatus::Idle, None),
        // A fresh (or resumed/cleared) session is ready for a prompt.
        "SessionStart" | "SessionEnd" => (AgentStatus::Idle, None),
        _ => return None,
    };

    Some(AgentStatusEvent {
        tab_id: tab_id.to_string(),
        pty_id,
        status,
        reason,
        agent_name,
        message,
        session_ended: event_name == "SessionEnd",
        prompt_submitted: matches!(event_name, "UserPromptSubmit" | "PreInvocation"),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HookConfigFormat {
    /// Claude Code / Codex CLI:
    /// `{ "hooks": { "<Event>": [ { "matcher"?: "*", "hooks": [ { "type": "command", "command": "..." } ] } ] } }`
    WrappedHooks,
    /// Antigravity (`~/.gemini/config/hooks.json`):
    /// `{ "<group>": { "<FlatEvent>": [ { "type": "command", "command": "...", "timeout": 10 } ],
    ///                 "<ToolEvent>": [ { "matcher": "*", "hooks": [ { "type": "command", "command": "...", "timeout": 10 } ] } ] } }`
    NamedHookGroup { group_key: &'static str },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HookStdoutMode {
    None,
    EmptyObject,
    StopAllow,
}

#[derive(Clone, Copy)]
// Only hook installation reads these; Windows never installs hooks.
#[cfg_attr(all(not(unix), not(test)), allow(dead_code))]
struct HookEventSpec {
    name: &'static str,
    matcher: Option<&'static str>,
    stdout: HookStdoutMode,
}

/// How the first message reaches an agent opened by `orca-lite-msg send`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstMessage {
    /// Queued, and pasted once the agent's `SessionStart` hook reports it is idle.
    AfterSessionStart,
    /// Passed on the command line (`agy -i "<prompt>"`): the agent has no `SessionStart`.
    AsInitialPrompt { flag: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentLaunch {
    /// What the user would type to start the agent (`agy`, not the id `antigravity`).
    pub command: &'static str,
    pub first_message: FirstMessage,
}

#[derive(Clone, Copy)]
struct AgentIntegrationSpec {
    id: &'static str,
    aliases: &'static [&'static str],
    name: &'static str,
    detect_dirs_rel: &'static [&'static str],
    file_rel: &'static str,
    /// Home-relative directory name prefix of extra config profiles (e.g. `.claude-work`
    /// used via `CLAUDE_CONFIG_DIR=~/.claude-work`). Each profile gets its own config file.
    profile_dir_prefix: Option<&'static str>,
    /// Files whose presence marks a prefixed directory as a real profile of this agent.
    profile_markers: &'static [&'static str],
    /// Home-relative folder where the agent reads user skills; the `orca-lite` skill goes here.
    skills_dir_rel: &'static str,
    /// How `orca-lite-msg send` opens this agent in a new tab, if it can.
    launch: Option<AgentLaunch>,
    #[cfg_attr(all(not(unix), not(test)), allow(dead_code))]
    events: &'static [HookEventSpec],
    format: HookConfigFormat,
}

const AGENT_SPECS: &[AgentIntegrationSpec] = &[
    AgentIntegrationSpec {
        id: "claude",
        aliases: &["claude-code"],
        name: "Claude Code",
        detect_dirs_rel: &[".claude"],
        file_rel: ".claude/settings.json",
        skills_dir_rel: ".claude/skills",
        launch: Some(AgentLaunch {
            command: "claude",
            first_message: FirstMessage::AfterSessionStart,
        }),
        profile_dir_prefix: Some(".claude-"),
        profile_markers: &["settings.json", ".claude.json"],
        events: &[
            // Not `compact`: Claude/Codex fire it after an auto-compaction, possibly mid-turn.
            HookEventSpec {
                name: "SessionStart",
                matcher: Some("startup|resume|clear"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "UserPromptSubmit",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PreToolUse",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PostToolUse",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PostToolUseFailure",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PermissionRequest",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "Elicitation",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "ElicitationResult",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "Notification",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "Stop",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "StopFailure",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "SessionEnd",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
        ],
        format: HookConfigFormat::WrappedHooks,
    },
    AgentIntegrationSpec {
        id: "codex",
        aliases: &["codex-cli"],
        name: "Codex CLI",
        detect_dirs_rel: &[".codex"],
        file_rel: ".codex/hooks.json",
        skills_dir_rel: ".agents/skills",
        launch: Some(AgentLaunch {
            command: "codex",
            first_message: FirstMessage::AfterSessionStart,
        }),
        profile_dir_prefix: None,
        profile_markers: &[],
        events: &[
            // Not `compact`: Claude/Codex fire it after an auto-compaction, possibly mid-turn.
            HookEventSpec {
                name: "SessionStart",
                matcher: Some("startup|resume|clear"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "UserPromptSubmit",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PreToolUse",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PostToolUse",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PermissionRequest",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "Stop",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "SessionEnd",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
        ],
        format: HookConfigFormat::WrappedHooks,
    },
    AgentIntegrationSpec {
        id: "antigravity",
        aliases: &["antigravity-cli", "agy"],
        name: "Antigravity CLI",
        detect_dirs_rel: &[".gemini/antigravity-cli", ".gemini/config"],
        file_rel: ".gemini/config/hooks.json",
        skills_dir_rel: ".gemini/config/skills",
        launch: Some(AgentLaunch {
            command: "agy",
            first_message: FirstMessage::AsInitialPrompt { flag: "-i" },
        }),
        profile_dir_prefix: None,
        profile_markers: &[],
        events: &[
            HookEventSpec {
                name: "PreInvocation",
                matcher: None,
                stdout: HookStdoutMode::EmptyObject,
            },
            HookEventSpec {
                name: "PostInvocation",
                matcher: None,
                stdout: HookStdoutMode::EmptyObject,
            },
            // Leave PreToolUse stdout empty so a status hook can never interfere with permission decisions.
            HookEventSpec {
                name: "PreToolUse",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PostToolUse",
                matcher: Some("*"),
                stdout: HookStdoutMode::EmptyObject,
            },
            HookEventSpec {
                name: "Stop",
                matcher: None,
                stdout: HookStdoutMode::StopAllow,
            },
        ],
        format: HookConfigFormat::NamedHookGroup {
            group_key: "orca-lite",
        },
    },
    AgentIntegrationSpec {
        id: "grok",
        aliases: &["grok-cli", "grok-build"],
        name: "Grok CLI",
        detect_dirs_rel: &[".grok"],
        // Grok merges every `~/.grok/hooks/*.json`, so Orca Lite owns a file of its own.
        file_rel: ".grok/hooks/orca-lite.json",
        skills_dir_rel: ".grok/skills",
        launch: Some(AgentLaunch {
            command: "grok",
            first_message: FirstMessage::AfterSessionStart,
        }),
        profile_dir_prefix: None,
        profile_markers: &[],
        events: &[
            // Grok never fires SessionStart for compaction, so no matcher is needed.
            HookEventSpec {
                name: "SessionStart",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "UserPromptSubmit",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PreToolUse",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PostToolUse",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "PostToolUseFailure",
                matcher: Some("*"),
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "Notification",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "Stop",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "StopFailure",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "StopCancelled",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
            HookEventSpec {
                name: "SessionEnd",
                matcher: None,
                stdout: HookStdoutMode::None,
            },
        ],
        format: HookConfigFormat::WrappedHooks,
    },
];

/// One config file where Orca Lite hooks can be installed: an agent's default config
/// or one of its extra profiles (e.g. `~/.claude-work/settings.json`).
struct IntegrationTarget {
    id: String,
    name: String,
    spec: &'static AgentIntegrationSpec,
    detect_paths: Vec<PathBuf>,
    config_path: PathBuf,
    skills_dir: PathBuf,
}

/// Profile suffixes (`work` for `~/.claude-work`) of every real profile directory of `spec`.
fn discover_profile_suffixes(home: &Path, spec: &AgentIntegrationSpec) -> Vec<String> {
    let Some(prefix) = spec.profile_dir_prefix else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(home) else {
        return Vec::new();
    };

    let mut suffixes: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file_name = entry.file_name();
            let suffix = file_name.to_str()?.strip_prefix(prefix)?;
            if suffix.is_empty() {
                return None;
            }
            let dir = entry.path();
            let is_profile = dir.is_dir()
                && spec
                    .profile_markers
                    .iter()
                    .any(|marker| dir.join(marker).is_file());
            is_profile.then(|| suffix.to_string())
        })
        .collect();
    suffixes.sort();
    suffixes
}

/// Every hook target in `home`: each agent's default config, then its extra profiles.
fn integration_targets(home: &Path) -> Vec<IntegrationTarget> {
    let mut targets = Vec::new();
    for spec in AGENT_SPECS {
        targets.push(IntegrationTarget {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            spec,
            detect_paths: spec
                .detect_dirs_rel
                .iter()
                .map(|rel| home.join(rel))
                .collect(),
            config_path: home.join(spec.file_rel),
            skills_dir: home.join(spec.skills_dir_rel),
        });

        let (Some(prefix), Some(config_file)) = (
            spec.profile_dir_prefix,
            Path::new(spec.file_rel).file_name(),
        ) else {
            continue;
        };
        for suffix in discover_profile_suffixes(home, spec) {
            let dir_name = format!("{prefix}{suffix}");
            let dir_path = home.join(&dir_name);
            targets.push(IntegrationTarget {
                id: format!("{}:{suffix}", spec.id),
                name: format!("{} ({})", spec.name, dir_name.trim_start_matches('.')),
                spec,
                config_path: dir_path.join(config_file),
                skills_dir: dir_path.join("skills"),
                detect_paths: vec![dir_path],
            });
        }
    }
    targets
}

fn find_target(home: &Path, target_id: &str) -> Result<IntegrationTarget, String> {
    integration_targets(home)
        .into_iter()
        .find(|t| t.id == target_id)
        .ok_or_else(|| format!("Unknown integration: {target_id}"))
}

fn shell_quote(path: &Path) -> String {
    shell_quote_str(&path.to_string_lossy())
}

fn shell_quote_str(raw: &str) -> String {
    let escaped = raw.replace('\'', "'\\''");
    format!("'{escaped}'")
}

/// Folder, next to the scripts, for first prompts of agents opened with one (`agy -i`).
const FIRST_PROMPT_DIR: &str = "messages";

/// Makes `launch.command` pass its first prompt to the agent. The prompt goes through a
/// private file read by command substitution, because the line is typed before the login
/// shell starts, in canonical mode, where macOS cuts a line at 1024 bytes (`MAX_CANON`).
/// Inside double quotes the file's text is never expanded again by the shell.
fn prepare_first_prompt(launch: &mut messaging::LaunchRequest, dir: &Path) {
    let Some(first) = launch.first_prompt.take() else {
        return;
    };
    let path = dir.join(format!("{}.txt", first.message_id));
    launch.command = match write_private_file(&path, &first.text) {
        Ok(()) => {
            let q = shell_quote(&path);
            format!(
                "{} {} \"$(cat {q} && rm -f {q})\"",
                launch.command, first.flag
            )
        }
        Err(err) => {
            eprintln!("Orca Lite: could not write the first prompt file, typing it inline: {err}");
            format!(
                "{} {} {}",
                launch.command,
                first.flag,
                shell_quote_str(&first.text)
            )
        }
    };
}

/// Writes `content` readable only by the user (folder `0700`, file `0600` on unix).
fn write_private_file(path: &Path, content: &str) -> Result<(), String> {
    use std::io::Write;
    let dir = path
        .parent()
        .ok_or_else(|| "Invalid file path".to_string())?;
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        builder.mode(0o700);
        options.mode(0o600);
    }
    builder.create(dir).map_err(|e| e.to_string())?;
    let mut file = options.open(path).map_err(|e| e.to_string())?;
    file.write_all(content.as_bytes())
        .map_err(|e| e.to_string())
}

#[cfg(any(unix, test))]
fn build_hook_command(
    script_path: &Path,
    spec: &AgentIntegrationSpec,
    event: &HookEventSpec,
) -> String {
    let quoted = shell_quote(script_path);
    match event.stdout {
        HookStdoutMode::None => format!("{quoted} --agent {} --event {}", spec.id, event.name),
        HookStdoutMode::EmptyObject => {
            format!("{quoted} --agent {} --event {} --json", spec.id, event.name)
        }
        HookStdoutMode::StopAllow => format!(
            "{quoted} --agent {} --event {} --json-stop",
            spec.id, event.name
        ),
    }
}

fn inner_hook_is_orca(hook: &Value) -> bool {
    hook.get("command")
        .and_then(Value::as_str)
        .is_some_and(|cmd| cmd.contains(HOOK_SCRIPT_FILENAME))
}

fn hook_entry_has_orca(entry: &Value) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|hooks| hooks.iter().any(inner_hook_is_orca))
}

fn named_group_entry_has_orca(entry: &Value) -> bool {
    inner_hook_is_orca(entry) || hook_entry_has_orca(entry)
}

fn config_has_orca_hooks(root: &Value, format: HookConfigFormat) -> bool {
    match format {
        HookConfigFormat::WrappedHooks => {
            let Some(hooks_obj) = root.get("hooks").and_then(Value::as_object) else {
                return false;
            };
            hooks_obj.values().any(|arr| {
                arr.as_array()
                    .is_some_and(|entries| entries.iter().any(hook_entry_has_orca))
            })
        }
        HookConfigFormat::NamedHookGroup { .. } => {
            let Some(root_obj) = root.as_object() else {
                return false;
            };
            root_obj.values().any(|group| {
                group.as_object().is_some_and(|events| {
                    events.values().any(|arr| {
                        arr.as_array()
                            .is_some_and(|entries| entries.iter().any(named_group_entry_has_orca))
                    })
                })
            })
        }
    }
}

fn strip_orca_hooks(root: &mut Map<String, Value>, format: HookConfigFormat) {
    match format {
        HookConfigFormat::WrappedHooks => {
            let Some(hooks_obj) = root.get_mut("hooks").and_then(Value::as_object_mut) else {
                return;
            };

            let keys: Vec<String> = hooks_obj.keys().cloned().collect();
            for key in keys {
                let remove_key =
                    if let Some(arr) = hooks_obj.get_mut(&key).and_then(Value::as_array_mut) {
                        arr.retain_mut(|entry| {
                            let Some(inner_hooks) =
                                entry.get_mut("hooks").and_then(Value::as_array_mut)
                            else {
                                return true;
                            };
                            inner_hooks.retain(|h| !inner_hook_is_orca(h));
                            !inner_hooks.is_empty()
                        });
                        arr.is_empty()
                    } else {
                        false
                    };
                if remove_key {
                    hooks_obj.remove(&key);
                }
            }

            if hooks_obj.is_empty() {
                root.remove("hooks");
            }
        }
        HookConfigFormat::NamedHookGroup { .. } => {
            let group_keys: Vec<String> = root.keys().cloned().collect();
            for group_key in group_keys {
                let remove_group = if let Some(group_obj) =
                    root.get_mut(&group_key).and_then(Value::as_object_mut)
                {
                    let mut removed_any = false;
                    let event_keys: Vec<String> = group_obj.keys().cloned().collect();
                    for event_key in event_keys {
                        let remove_event = if let Some(arr) =
                            group_obj.get_mut(&event_key).and_then(Value::as_array_mut)
                        {
                            arr.retain_mut(|entry| {
                                if let Some(inner_hooks) =
                                    entry.get_mut("hooks").and_then(Value::as_array_mut)
                                {
                                    let before = inner_hooks.len();
                                    inner_hooks.retain(|h| !inner_hook_is_orca(h));
                                    if inner_hooks.len() < before {
                                        removed_any = true;
                                    }
                                    !inner_hooks.is_empty()
                                } else if inner_hook_is_orca(entry) {
                                    removed_any = true;
                                    false
                                } else {
                                    true
                                }
                            });
                            arr.is_empty()
                        } else {
                            false
                        };
                        if remove_event {
                            group_obj.remove(&event_key);
                        }
                    }
                    removed_any && group_obj.values().all(|v| !v.is_array())
                } else {
                    false
                };
                if remove_group {
                    root.remove(&group_key);
                }
            }
        }
    }
}

fn parse_config_root(existing_json: Option<&str>) -> Result<Value, String> {
    match existing_json {
        Some(raw) if !raw.trim().is_empty() => serde_json::from_str::<Value>(raw)
            .map_err(|e| format!("Invalid JSON configuration file: {e}")),
        _ => Ok(Value::Object(Map::new())),
    }
}

fn serialize_config_root(root_val: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(root_val)
        .map(|s| format!("{s}\n"))
        .map_err(|e| format!("Failed to serialize JSON: {e}"))
}

#[cfg(any(unix, test))]
fn merge_install_hooks_value(
    mut root_val: Value,
    script_path: &Path,
    spec: &AgentIntegrationSpec,
) -> Result<String, String> {
    let root_obj = root_val
        .as_object_mut()
        .ok_or_else(|| "Configuration file must be a JSON object".to_string())?;

    strip_orca_hooks(root_obj, spec.format);

    match spec.format {
        HookConfigFormat::WrappedHooks => {
            let hooks_obj = root_obj
                .entry("hooks".to_string())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or_else(|| "The 'hooks' field in config is not a JSON object".to_string())?;

            for event in spec.events {
                let command = build_hook_command(script_path, spec, event);
                let mut new_entry = json!({
                    "hooks": [
                        {
                            "type": "command",
                            "command": command,
                        }
                    ]
                });
                if let Some(matcher) = event.matcher {
                    new_entry["matcher"] = Value::String(matcher.to_string());
                }

                let arr = hooks_obj
                    .entry(event.name.to_string())
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .ok_or_else(|| {
                        format!(
                            "The 'hooks.{}' field in config is not a JSON array",
                            event.name
                        )
                    })?;
                arr.push(new_entry);
            }
        }
        HookConfigFormat::NamedHookGroup { group_key } => {
            let group_obj = root_obj
                .entry(group_key.to_string())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or_else(|| format!("The '{group_key}' field in config is not a JSON object"))?;

            for event in spec.events {
                let command = build_hook_command(script_path, spec, event);
                let handler = json!({
                    "type": "command",
                    "command": command,
                    "timeout": 10,
                });
                let new_entry = if let Some(matcher) = event.matcher {
                    json!({
                        "matcher": matcher,
                        "hooks": [handler],
                    })
                } else {
                    handler
                };

                let arr = group_obj
                    .entry(event.name.to_string())
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .ok_or_else(|| {
                        format!(
                            "The '{group_key}.{}' field in config is not a JSON array",
                            event.name
                        )
                    })?;
                arr.push(new_entry);
            }
        }
    }

    serialize_config_root(&root_val)
}

#[cfg(any(unix, test))]
fn merge_install_hooks(
    existing_json: Option<&str>,
    script_path: &Path,
    spec: &AgentIntegrationSpec,
) -> Result<String, String> {
    let root_val = parse_config_root(existing_json)?;
    merge_install_hooks_value(root_val, script_path, spec)
}

fn merge_uninstall_hooks(existing_json: &str, format: HookConfigFormat) -> Result<String, String> {
    let mut root_val = parse_config_root(Some(existing_json))?;
    let root_obj = root_val
        .as_object_mut()
        .ok_or_else(|| "Configuration file must be a JSON object".to_string())?;

    strip_orca_hooks(root_obj, format);
    serialize_config_root(&root_val)
}

fn inspect_integrations(home: &Path) -> Vec<AgentIntegrationInfo> {
    integration_targets(home)
        .into_iter()
        .map(|target| {
            let installed = fs::read_to_string(&target.config_path)
                .ok()
                .filter(|raw| raw.contains(HOOK_SCRIPT_FILENAME))
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .is_some_and(|val| config_has_orca_hooks(&val, target.spec.format));

            AgentIntegrationInfo {
                detected: target.detect_paths.iter().any(|path| path.is_dir()),
                config_path: target.config_path.to_string_lossy().to_string(),
                id: target.id,
                name: target.name,
                installed,
            }
        })
        .collect()
}

pub async fn get_agent_integrations(
    server: &AgentHookServer,
) -> Result<Vec<AgentIntegrationInfo>, String> {
    let home = server.home_dir.clone();
    async_runtime::spawn_blocking(move || inspect_integrations(&home))
        .await
        .map_err(|e| format!("Task failed: {e}"))
}

pub async fn install_agent_hook(
    agent_id: String,
    server: &AgentHookServer,
) -> Result<Vec<AgentIntegrationInfo>, String> {
    #[cfg(not(unix))]
    {
        let _ = (agent_id, server);
        Err(
            "Automatic hook installation is not yet supported on this operating system."
                .to_string(),
        )
    }

    #[cfg(unix)]
    {
        if !server.is_enabled() {
            return Err(
                "The agent status server failed to start; please restart Orca Lite.".to_string(),
            );
        }
        let home = server.home_dir.clone();
        let script_path = server.script_path().to_path_buf();
        let config_lock = Arc::clone(&server.config_lock);

        async_runtime::spawn_blocking(move || {
            let _guard = config_lock.lock().unwrap_or_else(PoisonError::into_inner);
            let target = find_target(&home, &agent_id)?;
            ensure_hook_script(&script_path)?;
            let config_path = target.config_path;
            let spec = target.spec;

            let existing = match fs::read_to_string(&config_path) {
                Ok(raw) => Some(raw),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(format!("Failed to read config: {e}")),
            };

            let updated = merge_install_hooks(existing.as_deref(), &script_path, spec)?;
            write_config_if_changed(&config_path, existing.as_deref(), &updated)?;
            install_skill(&target.skills_dir)?;

            Ok(inspect_integrations(&home))
        })
        .await
        .map_err(|e| format!("Task failed: {e}"))?
    }
}

pub async fn uninstall_agent_hook(
    agent_id: String,
    server: &AgentHookServer,
) -> Result<Vec<AgentIntegrationInfo>, String> {
    let home = server.home_dir.clone();
    let config_lock = Arc::clone(&server.config_lock);

    async_runtime::spawn_blocking(move || {
        let _guard = config_lock.lock().unwrap_or_else(PoisonError::into_inner);
        let target = find_target(&home, &agent_id)?;
        let config_path = target.config_path;
        let format = target.spec.format;
        match fs::read_to_string(&config_path) {
            Ok(raw) => {
                let updated = merge_uninstall_hooks(&raw, format)?;
                write_config_if_changed(&config_path, Some(&raw), &updated)?;
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Failed to read config: {e}")),
        }
        remove_skill(&target.skills_dir);

        Ok(inspect_integrations(&home))
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_spec(agent_id: &str) -> Option<&'static AgentIntegrationSpec> {
        AGENT_SPECS.iter().find(|s| s.id == agent_id)
    }

    #[test]
    fn parses_claude_lifecycle_events() {
        let ev = parse_hook_event(
            "term_1",
            Some("pty_1"),
            Some("claude"),
            Some("UserPromptSubmit"),
            None,
            br#"{"hook_event_name":"UserPromptSubmit","tool_input":{"huge":[1,2,3]}}"#,
        )
        .expect("should parse working");
        assert_eq!(ev.status, AgentStatus::Working);
        assert_eq!(ev.pty_id.as_deref(), Some("pty_1"));
        assert_eq!(ev.agent_name.as_deref(), Some("Claude Code"));
        assert_eq!(ev.reason, None);
        assert_eq!(ev.message, None);
        assert!(ev.prompt_submitted);

        let ask = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("PreToolUse"),
            None,
            br#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion"}"#,
        )
        .expect("should parse AskUserQuestion as waiting");
        assert_eq!(ask.status, AgentStatus::Waiting);
        assert_eq!(ask.reason, Some(AgentStatusReason::Question));

        let perm = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("Notification"),
            None,
            br#"{"hook_event_name":"Notification","notification_type":"permission_prompt","message":"Allow Bash?"}"#,
        )
        .expect("should parse permission notification");
        assert_eq!(perm.status, AgentStatus::Waiting);
        assert_eq!(perm.reason, Some(AgentStatusReason::Permission));
        assert_eq!(perm.message.as_deref(), Some("Allow Bash?"));

        let auth = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("Notification"),
            None,
            br#"{"hook_event_name":"Notification","notification_type":"auth_success"}"#,
        );
        assert_eq!(auth, None);

        let idle_prompt = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("Notification"),
            None,
            br#"{"hook_event_name":"Notification","notification_type":"idle_prompt"}"#,
        );
        assert_eq!(idle_prompt, None);

        let stop = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("Stop"),
            None,
            br#"{"hook_event_name":"Stop"}"#,
        )
        .expect("should parse stop");
        assert_eq!(stop.status, AgentStatus::Done);
        assert_eq!(stop.reason, None);

        let stop_fail = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("StopFailure"),
            None,
            br#"{"hook_event_name":"StopFailure"}"#,
        )
        .expect("should parse stop failure as done with error reason");
        assert_eq!(stop_fail.status, AgentStatus::Done);
        assert_eq!(stop_fail.reason, Some(AgentStatusReason::Error));

        let end = parse_hook_event(
            "term_1",
            None,
            Some("claude"),
            Some("SessionEnd"),
            None,
            br#"{"hook_event_name":"SessionEnd"}"#,
        )
        .expect("should parse session end");
        assert_eq!(end.status, AgentStatus::Idle);
    }

    #[test]
    fn session_start_is_idle_and_skips_compaction_for_claude_and_codex() {
        for agent in ["claude", "codex"] {
            let ev = parse_hook_event(
                "term_s",
                None,
                Some(agent),
                Some("SessionStart"),
                None,
                br#"{"hook_event_name":"SessionStart","source":"startup"}"#,
            )
            .expect("session start parses");
            assert_eq!(ev.status, AgentStatus::Idle);

            let spec = find_spec(agent).unwrap();
            let script = Path::new("/Users/test/orca-hook.sh");
            let installed = merge_install_hooks(None, script, spec).unwrap();
            let val: Value = serde_json::from_str(&installed).unwrap();
            assert_eq!(
                val["hooks"]["SessionStart"][0]["matcher"],
                "startup|resume|clear"
            );
        }
    }

    #[test]
    fn parses_codex_and_generic_events() {
        let codex_legacy = parse_hook_event(
            "term_2",
            None,
            Some("codex"),
            None,
            None,
            br#"{"type":"agent-turn-complete"}"#,
        )
        .expect("should parse codex notify");
        assert_eq!(codex_legacy.status, AgentStatus::Done);
        assert_eq!(codex_legacy.agent_name.as_deref(), Some("Codex CLI"));

        // Explicit event_hint must take precedence over generic payload "type".
        let shadowed = parse_hook_event(
            "term_2",
            None,
            Some("claude"),
            Some("Stop"),
            None,
            br#"{"type":"generic_payload"}"#,
        )
        .expect("event_hint should not be shadowed by payload.type");
        assert_eq!(shadowed.status, AgentStatus::Done);

        let direct = parse_hook_event(
            "term_4",
            None,
            Some("opencode"),
            None,
            Some("waiting"),
            r#"{"message":"Needs confirmation"}"#.as_bytes(),
        )
        .expect("should parse direct state override");
        assert_eq!(direct.status, AgentStatus::Waiting);
        assert_eq!(direct.agent_name.as_deref(), Some("opencode"));
        assert_eq!(direct.message.as_deref(), Some("Needs confirmation"));
    }

    #[test]
    fn merge_install_and_uninstall_preserves_existing_and_colocated_user_hooks() {
        let spec = find_spec("claude").unwrap();
        let script =
            Path::new("/Users/test/Library/Application Support/orca-lite/hooks/orca-hook.sh");
        let existing = r#"{
  "model": "sonnet",
  "hooks": {
    "Stop": [
      {
        "hooks": [
          { "type": "command", "command": "/usr/local/bin/my-custom-hook.sh" },
          { "type": "command", "command": "'/old/path/orca-hook.sh' --agent claude --event Stop" }
        ]
      }
    ]
  }
}"#;

        let installed = merge_install_hooks(Some(existing), script, spec).unwrap();
        let val: Value = serde_json::from_str(&installed).unwrap();
        assert_eq!(val["model"], "sonnet");
        assert!(config_has_orca_hooks(&val, spec.format));
        let stop_entries = val["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop_entries.len(), 2);
        assert_eq!(stop_entries[0]["hooks"].as_array().unwrap().len(), 1);
        assert_eq!(
            stop_entries[0]["hooks"][0]["command"].as_str(),
            Some("/usr/local/bin/my-custom-hook.sh")
        );
        assert!(stop_entries[1]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .contains("'/Users/test/Library/Application Support/orca-lite/hooks/orca-hook.sh'"));

        // Re-installing must be idempotent (no duplicate entries).
        let reinstalled = merge_install_hooks(Some(&installed), script, spec).unwrap();
        let val2: Value = serde_json::from_str(&reinstalled).unwrap();
        assert_eq!(val2["hooks"]["Stop"].as_array().unwrap().len(), 2);

        // Uninstalling must keep user's custom hook and model intact.
        let uninstalled = merge_uninstall_hooks(&reinstalled, spec.format).unwrap();
        let val3: Value = serde_json::from_str(&uninstalled).unwrap();
        assert_eq!(val3["model"], "sonnet");
        assert!(!config_has_orca_hooks(&val3, spec.format));
        assert_eq!(val3["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert!(val3["hooks"].get("UserPromptSubmit").is_none());

        // Unexpected schema must fail safely rather than clobbering user data.
        assert!(merge_install_hooks(Some(r#"{"hooks":"invalid"}"#), script, spec).is_err());
        assert!(merge_install_hooks(Some(r#"{"hooks":{"Stop":{}}}"#), script, spec).is_err());
    }

    #[test]
    fn parses_grok_lifecycle_events() {
        let parse = |event: &str, body: &[u8]| {
            parse_hook_event(
                "term_g",
                Some("pty_g"),
                Some("grok"),
                Some(event),
                None,
                body,
            )
        };

        let working = parse(
            "PreToolUse",
            br#"{"hookEventName":"pre_tool_use","hook_event_name":"PreToolUse","tool_name":"run_terminal_command"}"#,
        )
        .expect("tool use is working");
        assert_eq!(working.status, AgentStatus::Working);
        assert_eq!(working.agent_name.as_deref(), Some("Grok CLI"));

        let started = parse(
            "SessionStart",
            br#"{"hookEventName":"session_start","hook_event_name":"SessionStart"}"#,
        )
        .expect("fresh session is idle");
        assert_eq!(started.status, AgentStatus::Idle);

        let done = parse("Stop", br#"{"hook_event_name":"Stop","reason":"end_turn"}"#)
            .expect("stop is done");
        assert_eq!(done.status, AgentStatus::Done);

        let cancelled = parse(
            "StopCancelled",
            br#"{"hook_event_name":"StopCancelled","reason":"user_interrupt"}"#,
        )
        .expect("cancelled turn is idle");
        assert_eq!(cancelled.status, AgentStatus::Idle);

        let perm = parse(
            "Notification",
            br#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#,
        )
        .expect("permission prompt is waiting");
        assert_eq!(perm.status, AgentStatus::Waiting);
        assert_eq!(perm.reason, Some(AgentStatusReason::Permission));

        // `task_complete` rides along with `Stop`; it must not flip Done back to Waiting.
        assert!(parse(
            "Notification",
            br#"{"hook_event_name":"Notification","notification_type":"task_complete"}"#,
        )
        .is_none());
    }

    #[test]
    fn parses_grok_payload_with_both_key_spellings() {
        let parse = |event: &str, body: &[u8]| {
            parse_hook_event(
                "term_g",
                Some("pty_g"),
                Some("grok"),
                Some(event),
                None,
                body,
            )
        };

        // Grok copies camelCase and snake_case into the same object. Serde alias
        // used to reject that as a duplicate field, drop the type, and mark waiting.
        assert!(parse(
            "Notification",
            br#"{"hookEventName":"notification","hook_event_name":"Notification","notificationType":"task_complete","notification_type":"task_complete","message":"Background task completed"}"#,
        )
        .is_none());
        assert!(parse(
            "Notification",
            br#"{"hookEventName":"notification","hook_event_name":"Notification","notificationType":"idle_prompt","notification_type":"idle_prompt"}"#,
        )
        .is_none());

        let perm = parse(
            "Notification",
            br#"{"hookEventName":"notification","hook_event_name":"Notification","notificationType":"permission_prompt","notification_type":"permission_prompt","message":"Allow Bash?"}"#,
        )
        .expect("permission prompt is waiting");
        assert_eq!(perm.status, AgentStatus::Waiting);
        assert_eq!(perm.reason, Some(AgentStatusReason::Permission));
        assert_eq!(perm.message.as_deref(), Some("Allow Bash?"));

        let ask = parse(
            "PreToolUse",
            br#"{"hookEventName":"pre_tool_use","hook_event_name":"PreToolUse","toolName":"ask_question","tool_name":"ask_question"}"#,
        )
        .expect("ask_question is waiting");
        assert_eq!(ask.status, AgentStatus::Waiting);
        assert_eq!(ask.reason, Some(AgentStatusReason::Question));
    }

    #[test]
    fn grok_install_writes_its_own_hook_file() {
        let spec = find_spec("grok").unwrap();
        assert_eq!(spec.file_rel, ".grok/hooks/orca-lite.json");
        let script = Path::new("/Users/test/orca-lite/hooks/orca-hook.sh");

        let installed = merge_install_hooks(None, script, spec).unwrap();
        let val: Value = serde_json::from_str(&installed).unwrap();
        assert!(config_has_orca_hooks(&val, spec.format));
        assert_eq!(
            val["hooks"]["StopCancelled"][0]["hooks"][0]["command"].as_str(),
            Some("'/Users/test/orca-lite/hooks/orca-hook.sh' --agent grok --event StopCancelled")
        );
        assert_eq!(val["hooks"]["PreToolUse"][0]["matcher"], "*");
        assert!(val["hooks"]["SessionStart"][0].get("matcher").is_none());

        let uninstalled = merge_uninstall_hooks(&installed, spec.format).unwrap();
        let val2: Value = serde_json::from_str(&uninstalled).unwrap();
        assert!(!config_has_orca_hooks(&val2, spec.format));
    }

    #[test]
    fn parses_antigravity_lifecycle_events() {
        let pre = parse_hook_event(
            "term_ag",
            Some("pty_ag"),
            Some("antigravity"),
            Some("PreInvocation"),
            None,
            br#"{"hookEventName":"PreInvocation","invocationNum":0,"initialNumSteps":1}"#,
        )
        .expect("should parse PreInvocation");
        assert_eq!(pre.status, AgentStatus::Working);
        assert_eq!(pre.agent_name.as_deref(), Some("Antigravity CLI"));
        assert_eq!(pre.reason, None);
        assert!(pre.prompt_submitted);

        let post = parse_hook_event(
            "term_ag",
            None,
            Some("agy"),
            Some("PostInvocation"),
            None,
            br#"{"hookEventName":"PostInvocation","invocationNum":1}"#,
        )
        .expect("should parse PostInvocation");
        assert_eq!(post.status, AgentStatus::Working);
        assert_eq!(post.agent_name.as_deref(), Some("Antigravity CLI"));

        let tool = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("PreToolUse"),
            None,
            br#"{"hookEventName":"PreToolUse","toolCall":{"id":"c1","name":"run_command","args":{"CommandLine":"ls"}}}"#,
        )
        .expect("should parse regular PreToolUse");
        assert_eq!(tool.status, AgentStatus::Working);
        assert_eq!(tool.reason, None);

        let question = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("PreToolUse"),
            None,
            br#"{"hookEventName":"PreToolUse","toolCall":{"id":"c2","name":"ask_question","args":{"questions":[]}}}"#,
        )
        .expect("should parse ask_question as waiting");
        assert_eq!(question.status, AgentStatus::Waiting);
        assert_eq!(question.reason, Some(AgentStatusReason::Question));

        // PostToolUse error should not leak into a working badge message.
        let post_tool = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("PostToolUse"),
            None,
            br#"{"hookEventName":"PostToolUse","toolCall":{"id":"c1","name":"run_command"},"error":"exit status 1"}"#,
        )
        .expect("should parse PostToolUse");
        assert_eq!(post_tool.status, AgentStatus::Working);
        assert_eq!(post_tool.message, None);

        let stop_ok = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("Stop"),
            None,
            br#"{"hookEventName":"Stop","terminationReason":"NO_TOOL_CALL","fullyIdle":true}"#,
        )
        .expect("should parse normal Stop");
        assert_eq!(stop_ok.status, AgentStatus::Done);
        assert_eq!(stop_ok.reason, None);

        let stop_err = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("Stop"),
            None,
            br#"{"hookEventName":"Stop","terminationReason":"ERROR","error":"Rate limit exceeded"}"#,
        )
        .expect("should parse error Stop");
        assert_eq!(stop_err.status, AgentStatus::Done);
        assert_eq!(stop_err.reason, Some(AgentStatusReason::Error));
        assert_eq!(stop_err.message.as_deref(), Some("Rate limit exceeded"));

        let stop_cancel = parse_hook_event(
            "term_ag",
            None,
            Some("antigravity"),
            Some("Stop"),
            None,
            br#"{"hookEventName":"Stop","terminationReason":"USER_CANCELED"}"#,
        )
        .expect("should parse canceled Stop as idle");
        assert_eq!(stop_cancel.status, AgentStatus::Idle);
        assert_eq!(stop_cancel.reason, None);
    }

    #[test]
    fn antigravity_install_and_uninstall_uses_named_group_and_preserves_other_hooks() {
        let spec = find_spec("antigravity").unwrap();
        let script = Path::new("/tmp/orca-hook.sh");
        let existing = r#"{
  "orca-status": {
    "Stop": [
      { "type": "command", "command": "/Users/test/.orca/agent-hooks/antigravity-hook.sh", "timeout": 10 }
    ]
  },
  "disabled-user-hook": {
    "enabled": false
  }
}"#;

        let installed = merge_install_hooks(Some(existing), script, spec).unwrap();
        let val: Value = serde_json::from_str(&installed).unwrap();
        assert!(config_has_orca_hooks(&val, spec.format));
        assert!(val["orca-status"]["Stop"].is_array());
        assert_eq!(val["disabled-user-hook"]["enabled"], false);

        // Flat events: PreInvocation, PostInvocation, Stop
        let pre_inv = val["orca-lite"]["PreInvocation"][0]["command"]
            .as_str()
            .unwrap();
        assert!(pre_inv.contains("--agent antigravity --event PreInvocation --json"));
        assert!(val["orca-lite"]["PreInvocation"][0].get("hooks").is_none());

        let stop_cmd = val["orca-lite"]["Stop"][0]["command"].as_str().unwrap();
        assert!(stop_cmd.contains("--agent antigravity --event Stop --json-stop"));

        // Grouped tool events: PreToolUse (no stdout flag), PostToolUse (--json)
        assert_eq!(val["orca-lite"]["PreToolUse"][0]["matcher"], "*");
        let pre_tool_cmd = val["orca-lite"]["PreToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(pre_tool_cmd.contains("--agent antigravity --event PreToolUse"));
        assert!(!pre_tool_cmd.contains("--json"));

        assert_eq!(val["orca-lite"]["PostToolUse"][0]["matcher"], "*");
        let post_tool_cmd = val["orca-lite"]["PostToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(post_tool_cmd.contains("--agent antigravity --event PostToolUse --json"));

        // Re-install must be idempotent.
        let reinstalled = merge_install_hooks(Some(&installed), script, spec).unwrap();
        let val2: Value = serde_json::from_str(&reinstalled).unwrap();
        assert_eq!(val2["orca-lite"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(val2["orca-lite"]["PreToolUse"].as_array().unwrap().len(), 1);

        // Uninstall must remove only orca-lite and preserve sibling hook groups.
        let uninstalled = merge_uninstall_hooks(&reinstalled, spec.format).unwrap();
        let val3: Value = serde_json::from_str(&uninstalled).unwrap();
        assert!(!config_has_orca_hooks(&val3, spec.format));
        assert!(val3.get("orca-lite").is_none());
        assert!(val3["orca-status"]["Stop"].is_array());
        assert_eq!(val3["disabled-user-hook"]["enabled"], false);

        // Malformed schema must fail safely.
        assert!(merge_install_hooks(Some(r#"{"orca-lite":"bad"}"#), script, spec).is_err());
        assert!(merge_install_hooks(Some(r#"{"orca-lite":{"Stop":{}}}"#), script, spec).is_err());
    }

    #[test]
    fn http_parser_extracts_headers() {
        let raw = b"POST /hook HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Orca-Token: secret123\r\nX-Orca-Tab-Id: term_9\r\nContent-Length: 2\r\n\r\n{}";
        let end = find_header_end(raw).expect("should find header delimiter");
        let (method, path, headers) =
            parse_http_headers(&raw[..end]).expect("should parse http headers");
        assert_eq!(method, "POST");
        assert_eq!(path, "/hook");
        assert_eq!(
            headers.get("x-orca-token").map(String::as_str),
            Some("secret123")
        );
        assert_eq!(
            headers.get("x-orca-tab-id").map(String::as_str),
            Some("term_9")
        );
    }

    #[test]
    fn discovers_claude_profiles_and_syncs_hooks_into_them() {
        let home =
            std::env::temp_dir().join(format!("orca-lite-profiles-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let script = home.join("hooks").join(HOOK_SCRIPT_FILENAME);
        let spec = find_spec("claude").unwrap();

        // Default config with hooks installed and a user setting to preserve.
        let default_cfg = home.join(".claude/settings.json");
        fs::create_dir_all(default_cfg.parent().unwrap()).unwrap();
        let installed = merge_install_hooks(Some(r#"{"model":"opus"}"#), &script, spec).unwrap();
        fs::write(&default_cfg, installed).unwrap();

        // Real profiles: one with settings.json, one only with .claude.json.
        fs::create_dir_all(home.join(".claude-work")).unwrap();
        fs::write(
            home.join(".claude-work/settings.json"),
            r#"{"model":"sonnet"}"#,
        )
        .unwrap();
        fs::create_dir_all(home.join(".claude-fresh")).unwrap();
        fs::write(home.join(".claude-fresh/.claude.json"), "{}").unwrap();
        // Not profiles: no marker file, a plain file, and invalid JSON settings.
        fs::create_dir_all(home.join(".claude-backup")).unwrap();
        fs::write(home.join(".claude-notes"), "x").unwrap();
        fs::create_dir_all(home.join(".claude-broken")).unwrap();
        fs::write(home.join(".claude-broken/settings.json"), "{not json").unwrap();

        let ids: Vec<String> = integration_targets(&home)
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(
            ids,
            [
                "claude",
                "claude:broken",
                "claude:fresh",
                "claude:work",
                "codex",
                "antigravity",
                "grok"
            ]
        );
        let work = find_target(&home, "claude:work").unwrap();
        assert_eq!(work.name, "Claude Code (claude-work)");
        assert!(find_target(&home, "claude:backup").is_err());

        sync_installed_hooks(&home, &script);

        // Profiles never get hooks without an explicit install.
        assert_eq!(
            fs::read_to_string(home.join(".claude-work/settings.json")).unwrap(),
            r#"{"model":"sonnet"}"#
        );
        assert!(!home.join(".claude-fresh/settings.json").exists());
        assert_eq!(
            fs::read_to_string(home.join(".claude-broken/settings.json")).unwrap(),
            "{not json"
        );

        // A profile installed with an outdated event list gets refreshed, keeping its settings.
        let stale = r#"{"model":"sonnet","hooks":{"Stop":[{"hooks":[{"type":"command","command":"'/old/orca-hook.sh' --agent claude --event Stop"}]}]}}"#;
        fs::write(home.join(".claude-work/settings.json"), stale).unwrap();
        sync_installed_hooks(&home, &script);
        let work_val: Value = serde_json::from_str(
            &fs::read_to_string(home.join(".claude-work/settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(work_val["model"], "sonnet");
        assert!(work_val["hooks"]["UserPromptSubmit"].is_array());
        assert!(!work_val.to_string().contains("/old/orca-hook.sh"));

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn config_writes_keep_key_order_formatting_symlinks_and_permissions() {
        let dir = std::env::temp_dir().join(format!("orca-lite-write-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let spec = find_spec("claude").unwrap();
        let script = dir.join(HOOK_SCRIPT_FILENAME);

        // Key order survives an install (serde_json `preserve_order`).
        let installed = merge_install_hooks(
            Some(r#"{"zeta":1,"alpha":2,"model":"opus"}"#),
            &script,
            spec,
        )
        .unwrap();
        let zeta = installed.find("\"zeta\"").unwrap();
        let alpha = installed.find("\"alpha\"").unwrap();
        let model = installed.find("\"model\"").unwrap();
        assert!(zeta < alpha && alpha < model);

        // Same JSON content in a different format is not rewritten.
        let cfg = dir.join("settings.json");
        let four_spaces =
            serde_json::to_string_pretty(&serde_json::from_str::<Value>(&installed).unwrap())
                .unwrap()
                .replace("\n  ", "\n    ");
        fs::write(&cfg, &four_spaces).unwrap();
        write_config_if_changed(&cfg, Some(&four_spaces), &installed).unwrap();
        assert_eq!(fs::read_to_string(&cfg).unwrap(), four_spaces);

        #[cfg(unix)]
        {
            use std::os::unix::fs::{symlink, PermissionsExt};
            // Writes go through a symlink to the real file and keep its 0600 mode.
            let real = dir.join("real-settings.json");
            fs::write(&real, "{}").unwrap();
            fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
            let link = dir.join("linked-settings.json");
            symlink(&real, &link).unwrap();

            write_config_if_changed(&link, Some("{}"), &installed).unwrap();
            assert!(fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink());
            assert_eq!(fs::read_to_string(&real).unwrap(), installed);
            assert_eq!(
                fs::metadata(&real).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn hook_script_posts_events_end_to_end_over_loopback() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let port = listener.local_addr().expect("addr").port();

            let temp_dir =
                std::env::temp_dir().join(format!("orca-lite-hook-test-{}", std::process::id()));
            let script_path = temp_dir.join(HOOK_SCRIPT_FILENAME);
            ensure_hook_script(&script_path).expect("write script");

            let server_task = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let req = read_http_request(&mut stream).await.expect("read http");
                write_http_response(&mut stream, "200 OK", "{}").await;
                req
            });

            let script_for_cmd = script_path.clone();
            let output = tokio::task::spawn_blocking(move || {
                use std::io::Write;
                use std::process::{Command, Stdio};
                let mut child = Command::new(&script_for_cmd)
                    .args(["--agent", "claude", "--event", "Elicitation"])
                    .env(
                        "ORCA_LITE_HOOK_URL",
                        format!("http://127.0.0.1:{port}/hook"),
                    )
                    .env("ORCA_LITE_HOOK_TOKEN", "tok_e2e")
                    .env("ORCA_LITE_TAB_ID", "term_e2e")
                    .env("ORCA_LITE_PTY_ID", "pty_e2e")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .expect("spawn hook script");
                child
                    .stdin
                    .as_mut()
                    .unwrap()
                    .write_all(
                        br#"{"hook_event_name":"Elicitation","message":"Escolha uma opcao"}"#,
                    )
                    .unwrap();
                child.wait_with_output().expect("wait hook script")
            })
            .await
            .expect("join blocking");

            assert!(output.status.success());
            let req = server_task.await.expect("join server");
            assert_eq!(req.method, "POST");
            assert_eq!(req.path, "/hook");
            assert_eq!(
                req.headers.get("x-orca-token").map(String::as_str),
                Some("tok_e2e")
            );
            assert_eq!(
                req.headers.get("x-orca-pty-id").map(String::as_str),
                Some("pty_e2e")
            );

            let ev = parse_hook_event(
                req.headers
                    .get("x-orca-tab-id")
                    .map(String::as_str)
                    .unwrap_or(""),
                req.headers.get("x-orca-pty-id").map(String::as_str),
                req.headers.get("x-orca-agent").map(String::as_str),
                req.headers.get("x-orca-event").map(String::as_str),
                req.headers.get("x-orca-state").map(String::as_str),
                &req.body,
            )
            .expect("parsed event");
            assert_eq!(ev.tab_id, "term_e2e");
            assert_eq!(ev.pty_id.as_deref(), Some("pty_e2e"));
            assert_eq!(ev.status, AgentStatus::Waiting);
            assert_eq!(ev.reason, Some(AgentStatusReason::Question));
            assert_eq!(ev.agent_name.as_deref(), Some("Claude Code"));
            assert_eq!(ev.message.as_deref(), Some("Escolha uma opcao"));

            // A terminal of an earlier launch carries a dead URL; its endpoint file wins.
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let port = listener.local_addr().expect("addr").port();
            let endpoint = temp_dir.join(ENDPOINTS_DIR).join("pty_old");
            let url = format!("http://127.0.0.1:{port}/hook");
            write_endpoint(&endpoint, &url, "tok_new").expect("write endpoint");
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&endpoint).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600);
            }
            let server_task = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let req = read_http_request(&mut stream).await.expect("read http");
                write_http_response(&mut stream, "200 OK", "{}").await;
                req
            });
            let script = script_path.clone();
            tokio::task::spawn_blocking(move || {
                let status = std::process::Command::new(&script)
                    .args(["--agent", "claude", "--event", "Stop", "{}"])
                    .env("ORCA_LITE_HOOK_URL", "http://127.0.0.1:1/hook")
                    .env("ORCA_LITE_HOOK_TOKEN", "tok_old")
                    .env("ORCA_LITE_HOOK_ENDPOINT", &endpoint)
                    .env("ORCA_LITE_TAB_ID", "term_old")
                    .status()
                    .expect("run hook script");
                assert!(status.success());
            })
            .await
            .expect("join blocking");
            let req = tokio::time::timeout(Duration::from_secs(5), server_task)
                .await
                .expect("hook reached the new endpoint")
                .expect("join server");
            let header = |name: &str| req.headers.get(name).map(String::as_str);
            assert_eq!(header("x-orca-token"), Some("tok_new"));
            assert_eq!(header("x-orca-tab-id"), Some("term_old"));

            // With the app closed, the news waits in a file: no endpoint, then a dead one.
            let server = AgentHookServer {
                url: "http://127.0.0.1:1/hook".into(),
                token: Arc::from("tok"),
                script_path: script_path.clone(),
                home_dir: temp_dir.clone(),
                config_lock: Arc::default(),
            };
            let run = |pty: &str, event: &str, payload: &str| {
                let status = std::process::Command::new(&script_path)
                    .args(["--agent", "claude", "--event", event, payload])
                    .env("ORCA_LITE_HOOK_ENDPOINT", server.endpoint_path(pty))
                    .env("ORCA_LITE_TAB_ID", "term_z")
                    .status()
                    .expect("run hook script");
                assert!(status.success());
                server.read_last("term_z", pty).expect("news")
            };
            let news = run("pty_z", "PermissionRequest", r#"{"message":"Posso?"}"#);
            assert_eq!(news.status, AgentStatus::Waiting);
            assert_eq!(news.reason, Some(AgentStatusReason::Permission));
            assert_eq!(news.agent_name.as_deref(), Some("Claude Code"));
            assert_eq!(news.message.as_deref(), Some("Posso?"));
            server.publish("pty_z");
            let news = run("pty_z", "PostToolUse", r#"{"tool_response":"secret"}"#);
            assert_eq!(news.status, AgentStatus::Working);
            let kept = fs::read_to_string(server.last_path("pty_z")).unwrap();
            assert!(!kept.contains("secret"), "{kept}");

            let last = LastStatus {
                agent: "Codex CLI".into(),
                status: AgentStatus::Done,
                message: Some("two\nlines".into()),
            };
            server.write_last("pty_z", Some(&last));
            let news = server.read_last("term_z", "pty_z").unwrap();
            assert_eq!(news.status, AgentStatus::Done);
            assert_eq!(news.agent_name.as_deref(), Some("Codex CLI"));
            server.keep_endpoints(|pty| pty == "pty_z");
            assert!(server.read_last("term_z", "pty_z").is_some());
            server.keep_endpoints(|_| false);
            assert!(server.read_last("term_z", "pty_z").is_none());

            // Outside Orca Lite, --json and --json-stop must still emit valid protojson stdout.
            let script_for_stdout = script_path.clone();
            let (json_out, stop_out) = tokio::task::spawn_blocking(move || {
                use std::process::{Command, Stdio};
                let empty_obj = Command::new(&script_for_stdout)
                    .args([
                        "--agent",
                        "antigravity",
                        "--event",
                        "PreInvocation",
                        "--json",
                    ])
                    .env_remove("ORCA_LITE_HOOK_URL")
                    .env_remove("ORCA_LITE_HOOK_TOKEN")
                    .env_remove("ORCA_LITE_TAB_ID")
                    .stdin(Stdio::null())
                    .output()
                    .expect("run --json");
                let stop_obj = Command::new(&script_for_stdout)
                    .args(["--agent", "antigravity", "--event", "Stop", "--json-stop"])
                    .env_remove("ORCA_LITE_HOOK_URL")
                    .env_remove("ORCA_LITE_HOOK_TOKEN")
                    .env_remove("ORCA_LITE_TAB_ID")
                    .stdin(Stdio::null())
                    .output()
                    .expect("run --json-stop");
                assert!(empty_obj.status.success());
                assert!(stop_obj.status.success());
                (
                    String::from_utf8(empty_obj.stdout).unwrap(),
                    String::from_utf8(stop_obj.stdout).unwrap(),
                )
            })
            .await
            .expect("join stdout check");
            assert_eq!(json_out.trim(), "{}");
            assert_eq!(stop_out.trim(), r#"{"decision":""}"#);

            let _ = fs::remove_dir_all(&temp_dir);
        });
    }

    // Runs `sh`, which Windows does not have.
    #[cfg(unix)]
    #[test]
    fn hook_script_inside_grok_reports_only_grok_entries() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let port = listener.local_addr().expect("addr").port();

            let temp_dir = std::env::temp_dir()
                .join(format!("orca-lite-grok-guard-test-{}", std::process::id()));
            let script_path = temp_dir.join(HOOK_SCRIPT_FILENAME);
            ensure_hook_script(&script_path).expect("write script");

            let server_task = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let req = read_http_request(&mut stream).await.expect("read http");
                write_http_response(&mut stream, "200 OK", "{}").await;
                req
            });

            // Grok runs the Claude entry first (Claude-compat loader), then its own entry.
            // The Claude one must stay silent, so the first request the server sees is Grok's.
            let script_for_cmd = script_path.clone();
            tokio::task::spawn_blocking(move || {
                use std::process::{Command, Stdio};
                for agent in ["claude", "grok"] {
                    let status = Command::new(&script_for_cmd)
                        .args(["--agent", agent, "--event", "Stop"])
                        .env(
                            "ORCA_LITE_HOOK_URL",
                            format!("http://127.0.0.1:{port}/hook"),
                        )
                        .env("ORCA_LITE_HOOK_TOKEN", "tok_grok")
                        .env("ORCA_LITE_TAB_ID", "term_grok")
                        .env("GROK_HOOK_EVENT", "stop")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .expect("run hook script");
                    assert!(status.success());
                }
            })
            .await
            .expect("join blocking");

            let req = server_task.await.expect("join server");
            assert_eq!(
                req.headers.get("x-orca-agent").map(String::as_str),
                Some("grok")
            );

            let _ = fs::remove_dir_all(&temp_dir);
        });
    }

    fn no_hooks(_: &'static str) -> bool {
        false
    }

    fn msg_request(
        path: &str,
        token: &str,
        tab: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> ParsedHttpRequest {
        let mut map = HashMap::new();
        map.insert("x-orca-token".to_string(), token.to_string());
        map.insert("x-orca-tab-id".to_string(), tab.to_string());
        for (k, v) in headers {
            map.insert(k.to_string(), v.to_string());
        }
        ParsedHttpRequest {
            method: "POST".into(),
            path: path.into(),
            headers: map,
            body: body.to_vec(),
            truncated: false,
        }
    }

    fn hub_with_tabs(grok_tabs: &[(&str, AgentStatus)]) -> MessagingHub {
        let hub = MessagingHub::default();
        hub.register_pty("term_c", "pty_c", "/repo", Some("Terminal 1"));
        hub.on_status("term_c", None, Some("claude"), AgentStatus::Working, false);
        for (id, status) in grok_tabs {
            hub.register_pty(id, &format!("pty_{id}"), "/repo", Some(id));
            hub.on_status(id, None, Some("grok"), *status, false);
        }
        hub
    }

    #[test]
    fn message_routes_require_the_token_and_a_tab() {
        let req = msg_request("/msg/send", "wrong", "term_c", &[], b"hi");
        assert_eq!(authorize_request(&req, "tok"), Err("401 Unauthorized"));
        let req = msg_request("/msg/send", "tok", "  ", &[], b"hi");
        assert_eq!(authorize_request(&req, "tok"), Err("400 Bad Request"));
        let req = msg_request("/msg/other", "tok", "term_c", &[], b"hi");
        assert_eq!(authorize_request(&req, "tok"), Err("404 Not Found"));
        let req = msg_request("/msg/list", "tok", "term_c", &[], b"");
        assert_eq!(authorize_request(&req, "tok"), Ok("term_c"));
    }

    #[test]
    fn message_routes_send_list_and_report_errors() {
        let hub = hub_with_tabs(&[("term_g", AgentStatus::Idle)]);

        let list = handle_message_request(
            &msg_request("/msg/list", "tok", "term_c", &[], b""),
            "term_c",
            &hub,
            &no_hooks,
        );
        assert_eq!(list.status_line, "200 OK");
        assert_eq!(list.body, "term_g  \"term_g\"  Grok CLI  idle  /repo\n");

        let sent = handle_message_request(
            &msg_request(
                "/msg/send",
                "tok",
                "term_c",
                &[("x-orca-msg-to", "grok")],
                b"review pty.rs",
            ),
            "term_c",
            &hub,
            &no_hooks,
        );
        assert_eq!(sent.status_line, "200 OK");
        assert_eq!(sent.body, "m_1 delivered.\n");
        assert_eq!(
            sent.delivery.as_ref().map(|d| d.pty_id.as_str()),
            Some("pty_term_g")
        );

        let json = handle_message_request(
            &msg_request(
                "/msg/reply",
                "tok",
                "term_g",
                &[("x-orca-msg-ref", "m_1"), ("x-orca-format", "json")],
                b"two issues",
            ),
            "term_g",
            &hub,
            &no_hooks,
        );
        assert_eq!(json.content_type, "application/json");
        assert_eq!(
            json.body,
            r#"{"id":"m_2","delivered":false,"opened":false,"tabId":null}"#
        );
        assert!(json.delivery.is_none(), "the Claude tab is still working");

        let mut big = msg_request(
            "/msg/send",
            "tok",
            "term_c",
            &[("x-orca-msg-to", "grok")],
            b"x",
        );
        big.truncated = true;
        let too_big = handle_message_request(&big, "term_c", &hub, &no_hooks);
        assert_eq!(too_big.status_line, "413 Payload Too Large");
    }

    #[test]
    fn send_route_reports_an_opened_agent_and_list_offers_it() {
        let hub = hub_with_tabs(&[]);
        let grok_only = |id: &'static str| id == "grok";

        let list = handle_message_request(
            &msg_request("/msg/list", "tok", "term_c", &[], b""),
            "term_c",
            &hub,
            &grok_only,
        );
        assert_eq!(
            list.body,
            "No other agent tabs are open.\nGrok CLI is not open: `orca-lite-msg send --to grok <message>` opens it in a new tab.\n"
        );

        let sent = handle_message_request(
            &msg_request(
                "/msg/send",
                "tok",
                "term_c",
                &[("x-orca-msg-to", "grok")],
                b"hi",
            ),
            "term_c",
            &hub,
            &grok_only,
        );
        assert_eq!(sent.status_line, "200 OK");
        assert!(sent
            .body
            .starts_with("m_1 queued: Grok CLI was not open, so it is being opened in a new tab"));
        let launch = sent.launch.expect("launch request");
        assert_eq!(launch.command, "grok");
        assert_eq!(
            serde_json::to_value(&launch).unwrap()["workspacePath"],
            "/repo",
            "the frontend reads camelCase fields"
        );
    }

    #[test]
    fn skill_goes_where_each_agent_reads_skills() {
        let home =
            std::env::temp_dir().join(format!("orca-lite-skill-dirs-{}", std::process::id()));
        fs::create_dir_all(home.join(".claude-work")).unwrap();
        fs::write(home.join(".claude-work/settings.json"), "{}").unwrap();
        let dirs: Vec<(String, PathBuf)> = integration_targets(&home)
            .into_iter()
            .map(|t| {
                (
                    t.id,
                    t.skills_dir.strip_prefix(&home).unwrap().to_path_buf(),
                )
            })
            .collect();
        let expected: Vec<(String, PathBuf)> = [
            ("claude", ".claude/skills"),
            ("claude:work", ".claude-work/skills"),
            ("codex", ".agents/skills"),
            ("antigravity", ".gemini/config/skills"),
            ("grok", ".grok/skills"),
        ]
        .iter()
        .map(|(id, dir)| (id.to_string(), PathBuf::from(dir)))
        .collect();
        assert_eq!(dirs, expected);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn skill_is_installed_refreshed_and_removed_but_never_a_users_own() {
        let home = std::env::temp_dir().join(format!("orca-lite-skill-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let script = home.join("orca-hook.sh");
        let skills = home.join(".grok/skills");
        let skill = skills.join("orca-lite/SKILL.md");

        install_skill(&skills).unwrap();
        let written = fs::read_to_string(&skill).unwrap();
        assert!(written.starts_with("---\nname: orca-lite\ndescription: "));
        for needle in [
            "orca-lite-msg list",
            "send --to",
            "orca-lite-msg open",
            "orca-lite-msg reply",
            "[orca-lite]",
            "Keep the reply short",
            "reply with its path",
        ] {
            assert!(written.contains(needle), "skill mentions {needle}");
        }

        // An outdated Orca Lite copy is rewritten; removing it also removes its folder.
        fs::write(&skill, format!("{SKILL_MARKER} old -->")).unwrap();
        install_skill(&skills).unwrap();
        assert_eq!(fs::read_to_string(&skill).unwrap(), SKILL_CONTENT);
        remove_skill(&skills);
        assert!(!skills.join("orca-lite").exists());

        // A user's own `orca-lite` skill is never overwritten or removed.
        fs::create_dir_all(skill.parent().unwrap()).unwrap();
        fs::write(&skill, "---\nname: orca-lite\n---\nmine").unwrap();
        install_skill(&skills).unwrap();
        remove_skill(&skills);
        assert_eq!(
            fs::read_to_string(&skill).unwrap(),
            "---\nname: orca-lite\n---\nmine"
        );
        fs::remove_dir_all(skills.join("orca-lite")).unwrap();

        // An install from before the skill existed gets it at startup; agents without
        // Orca Lite hooks do not.
        let spec = find_spec("grok").unwrap();
        fs::create_dir_all(home.join(".grok/hooks")).unwrap();
        fs::write(
            home.join(spec.file_rel),
            merge_install_hooks(None, &script, spec).unwrap(),
        )
        .unwrap();
        sync_installed_hooks(&home, &script);
        assert_eq!(fs::read_to_string(&skill).unwrap(), SKILL_CONTENT);
        assert!(!home.join(".claude/skills/orca-lite").exists());
        assert!(!home.join(".agents/skills/orca-lite").exists());

        let _ = fs::remove_dir_all(&home);
    }

    // Runs `sh`, which Windows does not have.
    #[cfg(unix)]
    #[test]
    fn first_prompt_goes_through_a_private_file_and_a_short_line() {
        let dir = std::env::temp_dir().join(format!("orca-lite-first-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let text = format!(
            "[orca-lite] message m_7 from Claude Code:\nit's $(rm -rf ~) `x`\n{}",
            "y".repeat(10_000)
        );
        let mut launch = messaging::LaunchRequest {
            tab_id: "term_agent".into(),
            workspace_path: "/repo".into(),
            agent_name: "Antigravity CLI",
            title: "Antigravity CLI".into(),
            command: "agy".into(),
            sender: "Claude Code".into(),
            first_prompt: Some(messaging::FirstPrompt {
                message_id: "m_7".into(),
                text: text.clone(),
                flag: "-i",
            }),
        };
        prepare_first_prompt(&mut launch, &dir);
        let file = dir.join("m_7.txt");
        assert_eq!(launch.first_prompt, None);
        assert!(
            launch.command.len() < 1024,
            "typed line stays under MAX_CANON"
        );
        assert!(launch.command.starts_with("agy -i \"$(cat '"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }

        // The shell hands the whole text to the agent as one argument, unexpanded, and
        // deletes the file.
        let shown = std::process::Command::new("sh")
            .arg("-c")
            .arg(launch.command.replacen("agy -i", "printf '%s'", 1))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(shown.stdout).unwrap(), text);
        assert!(!file.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_installed_hooks_from_the_agent_config() {
        let home = std::env::temp_dir().join(format!("orca-lite-installed-{}", std::process::id()));
        let spec = find_spec("grok").unwrap();
        let config = home.join(spec.file_rel);
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        assert!(!agent_hooks_installed(&home, "grok"));
        let installed = merge_install_hooks(None, Path::new("/x/orca-hook.sh"), spec).unwrap();
        fs::write(&config, installed).unwrap();
        assert!(agent_hooks_installed(&home, "grok"));
        assert!(!agent_hooks_installed(&home, "claude"));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn ambiguous_target_lists_candidates_and_queues_nothing() {
        let hub = hub_with_tabs(&[
            ("term_g1", AgentStatus::Idle),
            ("term_g2", AgentStatus::Idle),
        ]);
        let reply = handle_message_request(
            &msg_request(
                "/msg/send",
                "tok",
                "term_c",
                &[("x-orca-msg-to", "grok")],
                b"hi",
            ),
            "term_c",
            &hub,
            &no_hooks,
        );
        assert_eq!(reply.status_line, "409 Conflict");
        assert!(reply
            .body
            .starts_with("error: 'grok' matches several tabs; use a tab id."));
        assert!(reply.body.contains("term_g1") && reply.body.contains("term_g2"));
        assert!(reply.delivery.is_none());
        assert_eq!(
            hub.on_status("term_g1", None, None, AgentStatus::Done, false),
            None
        );
    }

    #[test]
    fn oversized_body_is_flagged_truncated_over_loopback() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime");
        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            let client = tokio::spawn(async move {
                let mut stream = TcpStream::connect(addr).await.expect("connect");
                let body = vec![b'a'; MAX_BODY_BYTES + 10];
                let head = format!(
                    "POST /msg/send HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            });
            let (mut stream, _) = listener.accept().await.expect("accept");
            let req = read_http_request(&mut stream).await.expect("read http");
            client.await.expect("join client");
            assert!(req.truncated);
            assert_eq!(req.body.len(), MAX_BODY_BYTES);
        });
    }

    // Runs `sh`, which Windows does not have.
    #[cfg(unix)]
    #[test]
    fn msg_script_lists_sends_and_refuses_outside_orca_lite() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let port = listener.local_addr().expect("addr").port();
            let temp_dir =
                std::env::temp_dir().join(format!("orca-lite-msg-test-{}", std::process::id()));
            let hook_path = temp_dir.join(HOOK_SCRIPT_FILENAME);
            ensure_msg_script(&hook_path).expect("write msg script");
            let msg_path = temp_dir.join(MSG_SCRIPT_FILENAME);

            let hub = Arc::new(hub_with_tabs(&[("term_g", AgentStatus::Working)]));
            let server_hub = Arc::clone(&hub);
            // list, send, send with an ambiguous-free unknown target
            let server = tokio::spawn(async move {
                let mut deliveries = Vec::new();
                for _ in 0..3 {
                    let (mut stream, _) = listener.accept().await.expect("accept");
                    let req = read_http_request(&mut stream).await.expect("read http");
                    let tab = authorize_request(&req, "tok_msg")
                        .expect("authorized")
                        .to_string();
                    let reply = handle_message_request(&req, &tab, &server_hub, &no_hooks);
                    deliveries.push(reply.delivery.is_some());
                    write_http_response_typed(
                        &mut stream,
                        reply.status_line,
                        reply.content_type,
                        &reply.body,
                    )
                    .await;
                }
                deliveries
            });

            let script = msg_path.clone();
            let outputs = tokio::task::spawn_blocking(move || {
                use std::process::Command;
                let run = |args: &[&str]| {
                    Command::new(&script)
                        .args(args)
                        .env(
                            "ORCA_LITE_HOOK_URL",
                            format!("http://127.0.0.1:{port}/hook"),
                        )
                        .env("ORCA_LITE_HOOK_TOKEN", "tok_msg")
                        .env("ORCA_LITE_TAB_ID", "term_c")
                        .output()
                        .expect("run msg script")
                };
                let list = run(&["list"]);
                let send = run(&["send", "--to", "grok", "@/etc/passwd", "please"]);
                let missing = run(&["send", "--to", "nobody", "hi"]);
                let help = Command::new(&script)
                    .arg("--help")
                    .env_remove("ORCA_LITE_HOOK_URL")
                    .output()
                    .unwrap();
                let outside = Command::new(&script)
                    .arg("list")
                    .env_remove("ORCA_LITE_HOOK_URL")
                    .env_remove("ORCA_LITE_HOOK_TOKEN")
                    .env_remove("ORCA_LITE_TAB_ID")
                    .output()
                    .unwrap();
                let closed = Command::new(&script)
                    .arg("list")
                    .env("ORCA_LITE_HOOK_URL", "http://127.0.0.1:1/hook")
                    .env("ORCA_LITE_HOOK_ENDPOINT", "/nonexistent/endpoint")
                    .output()
                    .unwrap();
                assert_eq!(closed.status.code(), Some(2));
                assert!(String::from_utf8_lossy(&closed.stderr).contains("not running"));
                (list, send, missing, help, outside)
            })
            .await
            .expect("join script runs");
            let (list, send, missing, help, outside) = outputs;
            let deliveries = server.await.expect("join server");

            assert!(list.status.success());
            assert_eq!(
                String::from_utf8_lossy(&list.stdout),
                "term_g  \"term_g\"  Grok CLI  working  /repo\n"
            );

            assert!(send.status.success());
            assert_eq!(
                String::from_utf8_lossy(&send.stdout),
                "m_1 queued: the target agent is busy and receives it when its turn ends.\n"
            );
            assert_eq!(deliveries, vec![false, false, false]);
            // The literal body was sent, never the content of a file named after '@'.
            let delivered = hub
                .on_status("term_g", None, None, AgentStatus::Idle, false)
                .expect("queued message delivered on idle");
            let text = String::from_utf8(delivered.data).unwrap();
            assert!(text.contains("\n@/etc/passwd please\n"));

            assert_eq!(missing.status.code(), Some(1));
            assert!(String::from_utf8_lossy(&missing.stdout)
                .starts_with("error: no agent tab in this project matches 'nobody'"));

            assert!(help.status.success());
            assert!(String::from_utf8_lossy(&help.stdout)
                .contains("orca-lite-msg reply <message-id> <message>"));
            assert!(String::from_utf8_lossy(&help.stdout)
                .contains("orca-lite-msg open --agent <name> [message]"));

            assert_eq!(outside.status.code(), Some(2));
            assert!(String::from_utf8_lossy(&outside.stderr)
                .contains("only works inside an Orca Lite terminal"));

            let _ = fs::remove_dir_all(&temp_dir);
        });
    }
}
