//! Agent-to-agent messaging between Orca Lite tabs.
//!
//! `MessagingHub` keeps a small registry of tabs (PTY, workspace, title, agent, last hook
//! status) and one bounded queue per tab. It never touches a PTY itself: every call that
//! can deliver returns a [`Delivery`], which the caller writes with [`dispatch`] after the
//! hub lock is released. Delivery only happens while the target agent is idle or done.

use crate::agent_hooks::{
    agent_display_name, agent_launch, agent_matches, canonical_agent_id, launchable_agent_ids,
    AgentStatus, FirstMessage,
};
use crate::host::{async_runtime, AppHandle};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

pub const MAX_QUEUE_PER_TAB: usize = 20;
pub const MAX_THREAD_MESSAGES: u8 = 10;
pub const MAX_MESSAGE_BYTES: usize = 65_536;
/// Message metadata kept for replies; the oldest is evicted past this count.
const MAX_TRACKED_MESSAGES: usize = 500;

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";
const SUBMIT: &[u8] = b"\r";
/// Claude Code keeps a paste open for about 100 ms. Enter inside that window, including
/// an Enter written in the same chunk as the paste, is absorbed and the prompt stays unsent.
const PASTE_SETTLE: Duration = Duration::from_millis(150);
/// How long to wait for the agent to report that the pasted prompt was submitted.
const SUBMIT_CONFIRM: Duration = Duration::from_millis(2000);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabSummary {
    pub id: String,
    pub title: String,
    pub agent: String,
    /// `idle`, `working`, `waiting`, `done`, or `starting` for a tab opened by `send`.
    pub status: &'static str,
    /// Workspace (repo root or worktree) the tab belongs to.
    pub workspace: String,
}

/// What `list` returns: open agent tabs, and agents `send` can open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub tabs: Vec<TabSummary>,
    /// Agent ids (e.g. `grok`) not open in this project that `send --to <id>` opens.
    pub can_open: Vec<&'static str>,
}

/// Asks the frontend to open `command` in a new background tab of `workspace`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    pub tab_id: String,
    pub workspace_path: String,
    pub agent_name: &'static str,
    /// Tab title shown in the UI; defaults to the agent display name.
    pub title: String,
    /// The line typed into the new tab's shell (without Enter). Starts as the agent's
    /// command; the hook server appends the first prompt when there is one.
    pub command: String,
    pub sender: String,
    /// For agents started with their first message as a prompt (`agy -i`): that message,
    /// which was not queued.
    #[serde(skip)]
    pub first_prompt: Option<FirstPrompt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstPrompt {
    pub message_id: String,
    /// Header, body and reply hint, without paste markers or Enter.
    pub text: String,
    pub flag: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MsgError {
    UnknownSender,
    EmptyBody,
    BodyTooLarge,
    NoMatch {
        target: String,
        candidates: Vec<TabSummary>,
    },
    Ambiguous {
        target: String,
        candidates: Vec<TabSummary>,
    },
    TargetUnavailable {
        target: String,
    },
    UnknownMessage {
        id: String,
    },
    NotRecipient {
        id: String,
    },
    OriginalSenderGone {
        id: String,
    },
    ThreadLimit,
    QueueFull,
    HooksNotInstalled {
        agent: &'static str,
    },
    InvalidLaunch {
        reason: String,
    },
}

impl MsgError {
    pub fn http_status(&self) -> &'static str {
        match self {
            MsgError::UnknownSender | MsgError::EmptyBody | MsgError::InvalidLaunch { .. } => {
                "400 Bad Request"
            }
            MsgError::BodyTooLarge => "413 Payload Too Large",
            MsgError::NoMatch { .. } | MsgError::UnknownMessage { .. } => "404 Not Found",
            MsgError::Ambiguous { .. }
            | MsgError::TargetUnavailable { .. }
            | MsgError::NotRecipient { .. }
            | MsgError::OriginalSenderGone { .. } => "409 Conflict",
            MsgError::ThreadLimit | MsgError::QueueFull => "429 Too Many Requests",
            MsgError::HooksNotInstalled { .. } => "409 Conflict",
        }
    }

    pub fn message(&self) -> String {
        match self {
            MsgError::UnknownSender => {
                "this terminal is not registered with Orca Lite yet; try again in a moment".into()
            }
            MsgError::EmptyBody => "the message is empty".into(),
            MsgError::BodyTooLarge => {
                format!("the message is larger than {} KB", MAX_MESSAGE_BYTES / 1024)
            }
            MsgError::NoMatch { target, candidates } => with_candidates(
                format!("no agent tab in this project matches '{target}'"),
                candidates,
            ),
            MsgError::Ambiguous { target, candidates } => with_candidates(
                format!("'{target}' matches several tabs; use a tab id"),
                candidates,
            ),
            MsgError::TargetUnavailable { target } => format!(
                "tab '{target}' cannot receive messages: no agent with Orca Lite hooks is running in it"
            ),
            MsgError::UnknownMessage { id } => format!("unknown message id '{id}'"),
            MsgError::NotRecipient { id } => {
                format!("message '{id}' was not sent to this tab, so it cannot be replied to from here")
            }
            MsgError::OriginalSenderGone { id } => {
                format!("the tab that sent '{id}' no longer has an agent that can receive the reply")
            }
            MsgError::ThreadLimit => format!(
                "this conversation reached its limit of {MAX_THREAD_MESSAGES} messages; start a new one with send"
            ),
            MsgError::QueueFull => format!(
                "the target already has {MAX_QUEUE_PER_TAB} messages waiting; try again later"
            ),
            MsgError::HooksNotInstalled { agent } => format!(
                "{agent} is not open in this project, and it cannot be opened until its Orca Lite hooks are installed (Agent hooks window in Orca Lite)"
            ),
            MsgError::InvalidLaunch { reason } => reason.clone(),
        }
    }
}

fn with_candidates(head: String, candidates: &[TabSummary]) -> String {
    if candidates.is_empty() {
        return format!("{head}. No agent tabs are available in this project.");
    }
    let mut out = format!("{head}. Agent tabs in this project:");
    for c in candidates {
        out.push_str(&format!(
            "\n  {}  \"{}\"  {}  {}  {}",
            c.id, c.title, c.agent, c.status, c.workspace
        ));
    }
    out
}

pub fn status_word(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Idle => "idle",
        AgentStatus::Working => "working",
        AgentStatus::Waiting => "waiting",
        AgentStatus::Done => "done",
    }
}

/// A framed message ready to be written into a tab's PTY.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    pub tab_id: String,
    pub pty_id: String,
    pub data: Vec<u8>,
    /// Generation of this delivery's submit wait. A later delivery replaces it.
    pub submit_gen: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Accepted {
    pub message_id: String,
    pub delivery: Option<Delivery>,
    /// Set when the target agent was not open and a new tab must be opened for it.
    pub launch: Option<LaunchRequest>,
}

#[derive(Default)]
struct TabEntry {
    pty_id: Option<String>,
    workspace: Option<String>,
    title: Option<String>,
    agent_id: Option<&'static str>,
    status: Option<AgentStatus>,
    /// Opened by `send`; its agent has not reported yet. Keeps agent and queue across
    /// the first `register_pty`.
    launching: bool,
    /// Set while a delivered prompt is waiting for the agent to confirm it was submitted.
    submit_wait: Option<u64>,
}

impl TabEntry {
    fn display_title(&self, tab_id: &str) -> String {
        self.title.clone().unwrap_or_else(|| tab_id.to_string())
    }

    fn can_receive(&self) -> bool {
        self.agent_id.is_some() && (self.pty_id.is_some() || self.launching)
    }

    fn status_label(&self) -> &'static str {
        match (self.launching, self.status) {
            (true, _) | (false, None) => "starting",
            (false, Some(status)) => status_word(status),
        }
    }
}

struct MessageMeta {
    thread: u64,
    from_tab: String,
    to_tab: String,
}

#[derive(Default)]
struct HubState {
    tabs: HashMap<String, TabEntry>,
    queues: HashMap<String, VecDeque<Vec<u8>>>,
    messages: BTreeMap<u64, MessageMeta>,
    threads: HashMap<u64, u8>,
    next_id: u64,
    next_launch: u64,
    next_submit_gen: u64,
}

#[derive(Default)]
pub struct MessagingHub {
    state: Mutex<HubState>,
}

/// Removes every control character except newline and tab, so a message cannot press
/// keys (ESC, Ctrl+C, end-of-paste) in the target terminal.
pub fn sanitize_text(input: &str) -> String {
    input
        .replace("\r\n", "\n")
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .collect()
}

fn clean_title(title: &str) -> Option<String> {
    Some(sanitize_text(title).trim().to_string()).filter(|t| !t.is_empty())
}

const MAX_LAUNCH_COMMAND_CHARS: usize = 256;

/// A launch command is typed into a new shell, so it may only be a binary plus flags.
fn clean_launch_command(raw: &str) -> Result<String, MsgError> {
    let cleaned: String = sanitize_text(raw)
        .chars()
        .map(|c| if c == '\n' || c == '\t' { ' ' } else { c })
        .collect();
    let trimmed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.is_empty() {
        return Err(MsgError::InvalidLaunch {
            reason: "the launch command is empty".into(),
        });
    }
    if trimmed.chars().count() > MAX_LAUNCH_COMMAND_CHARS {
        return Err(MsgError::InvalidLaunch {
            reason: format!(
                "the launch command is longer than {MAX_LAUNCH_COMMAND_CHARS} characters"
            ),
        });
    }
    if trimmed.chars().any(|c| {
        matches!(
            c,
            ';' | '|' | '&' | '$' | '`' | '(' | ')' | '<' | '>' | '\\' | '\'' | '"'
        )
    }) {
        return Err(MsgError::InvalidLaunch {
            reason: "the launch command may only be a program name and flags".into(),
        });
    }
    Ok(trimmed)
}

fn project_paths(workspace: &str) -> Vec<String> {
    crate::git::project_workspace_paths(workspace)
}

/// Workspace keys as Git and the Windows path cleaner emit them. Tabs may still
/// hold the slash form the UI registered (`/repo` vs `\repo`).
fn workspace_key(path: &str) -> String {
    crate::store::normalize_path_clean(std::path::Path::new(path))
        .to_string_lossy()
        .into_owned()
}

fn in_project(paths: &[String], workspace: Option<&str>) -> bool {
    workspace.is_some_and(|ws| {
        let key = workspace_key(ws);
        paths.iter().any(|path| workspace_key(path) == key)
    })
}

/// Resolves `--cwd` to the workspace root Orca Lite keys tabs by. The path may be
/// a worktree of the sender's project or another repository or folder. A path
/// inside a worktree maps to that worktree's root.
fn resolve_open_workspace(sender_workspace: &str, cwd: Option<&str>) -> Result<String, MsgError> {
    let Some(cwd) = cwd.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(sender_workspace.to_string());
    };
    let requested = std::path::Path::new(cwd);
    let joined = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        std::path::Path::new(sender_workspace).join(requested)
    };
    let Some(canonical) = crate::store::canonicalize_path_clean(&joined) else {
        return Err(MsgError::InvalidLaunch {
            reason: format!("'{cwd}' is not an existing directory"),
        });
    };
    if !canonical.is_dir() {
        return Err(MsgError::InvalidLaunch {
            reason: format!("'{cwd}' is not an existing directory"),
        });
    }
    Ok(crate::git::workspace_root_for(&canonical.to_string_lossy()))
}

fn format_message_id(id: u64) -> String {
    format!("m_{id}")
}

fn parse_message_id(raw: &str) -> Option<u64> {
    raw.trim().strip_prefix("m_")?.parse().ok()
}

/// Every reply lands in the other agent's context for the rest of its session, so the
/// footer asks for short answers.
const REPLY_GUIDANCE: &str =
    "Keep the reply short: the result only. Put long output in a file and reply with its path.";

fn frame_text(header: &str, body: &str, message_id: &str) -> String {
    format!(
        "{header}\n{body}\nReply with: orca-lite-msg reply {message_id} \"<your reply>\"\n{REPLY_GUIDANCE}"
    )
}

fn frame(header: String, body: &str, message_id: &str) -> Vec<u8> {
    let text = frame_text(&header, body, message_id);
    let mut data = Vec::with_capacity(PASTE_START.len() + text.len() + PASTE_END.len());
    data.extend_from_slice(PASTE_START);
    data.extend_from_slice(text.as_bytes());
    data.extend_from_slice(PASTE_END);
    data
}

fn check_body(raw: &[u8]) -> Result<String, MsgError> {
    if raw.len() > MAX_MESSAGE_BYTES {
        return Err(MsgError::BodyTooLarge);
    }
    let body = sanitize_text(&String::from_utf8_lossy(raw));
    let trimmed = body.trim_matches(|c: char| c.is_whitespace());
    if trimmed.is_empty() {
        return Err(MsgError::EmptyBody);
    }
    Ok(trimmed.to_string())
}

impl HubState {
    fn summary(&self, tab_id: &str, entry: &TabEntry) -> TabSummary {
        TabSummary {
            id: tab_id.to_string(),
            title: entry.display_title(tab_id),
            agent: entry
                .agent_id
                .map(|id| agent_display_name(id).to_string())
                .unwrap_or_default(),
            status: entry.status_label(),
            workspace: entry.workspace.clone().unwrap_or_default(),
        }
    }

    fn sender_workspace(&self, sender: &str) -> Result<String, MsgError> {
        self.tabs
            .get(sender)
            .and_then(|e| e.workspace.clone())
            .ok_or(MsgError::UnknownSender)
    }

    /// Agent tabs of the sender's project (repo + worktrees), other than the sender.
    fn agent_tabs(&self, sender: &str, project: &[String]) -> Vec<TabSummary> {
        self.collect_agent_tabs(sender, |workspace| in_project(project, workspace))
    }

    /// Every agent tab except the sender, including tabs opened in another project.
    fn all_agent_tabs(&self, sender: &str) -> Vec<TabSummary> {
        self.collect_agent_tabs(sender, |_| true)
    }

    fn collect_agent_tabs(
        &self,
        sender: &str,
        keep: impl Fn(Option<&str>) -> bool,
    ) -> Vec<TabSummary> {
        let mut out: Vec<TabSummary> = self
            .tabs
            .iter()
            .filter(|(id, e)| {
                id.as_str() != sender && keep(e.workspace.as_deref()) && e.can_receive()
            })
            .map(|(id, e)| self.summary(id, e))
            .collect();
        out.sort_by(|a, b| a.title.cmp(&b.title).then_with(|| a.id.cmp(&b.id)));
        out
    }

    fn resolve(&self, sender: &str, project: &[String], target: &str) -> Result<String, MsgError> {
        let target = target.trim();
        let project_tabs = self.agent_tabs(sender, project);
        let all_tabs = self.all_agent_tabs(sender);

        let pick = |matches: Vec<&TabSummary>| -> Option<Result<String, MsgError>> {
            match matches.len() {
                0 => None,
                1 => Some(Ok(matches[0].id.clone())),
                _ => Some(Err(MsgError::Ambiguous {
                    target: target.to_string(),
                    candidates: matches.into_iter().cloned().collect(),
                })),
            }
        };

        // A tab id is unique, including a tab `open` started in another repository.
        let by_id: Vec<&TabSummary> = all_tabs.iter().filter(|c| c.id == target).collect();
        if let Some(result) = pick(by_id) {
            return result;
        }
        // An agent name stays inside the sender's project, so `send --to claude`
        // does not jump to a Claude tab that `open` started elsewhere.
        let by_agent: Vec<&TabSummary> = project_tabs
            .iter()
            .filter(|c| {
                self.tabs
                    .get(&c.id)
                    .and_then(|e| e.agent_id)
                    .is_some_and(|id| agent_matches(id, target))
            })
            .collect();
        if let Some(result) = pick(by_agent) {
            return result;
        }
        let by_title: Vec<&TabSummary> =
            project_tabs.iter().filter(|c| c.title == target).collect();
        if let Some(result) = pick(by_title) {
            return result;
        }
        let by_title_elsewhere: Vec<&TabSummary> = all_tabs
            .iter()
            .filter(|c| c.title == target && !in_project(project, Some(c.workspace.as_str())))
            .collect();
        if let Some(result) = pick(by_title_elsewhere) {
            return result;
        }

        // A tab that exists but has no agent with hooks: say so plainly.
        let plain_tab = self.tabs.iter().any(|(id, e)| {
            id.as_str() != sender && (id.as_str() == target || e.title.as_deref() == Some(target))
        });
        if plain_tab {
            return Err(MsgError::TargetUnavailable {
                target: target.to_string(),
            });
        }
        Err(MsgError::NoMatch {
            target: target.to_string(),
            candidates: project_tabs,
        })
    }

    fn has_agent_tab(&self, project: &[String], agent_id: &str) -> bool {
        self.tabs.values().any(|e| {
            in_project(project, e.workspace.as_deref())
                && e.agent_id == Some(agent_id)
                && e.can_receive()
        })
    }

    /// Registers a launching tab and returns what the frontend must open.
    fn open_agent_tab(
        &mut self,
        sender: &str,
        workspace: &str,
        target: &str,
        command: Option<&str>,
        title: Option<&str>,
        hooks_installed: &dyn Fn(&'static str) -> bool,
    ) -> Result<LaunchRequest, MsgError> {
        let agent_id = canonical_agent_id(target).ok_or_else(|| MsgError::NoMatch {
            target: target.to_string(),
            candidates: Vec::new(),
        })?;
        let agent_name = agent_display_name(agent_id);
        let Some(launch) = agent_launch(agent_id) else {
            return Err(MsgError::NoMatch {
                target: target.to_string(),
                candidates: Vec::new(),
            });
        };
        if !hooks_installed(agent_id) {
            return Err(MsgError::HooksNotInstalled { agent: agent_name });
        }

        let command = match command.map(str::trim).filter(|value| !value.is_empty()) {
            Some(raw) => clean_launch_command(raw)?,
            None => launch.command.to_string(),
        };
        let title = title
            .and_then(clean_title)
            .unwrap_or_else(|| agent_name.to_string());

        self.next_launch += 1;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let tab_id = format!("term_agent_{stamp}_{}", self.next_launch);
        let sender_name = sender_label(self, sender);
        self.tabs.insert(
            tab_id.clone(),
            TabEntry {
                workspace: Some(workspace.to_string()),
                title: Some(title.clone()),
                agent_id: Some(agent_id),
                launching: true,
                ..TabEntry::default()
            },
        );
        Ok(LaunchRequest {
            tab_id,
            workspace_path: workspace.to_string(),
            agent_name,
            title,
            command,
            sender: sender_name,
            first_prompt: match launch.first_message {
                FirstMessage::AfterSessionStart => None,
                // Filled in by `send`/`open` once the message has an id.
                FirstMessage::AsInitialPrompt { flag } => Some(FirstPrompt {
                    message_id: String::new(),
                    text: String::new(),
                    flag,
                }),
            },
        })
    }

    fn queue_has_room(&self, tab_id: &str) -> bool {
        self.queues.get(tab_id).map_or(0, VecDeque::len) < MAX_QUEUE_PER_TAB
    }

    fn record_message(&mut self, thread: Option<u64>, from_tab: &str, to_tab: &str) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        let thread = thread.unwrap_or(id);
        *self.threads.entry(thread).or_insert(0) += 1;
        self.messages.insert(
            id,
            MessageMeta {
                thread,
                from_tab: from_tab.to_string(),
                to_tab: to_tab.to_string(),
            },
        );
        while self.messages.len() > MAX_TRACKED_MESSAGES {
            if let Some((_, meta)) = self.messages.pop_first() {
                if !self.messages.values().any(|m| m.thread == meta.thread) {
                    self.threads.remove(&meta.thread);
                }
            }
        }
        id
    }

    fn enqueue(&mut self, to_tab: &str, data: Vec<u8>) {
        self.queues
            .entry(to_tab.to_string())
            .or_default()
            .push_back(data);
    }

    /// Pops one message for an idle/done target and marks it working, so a second queued
    /// message waits for the agent's next turn end.
    fn try_deliver(&mut self, tab_id: &str) -> Option<Delivery> {
        let entry = self.tabs.get_mut(tab_id)?;
        if !matches!(entry.status, Some(AgentStatus::Idle | AgentStatus::Done))
            || !entry.can_receive()
        {
            return None;
        }
        let pty_id = entry.pty_id.clone()?;
        let queue = self.queues.get_mut(tab_id)?;
        let data = queue.pop_front()?;
        if queue.is_empty() {
            self.queues.remove(tab_id);
        }
        entry.status = Some(AgentStatus::Working);
        self.next_submit_gen += 1;
        let submit_gen = self.next_submit_gen;
        entry.submit_wait = Some(submit_gen);
        Some(Delivery {
            tab_id: tab_id.to_string(),
            pty_id,
            data,
            submit_gen,
        })
    }

    fn forget_agent(&mut self, tab_id: &str) {
        if let Some(entry) = self.tabs.get_mut(tab_id) {
            entry.agent_id = None;
            entry.status = None;
            entry.submit_wait = None;
        }
        self.queues.remove(tab_id);
    }
}

impl MessagingHub {
    fn lock(&self) -> MutexGuard<'_, HubState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new PTY started in a tab (`workspace` is the tab's workspace path as the UI
    /// knows it): whatever agent ran there before is gone.
    pub fn register_pty(&self, tab_id: &str, pty_id: &str, workspace: &str, title: Option<&str>) {
        let mut state = self.lock();
        let entry = state.tabs.entry(tab_id.to_string()).or_default();
        entry.pty_id = Some(pty_id.to_string());
        entry.workspace = Some(workspace.to_string());
        if let Some(title) = title {
            entry.title = clean_title(title);
        }
        entry.status = None;
        entry.submit_wait = None;
        // A tab opened by `send` keeps its agent and queued message for the agent it runs.
        if !entry.launching {
            entry.agent_id = None;
            state.queues.remove(tab_id);
        }
    }

    /// The user renamed a tab. Tabs without a terminal yet get their title at spawn.
    pub fn set_title(&self, tab_id: &str, title: &str) {
        if let Some(entry) = self.lock().tabs.get_mut(tab_id) {
            entry.title = clean_title(title);
        }
    }

    /// The tabs closed: drop them and everything queued for them.
    pub fn remove_tabs(&self, tab_ids: &[String]) {
        let mut state = self.lock();
        for tab_id in tab_ids {
            state.tabs.remove(tab_id);
            state.queues.remove(tab_id);
        }
    }

    /// Feeds a hook status. Returns a message to write when the agent just became idle/done.
    pub fn on_status(
        &self,
        tab_id: &str,
        pty_id: Option<&str>,
        agent_id: Option<&'static str>,
        status: AgentStatus,
        session_ended: bool,
    ) -> Option<Delivery> {
        let mut state = self.lock();
        let entry = state.tabs.entry(tab_id.to_string()).or_default();
        // An event from a PTY that was already replaced in this tab is stale.
        if let (Some(event_pty), Some(current)) = (pty_id, entry.pty_id.as_deref()) {
            if event_pty != current {
                return None;
            }
        }
        entry.launching = false;
        if session_ended {
            state.forget_agent(tab_id);
            return None;
        }
        if agent_id.is_some() {
            entry.agent_id = agent_id;
        }
        entry.status = Some(status);
        state.try_deliver(tab_id)
    }

    /// The agent reported that a prompt was submitted (`UserPromptSubmit`, or
    /// Antigravity `PreInvocation`). Clears the retry wait for that delivery.
    pub fn note_prompt_submitted(&self, tab_id: &str, pty_id: Option<&str>) {
        let mut state = self.lock();
        let Some(entry) = state.tabs.get_mut(tab_id) else {
            return;
        };
        if let (Some(event_pty), Some(current)) = (pty_id, entry.pty_id.as_deref()) {
            if event_pty != current {
                return;
            }
        }
        entry.submit_wait = None;
    }

    /// True once, when this delivery's prompt was never confirmed. The caller then
    /// sends Enter again, without pasting the message a second time.
    pub fn claim_submit_retry(&self, tab_id: &str, pty_id: &str, submit_gen: u64) -> bool {
        let mut state = self.lock();
        let Some(entry) = state.tabs.get_mut(tab_id) else {
            return false;
        };
        if entry.pty_id.as_deref() != Some(pty_id) || entry.submit_wait != Some(submit_gen) {
            return false;
        }
        entry.submit_wait = None;
        true
    }

    /// A delivery found no agent in the foreground of the target terminal.
    pub fn agent_gone(&self, tab_id: &str, pty_id: &str) {
        let mut state = self.lock();
        if state
            .tabs
            .get(tab_id)
            .is_some_and(|e| e.pty_id.as_deref() == Some(pty_id))
        {
            state.forget_agent(tab_id);
        }
    }

    /// `hooks_installed(agent_id)` says whether `send` may open that agent (reads disk).
    pub fn list(
        &self,
        sender: &str,
        hooks_installed: &dyn Fn(&'static str) -> bool,
    ) -> Result<Listing, MsgError> {
        let workspace = self.lock().sender_workspace(sender)?;
        let project = project_paths(&workspace);
        let state = self.lock();
        let tabs = state.all_agent_tabs(sender);
        let can_open = launchable_agent_ids()
            .filter(|id| !state.has_agent_tab(&project, id))
            .filter(|id| hooks_installed(id))
            .collect();
        Ok(Listing { tabs, can_open })
    }

    pub fn send(
        &self,
        sender: &str,
        target: &str,
        raw_body: &[u8],
        hooks_installed: &dyn Fn(&'static str) -> bool,
    ) -> Result<Accepted, MsgError> {
        let body = check_body(raw_body)?;
        let workspace = self.lock().sender_workspace(sender)?;
        let project = project_paths(&workspace);
        let mut state = self.lock();
        let mut launch = None;
        let to_tab = match state.resolve(sender, &project, target) {
            Ok(tab) => tab,
            Err(MsgError::NoMatch { .. }) if canonical_agent_id(target).is_some() => {
                let request = state.open_agent_tab(
                    sender,
                    &workspace,
                    target,
                    None,
                    None,
                    hooks_installed,
                )?;
                let tab = request.tab_id.clone();
                launch = Some(request);
                tab
            }
            Err(err) => return Err(err),
        };
        if !state.queue_has_room(&to_tab) {
            return Err(MsgError::QueueFull);
        }
        let id = state.record_message(None, sender, &to_tab);
        let message_id = format_message_id(id);
        let header = format!(
            "[orca-lite] message {message_id} from {}:",
            sender_label(&state, sender)
        );
        match launch.as_mut().and_then(|l| l.first_prompt.as_mut()) {
            // The new session starts with this message as its prompt; later ones queue.
            Some(first) => {
                first.message_id = message_id.clone();
                first.text = frame_text(&header, &body, &message_id);
            }
            None => state.enqueue(&to_tab, frame(header, &body, &message_id)),
        }
        let delivery = state.try_deliver(&to_tab);
        Ok(Accepted {
            message_id,
            delivery,
            launch,
        })
    }

    /// Always opens a new tab. Unlike `send --to <agent>`, a second call never reuses
    /// a tab that is already starting or running.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        &self,
        sender: &str,
        agent: &str,
        cwd: Option<&str>,
        command: Option<&str>,
        title: Option<&str>,
        raw_body: &[u8],
        hooks_installed: &dyn Fn(&'static str) -> bool,
    ) -> Result<Accepted, MsgError> {
        let sender_workspace = self.lock().sender_workspace(sender)?;
        let workspace = resolve_open_workspace(&sender_workspace, cwd)?;
        let body = if raw_body.iter().all(u8::is_ascii_whitespace) {
            None
        } else {
            Some(check_body(raw_body)?)
        };
        let mut state = self.lock();
        let mut request =
            state.open_agent_tab(sender, &workspace, agent, command, title, hooks_installed)?;
        let to_tab = request.tab_id.clone();
        let Some(body) = body else {
            request.first_prompt = None;
            return Ok(Accepted {
                message_id: String::new(),
                delivery: None,
                launch: Some(request),
            });
        };
        if !state.queue_has_room(&to_tab) {
            return Err(MsgError::QueueFull);
        }
        let id = state.record_message(None, sender, &to_tab);
        let message_id = format_message_id(id);
        let header = format!(
            "[orca-lite] message {message_id} from {}:",
            sender_label(&state, sender)
        );
        match request.first_prompt.as_mut() {
            Some(first) => {
                first.message_id = message_id.clone();
                first.text = frame_text(&header, &body, &message_id);
            }
            None => state.enqueue(&to_tab, frame(header, &body, &message_id)),
        }
        let delivery = state.try_deliver(&to_tab);
        Ok(Accepted {
            message_id,
            delivery,
            launch: Some(request),
        })
    }

    pub fn reply(
        &self,
        sender: &str,
        reply_to: &str,
        raw_body: &[u8],
    ) -> Result<Accepted, MsgError> {
        let body = check_body(raw_body)?;
        let mut state = self.lock();
        let unknown = || MsgError::UnknownMessage {
            id: reply_to.trim().to_string(),
        };
        let original_id = parse_message_id(reply_to).ok_or_else(unknown)?;
        let (thread, to_tab) = {
            let meta = state.messages.get(&original_id).ok_or_else(unknown)?;
            if meta.to_tab != sender {
                return Err(MsgError::NotRecipient {
                    id: format_message_id(original_id),
                });
            }
            (meta.thread, meta.from_tab.clone())
        };
        if !state.tabs.get(&to_tab).is_some_and(TabEntry::can_receive) {
            return Err(MsgError::OriginalSenderGone {
                id: format_message_id(original_id),
            });
        }
        if state.threads.get(&thread).copied().unwrap_or(0) >= MAX_THREAD_MESSAGES {
            return Err(MsgError::ThreadLimit);
        }
        if !state.queue_has_room(&to_tab) {
            return Err(MsgError::QueueFull);
        }
        let id = state.record_message(Some(thread), sender, &to_tab);
        let message_id = format_message_id(id);
        let header = format!(
            "[orca-lite] reply {message_id} to {} from {}:",
            format_message_id(original_id),
            sender_label(&state, sender)
        );
        state.enqueue(&to_tab, frame(header, &body, &message_id));
        let delivery = state.try_deliver(&to_tab);
        Ok(Accepted {
            message_id,
            delivery,
            launch: None,
        })
    }
}

fn sender_label(state: &HubState, sender: &str) -> String {
    let entry = state.tabs.get(sender);
    let agent = entry
        .and_then(|e| e.agent_id)
        .map(agent_display_name)
        .unwrap_or("a terminal");
    let title = entry
        .map(|e| e.display_title(sender))
        .unwrap_or_else(|| sender.to_string());
    format!("{agent} (tab \"{title}\")")
}

/// Writes a delivery into its PTY off the async runtime. When no agent is in the
/// foreground of that terminal (the shell is), nothing is written: pasting there would
/// run the message as shell commands.
///
/// The paste and the Enter are separate writes, with a short pause between them, so
/// Claude Code does not swallow the Enter into the paste. If the agent never reports
/// that the prompt was submitted, Enter is sent once more.
pub fn dispatch(app: &AppHandle, delivery: Delivery) {
    let app = app.clone();
    async_runtime::spawn_blocking(move || {
        let write = |bytes: &[u8]| app.ptys().write_to_agent(&delivery.pty_id, bytes);
        let failed = |e: String| {
            eprintln!("Message for tab {} not delivered: {e}", delivery.tab_id);
            app.hub().agent_gone(&delivery.tab_id, &delivery.pty_id);
        };
        if let Err(e) = write(&delivery.data) {
            failed(e);
            return;
        }
        thread::sleep(PASTE_SETTLE);
        if let Err(e) = write(SUBMIT) {
            failed(e);
            return;
        }
        thread::sleep(SUBMIT_CONFIRM);
        if app
            .hub()
            .claim_submit_retry(&delivery.tab_id, &delivery.pty_id, delivery.submit_gen)
        {
            if let Err(e) = write(SUBMIT) {
                failed(e);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const WS: &str = "/repo";

    fn no_hooks(_: &'static str) -> bool {
        false
    }

    fn all_hooks(_: &'static str) -> bool {
        true
    }

    /// Registers a tab with a PTY, a workspace, a title and optionally an agent + status.
    fn tab(
        hub: &MessagingHub,
        id: &str,
        title: &str,
        agent: Option<&'static str>,
        status: AgentStatus,
    ) {
        hub.register_pty(id, &format!("pty_{id}"), WS, Some(title));
        if agent.is_some() {
            hub.on_status(id, None, agent, status, false);
        }
    }

    fn text(d: &Delivery) -> String {
        String::from_utf8(d.data.clone()).unwrap()
    }

    #[test]
    fn project_scope_matches_the_registered_workspace() {
        let paths = project_paths(WS);
        assert!(
            in_project(&paths, Some(WS)),
            "registered workspace {WS:?} must match project paths {paths:?}"
        );
        assert!(!in_project(&paths, Some("/other")));
    }

    #[test]
    fn list_shows_agent_tabs_including_other_projects() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Idle);
        tab(&hub, "c", "Terminal 3", None, AgentStatus::Idle);
        hub.register_pty("d", "pty_d", "/other", Some("Other"));
        hub.on_status("d", None, Some("grok"), AgentStatus::Idle, false);

        let list = hub.list("a", &no_hooks).map(|l| l.tabs).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "d");
        assert_eq!(list[1].id, "b");
        assert_eq!(list[1].agent, "Grok CLI");
        assert_eq!(list[1].status, "idle");

        // An agent name still addresses only this project.
        let sent = hub.send("a", "grok", b"local", &no_hooks).unwrap();
        assert_eq!(
            sent.delivery.as_ref().map(|d| d.pty_id.as_str()),
            Some("pty_b")
        );
        let other = hub.send("a", "d", b"other repo", &no_hooks).unwrap();
        assert_eq!(
            other.delivery.as_ref().map(|d| d.pty_id.as_str()),
            Some("pty_d")
        );

        assert_eq!(
            hub.list("unknown", &no_hooks).map(|l| l.tabs),
            Err(MsgError::UnknownSender)
        );
    }

    #[test]
    fn resolves_targets_by_id_agent_and_title() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Main", Some("claude"), AgentStatus::Working);
        tab(&hub, "b", "Reviewer", Some("grok"), AgentStatus::Working);
        tab(&hub, "c", "Second", Some("codex"), AgentStatus::Working);

        assert!(hub.send("a", "b", b"x", &no_hooks).is_ok());
        assert!(hub.send("a", "GROK", b"x", &no_hooks).is_ok());
        assert!(hub.send("a", "codex-cli", b"x", &no_hooks).is_ok());
        assert!(hub.send("a", "Reviewer", b"x", &no_hooks).is_ok());
    }

    #[test]
    fn ambiguous_missing_and_plain_targets_fail_without_queuing() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Main", Some("claude"), AgentStatus::Working);
        tab(&hub, "b", "G1", Some("grok"), AgentStatus::Idle);
        tab(&hub, "c", "G2", Some("grok"), AgentStatus::Idle);
        tab(&hub, "s", "Shell", None, AgentStatus::Idle);
        hub.register_pty("o", "pty_o", "/other", Some("Other"));
        hub.on_status("o", None, Some("codex"), AgentStatus::Idle, false);

        match hub.send("a", "grok", b"x", &no_hooks) {
            Err(MsgError::Ambiguous { candidates, .. }) => assert_eq!(candidates.len(), 2),
            other => panic!("expected ambiguous, got {other:?}"),
        }
        // An agent name with no tab here (only in another workspace) tries to open it.
        assert_eq!(
            hub.send("a", "codex", b"x", &no_hooks),
            Err(MsgError::HooksNotInstalled { agent: "Codex CLI" })
        );
        assert!(matches!(
            hub.send("a", "nobody", b"x", &all_hooks),
            Err(MsgError::NoMatch { .. })
        ));
        assert!(matches!(
            hub.send("a", "Shell", b"x", &no_hooks),
            Err(MsgError::TargetUnavailable { .. })
        ));
        assert!(matches!(
            hub.send("a", "a", b"x", &no_hooks),
            Err(MsgError::NoMatch { .. })
        ));
        // Nothing was queued: both grok tabs are idle, so a queued message would deliver now.
        assert_eq!(
            hub.on_status("b", None, None, AgentStatus::Done, false),
            None
        );
    }

    #[test]
    fn busy_target_gets_nothing_until_idle_and_one_message_per_turn() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Working);

        let first = hub.send("a", "grok", b"review pty.rs", &no_hooks).unwrap();
        assert_eq!(first.message_id, "m_1");
        assert_eq!(first.delivery, None);
        let second = hub.send("a", "grok", b"and git.rs", &no_hooks).unwrap();
        assert_eq!(second.delivery, None);

        // Still working (e.g. a tool call): nothing.
        assert_eq!(
            hub.on_status("b", None, None, AgentStatus::Working, false),
            None
        );

        let d1 = hub
            .on_status("b", Some("pty_b"), None, AgentStatus::Done, false)
            .unwrap();
        assert_eq!(d1.pty_id, "pty_b");
        let t1 = text(&d1);
        assert!(t1.starts_with(
            "\x1b[200~[orca-lite] message m_1 from Claude Code (tab \"Terminal 1\"):\n"
        ));
        assert!(t1.contains("\nreview pty.rs\n"));
        assert!(t1.ends_with(&format!(
            "Reply with: orca-lite-msg reply m_1 \"<your reply>\"\n{REPLY_GUIDANCE}\x1b[201~"
        )));
        assert!(!t1.ends_with('\r'));

        // Marked working after a delivery: a repeated idle event before the agent's
        // own UserPromptSubmit must not deliver the second message too.
        assert_eq!(
            hub.send("a", "b", b"third", &no_hooks).map(|a| a.delivery),
            Ok(None)
        );
        let d2 = hub
            .on_status("b", None, None, AgentStatus::Idle, false)
            .unwrap();
        assert!(text(&d2).contains("and git.rs"));
    }

    #[test]
    fn idle_target_receives_immediately() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Idle);
        let accepted = hub.send("a", "grok", b"hi", &no_hooks).unwrap();
        assert!(accepted.delivery.is_some());
    }

    #[test]
    fn replies_go_back_to_the_sender_within_the_thread_limit() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Idle);

        let sent = hub.send("a", "grok", b"question", &no_hooks).unwrap();
        // Only the recipient can reply.
        assert!(matches!(
            hub.reply("a", &sent.message_id, b"x"),
            Err(MsgError::NotRecipient { .. })
        ));
        assert!(matches!(
            hub.reply("b", "m_999", b"x"),
            Err(MsgError::UnknownMessage { .. })
        ));

        let reply = hub.reply("b", &sent.message_id, b"answer").unwrap();
        assert_eq!(reply.delivery, None, "sender is still working");
        let d = hub
            .on_status("a", None, None, AgentStatus::Done, false)
            .unwrap();
        assert!(text(&d).starts_with(
            "\x1b[200~[orca-lite] reply m_2 to m_1 from Grok CLI (tab \"Terminal 2\"):"
        ));

        // Ping-pong until the thread holds MAX_THREAD_MESSAGES messages.
        let mut last = reply.message_id;
        let mut from_b = false;
        for _ in 2..MAX_THREAD_MESSAGES {
            let sender = if from_b { "b" } else { "a" };
            last = hub.reply(sender, &last, b"again").unwrap().message_id;
            from_b = !from_b;
        }
        let sender = if from_b { "b" } else { "a" };
        assert_eq!(
            hub.reply(sender, &last, b"one more"),
            Err(MsgError::ThreadLimit)
        );
    }

    #[test]
    fn reply_fails_when_the_original_sender_is_gone() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Idle);
        let sent = hub.send("a", "grok", b"question", &no_hooks).unwrap();
        hub.remove_tabs(&["a".to_string()]);
        assert!(matches!(
            hub.reply("b", &sent.message_id, b"answer"),
            Err(MsgError::OriginalSenderGone { .. })
        ));
    }

    #[test]
    fn queue_is_capped_and_dropped_on_close_or_agent_exit() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Working);
        for _ in 0..MAX_QUEUE_PER_TAB {
            hub.send("a", "grok", b"x", &no_hooks).unwrap();
        }
        assert_eq!(
            hub.send("a", "grok", b"x", &no_hooks),
            Err(MsgError::QueueFull)
        );

        // The agent quits: its queue goes, and the tab is no longer a target.
        hub.on_status("b", None, None, AgentStatus::Idle, true);
        assert!(matches!(
            hub.send("a", "Terminal 2", b"x", &no_hooks),
            Err(MsgError::TargetUnavailable { .. })
        ));
        hub.on_status("b", None, Some("grok"), AgentStatus::Idle, false);
        assert_eq!(
            hub.on_status("b", None, None, AgentStatus::Done, false),
            None
        );

        hub.send("a", "grok", b"x", &no_hooks).unwrap();
        hub.remove_tabs(&["b".to_string()]);
        hub.register_pty("b", "pty_b2", WS, Some("Terminal 2"));
        hub.on_status("b", None, Some("grok"), AgentStatus::Idle, false);
        assert_eq!(
            hub.on_status("b", None, None, AgentStatus::Done, false),
            None
        );
    }

    #[test]
    fn stale_events_from_a_replaced_pty_are_ignored() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Working);
        hub.send("a", "grok", b"x", &no_hooks).unwrap();
        assert_eq!(
            hub.on_status("b", Some("pty_old"), None, AgentStatus::Idle, false),
            None
        );
        assert!(hub
            .on_status("b", Some("pty_b"), None, AgentStatus::Idle, false)
            .is_some());
    }

    #[test]
    fn rename_updates_known_tabs_only_and_restart_keeps_the_title() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Idle);
        hub.set_title("b", "Reviewer\x1b");
        assert_eq!(
            hub.list("a", &no_hooks).map(|l| l.tabs).unwrap()[0].title,
            "Reviewer"
        );
        hub.set_title("never-spawned", "X");
        assert!(!hub.lock().tabs.contains_key("never-spawned"));

        // Restart: new PTY, no title sent, title kept, agent forgotten until it reports.
        hub.register_pty("b", "pty_b2", WS, None);
        assert!(hub.list("a", &no_hooks).map(|l| l.tabs).unwrap().is_empty());
        hub.on_status("b", Some("pty_b2"), Some("grok"), AgentStatus::Idle, false);
        assert_eq!(
            hub.list("a", &no_hooks).map(|l| l.tabs).unwrap()[0].title,
            "Reviewer"
        );
    }

    #[test]
    fn send_opens_a_missing_agent_once_and_delivers_when_it_starts() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );

        let first = hub.send("a", "grok", b"review pty.rs", &all_hooks).unwrap();
        assert_eq!(first.delivery, None);
        let launch = first.launch.expect("grok is opened");
        assert_eq!(launch.workspace_path, WS);
        assert_eq!(launch.command, "grok");
        assert_eq!(launch.agent_name, "Grok CLI");
        assert_eq!(launch.sender, "Claude Code (tab \"Terminal 1\")");

        // Visible as starting, and a second send reuses the same pending tab.
        let listing = hub.list("a", &all_hooks).unwrap();
        assert_eq!(listing.tabs.len(), 1);
        assert_eq!(listing.tabs[0].status, "starting");
        assert!(!listing.can_open.contains(&"grok"));
        let second = hub.send("a", "grok", b"and git.rs", &all_hooks).unwrap();
        assert_eq!(second.launch, None);

        // The frontend spawns the tab's PTY: the queue survives, nothing is written yet.
        hub.register_pty(&launch.tab_id, "pty_new", WS, Some("Grok CLI"));
        let d = hub
            .on_status(
                &launch.tab_id,
                Some("pty_new"),
                Some("grok"),
                AgentStatus::Idle,
                false,
            )
            .expect("first message delivered on SessionStart");
        assert_eq!(d.pty_id, "pty_new");
        assert!(String::from_utf8(d.data).unwrap().contains("review pty.rs"));
        let d2 = hub
            .on_status(&launch.tab_id, None, None, AgentStatus::Done, false)
            .expect("second message after the first turn");
        assert!(String::from_utf8(d2.data).unwrap().contains("and git.rs"));
    }

    #[test]
    fn send_refuses_to_open_agents_without_hooks() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        assert_eq!(
            hub.send("a", "agy", b"x", &no_hooks),
            Err(MsgError::HooksNotInstalled {
                agent: "Antigravity CLI"
            })
        );
        assert_eq!(
            hub.send("a", "grok", b"x", &no_hooks),
            Err(MsgError::HooksNotInstalled { agent: "Grok CLI" })
        );
        // Titles and ids never open anything.
        assert!(matches!(
            hub.send("a", "Terminal 9", b"x", &all_hooks),
            Err(MsgError::NoMatch { .. })
        ));
        assert!(hub.list("a", &all_hooks).unwrap().tabs.is_empty());
    }

    #[test]
    fn list_names_agents_that_can_be_opened() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        let grok_only = |id: &'static str| id == "grok";
        let listing = hub.list("a", &grok_only).unwrap();
        assert_eq!(listing.can_open, vec!["grok"]);
        // Claude is open (the sender itself counts): not offered.
        let listing = hub.list("a", &all_hooks).unwrap();
        assert_eq!(listing.can_open, vec!["codex", "antigravity", "grok"]);
    }

    #[test]
    fn antigravity_opens_with_the_message_as_its_first_prompt() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );

        let first = hub.send("a", "agy", b"review pty.rs", &all_hooks).unwrap();
        assert_eq!(first.delivery, None);
        let launch = first.launch.expect("antigravity is opened");
        assert_eq!(launch.command, "agy", "its command, not its id");
        assert_eq!(launch.agent_name, "Antigravity CLI");
        let prompt = launch
            .first_prompt
            .clone()
            .expect("message rides on the command line");
        assert_eq!(prompt.flag, "-i");
        assert_eq!(prompt.message_id, first.message_id);
        assert_eq!(
            prompt.text,
            "[orca-lite] message m_1 from Claude Code (tab \"Terminal 1\"):\nreview pty.rs\nReply with: orca-lite-msg reply m_1 \"<your reply>\"\nKeep the reply short: the result only. Put long output in a file and reply with its path."
        );

        // A second message reuses the tab and waits for the first turn to end.
        let second = hub
            .send("a", "antigravity", b"and git.rs", &all_hooks)
            .unwrap();
        assert_eq!(second.launch, None);
        hub.register_pty(&launch.tab_id, "pty_agy", WS, Some("Antigravity CLI"));
        assert_eq!(
            hub.on_status(
                &launch.tab_id,
                Some("pty_agy"),
                Some("antigravity"),
                AgentStatus::Working,
                false
            ),
            None
        );
        let d = hub
            .on_status(&launch.tab_id, None, None, AgentStatus::Done, false)
            .expect("queued message after the first turn");
        let text = String::from_utf8(d.data).unwrap();
        assert!(text.contains("and git.rs") && !text.contains("review pty.rs"));
        assert_eq!(
            hub.on_status(&launch.tab_id, None, None, AgentStatus::Done, false),
            None
        );
    }

    #[test]
    fn agent_gone_forgets_the_agent() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Working);
        hub.agent_gone("b", "pty_b");
        assert!(hub.list("a", &no_hooks).map(|l| l.tabs).unwrap().is_empty());
    }

    #[test]
    fn bodies_are_sanitized_and_bounded() {
        assert_eq!(
            sanitize_text("ok\x1b[201~\x03\r\nline\ttab\u{7f}\u{9b}"),
            "ok[201~\nline\ttab"
        );
        assert_eq!(check_body(b"  \n\t "), Err(MsgError::EmptyBody));
        assert_eq!(
            check_body(&vec![b'a'; MAX_MESSAGE_BYTES + 1]),
            Err(MsgError::BodyTooLarge)
        );
        assert!(check_body(&vec![b'a'; MAX_MESSAGE_BYTES]).is_ok());

        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Idle);
        let d = hub
            .send("a", "grok", b"rm -rf\x1b[201~\rgo", &no_hooks)
            .unwrap()
            .delivery
            .unwrap();
        let t = text(&d);
        // Exactly one end-of-paste, at the very end. Enter is written later, on its own.
        assert_eq!(t.matches("\x1b[201~").count(), 1);
        assert!(t.ends_with("\x1b[201~"));
        assert!(!t.contains('\r'));
    }

    #[test]
    fn unconfirmed_submit_can_be_retried_once() {
        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("claude"), AgentStatus::Idle);
        let delivery = hub
            .send("a", "claude", b"review pty.rs", &no_hooks)
            .unwrap()
            .delivery
            .unwrap();

        hub.note_prompt_submitted("b", Some("pty_b"));
        assert!(!hub.claim_submit_retry("b", "pty_b", delivery.submit_gen));

        let hub = MessagingHub::default();
        tab(
            &hub,
            "a",
            "Terminal 1",
            Some("claude"),
            AgentStatus::Working,
        );
        tab(&hub, "b", "Terminal 2", Some("claude"), AgentStatus::Idle);
        let delivery = hub
            .send("a", "claude", b"review pty.rs", &no_hooks)
            .unwrap()
            .delivery
            .unwrap();
        assert!(hub.claim_submit_retry("b", "pty_b", delivery.submit_gen));
        assert!(!hub.claim_submit_retry("b", "pty_b", delivery.submit_gen));
    }

    #[test]
    fn error_messages_list_candidates() {
        let err = MsgError::Ambiguous {
            target: "grok".into(),
            candidates: vec![TabSummary {
                id: "t1".into(),
                title: "G1".into(),
                agent: "Grok CLI".into(),
                status: "idle",
                workspace: "/repo".into(),
            }],
        };
        assert_eq!(
            err.message(),
            "'grok' matches several tabs; use a tab id. Agent tabs in this project:\n  t1  \"G1\"  Grok CLI  idle  /repo"
        );
        assert_eq!(err.http_status(), "409 Conflict");
    }

    fn temp_git_project() -> (std::path::PathBuf, String, String) {
        let root = std::env::temp_dir().join(format!(
            "orca-lite-msg-wt-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let repo = root.join("repo");
        let worktree = root.join("repo.worktrees").join("TW-1");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(worktree.parent().unwrap()).unwrap();
        let git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .status()
                .expect("git");
            assert!(status.success(), "git {args:?}");
        };
        git(&["init", "-b", "main"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        git(&["commit", "--allow-empty", "-m", "init"]);
        git(&["worktree", "add", "-b", "TW-1", worktree.to_str().unwrap()]);
        let repo_canon = crate::store::canonicalize_path_clean(&repo)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let wt_canon = crate::store::canonicalize_path_clean(&worktree)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        (root, repo_canon, wt_canon)
    }

    #[test]
    fn open_starts_another_tab_with_command_title_and_worktree() {
        let (root, repo, worktree) = temp_git_project();
        let hub = MessagingHub::default();
        hub.register_pty("a", "pty_a", &repo, Some("Terminal 1"));
        hub.on_status("a", None, Some("claude"), AgentStatus::Working, false);

        let opened = hub
            .open(
                "a",
                "claude",
                Some(&worktree),
                Some("claude-trilogo --dangerously-skip-permissions"),
                Some("TW-1"),
                b"implement the ticket",
                &all_hooks,
            )
            .unwrap();
        let launch = opened.launch.expect("open launches");
        assert_eq!(launch.workspace_path, worktree);
        assert_eq!(
            launch.command,
            "claude-trilogo --dangerously-skip-permissions"
        );
        assert_eq!(launch.title, "TW-1");

        let listing = hub.list("a", &all_hooks).unwrap();
        assert_eq!(listing.tabs.len(), 1);
        assert_eq!(listing.tabs[0].title, "TW-1");
        assert_eq!(listing.tabs[0].workspace, worktree);

        hub.register_pty(&launch.tab_id, "pty_wt", &worktree, Some("TW-1"));
        let first = hub
            .on_status(
                &launch.tab_id,
                Some("pty_wt"),
                Some("claude"),
                AgentStatus::Idle,
                false,
            )
            .expect("queued briefing delivered on SessionStart");
        assert!(String::from_utf8(first.data)
            .unwrap()
            .contains("implement the ticket"));
        hub.on_status(&launch.tab_id, None, None, AgentStatus::Done, false);
        let sent = hub.send("a", "TW-1", b"status?", &all_hooks).unwrap();
        assert_eq!(
            sent.delivery.as_ref().map(|d| d.pty_id.as_str()),
            Some("pty_wt")
        );
        assert!(sent.launch.is_none());

        let second = hub
            .open(
                "a",
                "claude",
                Some(&worktree),
                None,
                Some("TW-1b"),
                b"",
                &all_hooks,
            )
            .unwrap();
        assert_ne!(second.launch.unwrap().tab_id, launch.tab_id);

        let missing = hub.open(
            "a",
            "claude",
            Some("/no/such/orca-lite-cwd"),
            None,
            None,
            b"",
            &all_hooks,
        );
        assert!(matches!(missing, Err(MsgError::InvalidLaunch { .. })));
        let bad_cmd = hub.open(
            "a",
            "claude",
            None,
            Some("claude; rm -rf /"),
            None,
            b"",
            &all_hooks,
        );
        assert!(matches!(bad_cmd, Err(MsgError::InvalidLaunch { .. })));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn list_and_send_cross_worktrees_of_the_same_repo() {
        let (root, repo, worktree) = temp_git_project();
        let hub = MessagingHub::default();
        hub.register_pty("a", "pty_a", &repo, Some("Main"));
        hub.on_status("a", None, Some("claude"), AgentStatus::Working, false);
        hub.register_pty("b", "pty_b", &worktree, Some("TW-1"));
        hub.on_status("b", None, Some("claude"), AgentStatus::Idle, false);

        let listing = hub.list("a", &all_hooks).unwrap();
        assert_eq!(listing.tabs.len(), 1);
        assert_eq!(listing.tabs[0].id, "b");
        let sent = hub.send("a", "TW-1", b"briefing", &all_hooks).unwrap();
        assert_eq!(
            sent.delivery.as_ref().map(|d| d.pty_id.as_str()),
            Some("pty_b")
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn open_can_target_another_repo_and_send_reaches_that_tab() {
        let (root, repo, _) = temp_git_project();
        let other = root.join("other");
        let nested = other.join("src");
        std::fs::create_dir_all(&nested).unwrap();
        let git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(&other)
                .status()
                .expect("git");
            assert!(status.success(), "git {args:?}");
        };
        git(&["init", "-b", "main"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        git(&["commit", "--allow-empty", "-m", "init"]);
        let other_canon = crate::store::canonicalize_path_clean(&other)
            .unwrap()
            .to_string_lossy()
            .into_owned();

        let hub = MessagingHub::default();
        hub.register_pty("a", "pty_a", &repo, Some("Main"));
        hub.on_status("a", None, Some("claude"), AgentStatus::Working, false);

        let opened = hub
            .open(
                "a",
                "claude",
                Some(&nested.to_string_lossy()),
                Some("claude-trilogo --dangerously-skip-permissions"),
                Some("Other"),
                b"",
                &all_hooks,
            )
            .unwrap();
        let launch = opened.launch.expect("open launches");
        assert_eq!(launch.workspace_path, other_canon);

        let listing = hub.list("a", &all_hooks).unwrap();
        assert_eq!(listing.tabs.len(), 1);
        assert_eq!(listing.tabs[0].id, launch.tab_id);
        assert_eq!(listing.tabs[0].workspace, other_canon);

        hub.register_pty(&launch.tab_id, "pty_other", &other_canon, Some("Other"));
        hub.on_status(
            &launch.tab_id,
            Some("pty_other"),
            Some("claude"),
            AgentStatus::Idle,
            false,
        );
        let by_id = hub
            .send("a", &launch.tab_id, b"from id", &all_hooks)
            .unwrap();
        assert_eq!(
            by_id.delivery.as_ref().map(|d| d.pty_id.as_str()),
            Some("pty_other")
        );
        hub.on_status(&launch.tab_id, None, None, AgentStatus::Done, false);
        let by_title = hub.send("a", "Other", b"from title", &all_hooks).unwrap();
        assert_eq!(
            by_title.delivery.as_ref().map(|d| d.pty_id.as_str()),
            Some("pty_other")
        );

        // `send --to claude` stays in the sender's project and opens a local tab.
        let local = hub.send("a", "claude", b"local", &all_hooks).unwrap();
        let local_launch = local.launch.expect("claude opens in the sender project");
        assert_eq!(local_launch.workspace_path, repo);
        assert_ne!(local_launch.tab_id, launch.tab_id);

        let _ = std::fs::remove_dir_all(&root);
    }
}
