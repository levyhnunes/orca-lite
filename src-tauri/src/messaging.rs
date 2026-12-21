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
use crate::pty::PtyManager;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Manager, State};

pub const MAX_QUEUE_PER_TAB: usize = 20;
pub const MAX_THREAD_MESSAGES: u8 = 10;
pub const MAX_MESSAGE_BYTES: usize = 65_536;
/// Message metadata kept for replies; the oldest is evicted past this count.
const MAX_TRACKED_MESSAGES: usize = 500;

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END_AND_SUBMIT: &[u8] = b"\x1b[201~\r";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabSummary {
    pub id: String,
    pub title: String,
    pub agent: String,
    /// `idle`, `working`, `waiting`, `done`, or `starting` for a tab opened by `send`.
    pub status: &'static str,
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
    NoMatch { target: String, candidates: Vec<TabSummary> },
    Ambiguous { target: String, candidates: Vec<TabSummary> },
    TargetUnavailable { target: String },
    UnknownMessage { id: String },
    NotRecipient { id: String },
    OriginalSenderGone { id: String },
    ThreadLimit,
    QueueFull,
    HooksNotInstalled { agent: &'static str },
}

impl MsgError {
    pub fn http_status(&self) -> &'static str {
        match self {
            MsgError::UnknownSender | MsgError::EmptyBody => "400 Bad Request",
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
            "\n  {}  \"{}\"  {}  {}",
            c.id,
            c.title,
            c.agent,
            c.status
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
    let mut data = Vec::with_capacity(PASTE_START.len() + text.len() + PASTE_END_AND_SUBMIT.len());
    data.extend_from_slice(PASTE_START);
    data.extend_from_slice(text.as_bytes());
    data.extend_from_slice(PASTE_END_AND_SUBMIT);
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
        }
    }

    fn sender_workspace(&self, sender: &str) -> Result<String, MsgError> {
        self.tabs
            .get(sender)
            .and_then(|e| e.workspace.clone())
            .ok_or(MsgError::UnknownSender)
    }

    /// Agent tabs of the sender's workspace, other than the sender, sorted for stable output.
    fn agent_tabs(&self, sender: &str, workspace: &str) -> Vec<TabSummary> {
        let mut out: Vec<TabSummary> = self
            .tabs
            .iter()
            .filter(|(id, e)| {
                id.as_str() != sender
                    && e.workspace.as_deref() == Some(workspace)
                    && e.can_receive()
            })
            .map(|(id, e)| self.summary(id, e))
            .collect();
        out.sort_by(|a, b| a.title.cmp(&b.title).then_with(|| a.id.cmp(&b.id)));
        out
    }

    fn resolve(&self, sender: &str, workspace: &str, target: &str) -> Result<String, MsgError> {
        let target = target.trim();
        let candidates = self.agent_tabs(sender, workspace);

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

        let by_id: Vec<&TabSummary> = candidates.iter().filter(|c| c.id == target).collect();
        if let Some(result) = pick(by_id) {
            return result;
        }
        let by_agent: Vec<&TabSummary> = candidates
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
            candidates.iter().filter(|c| c.title == target).collect();
        if let Some(result) = pick(by_title) {
            return result;
        }

        // A tab of this project that exists but has no agent with hooks: say so plainly.
        let plain_tab = self.tabs.iter().any(|(id, e)| {
            id.as_str() != sender
                && e.workspace.as_deref() == Some(workspace)
                && (id.as_str() == target || e.title.as_deref() == Some(target))
        });
        if plain_tab {
            return Err(MsgError::TargetUnavailable {
                target: target.to_string(),
            });
        }
        Err(MsgError::NoMatch {
            target: target.to_string(),
            candidates,
        })
    }

    fn has_agent_tab(&self, workspace: &str, agent_id: &str) -> bool {
        self.tabs.values().any(|e| {
            e.workspace.as_deref() == Some(workspace)
                && e.agent_id == Some(agent_id)
                && e.can_receive()
        })
    }

    /// Registers a launching tab for `target` (an agent name with no tab in `workspace`)
    /// and returns what the frontend must open.
    fn open_agent_tab(
        &mut self,
        sender: &str,
        workspace: &str,
        target: &str,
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
                title: Some(agent_name.to_string()),
                agent_id: Some(agent_id),
                launching: true,
                ..TabEntry::default()
            },
        );
        Ok(LaunchRequest {
            tab_id,
            workspace_path: workspace.to_string(),
            agent_name,
            command: launch.command.to_string(),
            sender: sender_name,
            first_prompt: match launch.first_message {
                FirstMessage::AfterSessionStart => None,
                // Filled in by `send` once the message has an id.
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
        self.queues.entry(to_tab.to_string()).or_default().push_back(data);
    }

    /// Pops one message for an idle/done target and marks it working, so a second queued
    /// message waits for the agent's next turn end.
    fn try_deliver(&mut self, tab_id: &str) -> Option<Delivery> {
        let entry = self.tabs.get_mut(tab_id)?;
        if !matches!(entry.status, Some(AgentStatus::Idle | AgentStatus::Done)) || !entry.can_receive() {
            return None;
        }
        let pty_id = entry.pty_id.clone()?;
        let queue = self.queues.get_mut(tab_id)?;
        let data = queue.pop_front()?;
        if queue.is_empty() {
            self.queues.remove(tab_id);
        }
        entry.status = Some(AgentStatus::Working);
        Some(Delivery {
            tab_id: tab_id.to_string(),
            pty_id,
            data,
        })
    }

    fn forget_agent(&mut self, tab_id: &str) {
        if let Some(entry) = self.tabs.get_mut(tab_id) {
            entry.agent_id = None;
            entry.status = None;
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
        let state = self.lock();
        let workspace = state.sender_workspace(sender)?;
        let tabs = state.agent_tabs(sender, &workspace);
        let can_open = launchable_agent_ids()
            .filter(|id| !state.has_agent_tab(&workspace, id))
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
        let mut state = self.lock();
        let workspace = state.sender_workspace(sender)?;
        let mut launch = None;
        let to_tab = match state.resolve(sender, &workspace, target) {
            Ok(tab) => tab,
            Err(MsgError::NoMatch { .. }) if canonical_agent_id(target).is_some() => {
                let request = state.open_agent_tab(sender, &workspace, target, hooks_installed)?;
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

    pub fn reply(&self, sender: &str, reply_to: &str, raw_body: &[u8]) -> Result<Accepted, MsgError> {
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
pub fn dispatch(app: &AppHandle, delivery: Delivery) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let ptys = app.state::<PtyManager>();
        if let Err(e) = ptys.write_to_agent(&delivery.pty_id, &delivery.data) {
            eprintln!("Message for tab {} not delivered: {e}", delivery.tab_id);
            app.state::<MessagingHub>()
                .agent_gone(&delivery.tab_id, &delivery.pty_id);
        }
    });
}

#[tauri::command]
pub fn messaging_set_tab_title(tab_id: String, title: String, hub: State<'_, MessagingHub>) {
    hub.set_title(&tab_id, &title);
}

#[tauri::command]
pub fn messaging_remove_tabs(tab_ids: Vec<String>, hub: State<'_, MessagingHub>) {
    hub.remove_tabs(&tab_ids);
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
    fn tab(hub: &MessagingHub, id: &str, title: &str, agent: Option<&'static str>, status: AgentStatus) {
        hub.register_pty(id, &format!("pty_{id}"), WS, Some(title));
        if agent.is_some() {
            hub.on_status(id, None, agent, status, false);
        }
    }

    fn text(d: &Delivery) -> String {
        String::from_utf8(d.data.clone()).unwrap()
    }

    #[test]
    fn list_shows_agent_tabs_of_the_same_workspace_only() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Idle);
        tab(&hub, "c", "Terminal 3", None, AgentStatus::Idle);
        hub.register_pty("d", "pty_d", "/other", Some("Terminal 1"));
        hub.on_status("d", None, Some("grok"), AgentStatus::Idle, false);

        let list = hub.list("a", &no_hooks).map(|l| l.tabs).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "b");
        assert_eq!(list[0].agent, "Grok CLI");
        assert_eq!(list[0].status, "idle");

        assert_eq!(hub.list("unknown", &no_hooks).map(|l| l.tabs), Err(MsgError::UnknownSender));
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
        assert!(matches!(hub.send("a", "nobody", b"x", &all_hooks), Err(MsgError::NoMatch { .. })));
        assert!(matches!(
            hub.send("a", "Shell", b"x", &no_hooks),
            Err(MsgError::TargetUnavailable { .. })
        ));
        assert!(matches!(hub.send("a", "a", b"x", &no_hooks), Err(MsgError::NoMatch { .. })));
        // Nothing was queued: both grok tabs are idle, so a queued message would deliver now.
        assert_eq!(hub.on_status("b", None, None, AgentStatus::Done, false), None);
    }

    #[test]
    fn busy_target_gets_nothing_until_idle_and_one_message_per_turn() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Working);

        let first = hub.send("a", "grok", b"review pty.rs", &no_hooks).unwrap();
        assert_eq!(first.message_id, "m_1");
        assert_eq!(first.delivery, None);
        let second = hub.send("a", "grok", b"and git.rs", &no_hooks).unwrap();
        assert_eq!(second.delivery, None);

        // Still working (e.g. a tool call): nothing.
        assert_eq!(hub.on_status("b", None, None, AgentStatus::Working, false), None);

        let d1 = hub.on_status("b", Some("pty_b"), None, AgentStatus::Done, false).unwrap();
        assert_eq!(d1.pty_id, "pty_b");
        let t1 = text(&d1);
        assert!(t1.starts_with("\x1b[200~[orca-lite] message m_1 from Claude Code (tab \"Terminal 1\"):\n"));
        assert!(t1.contains("\nreview pty.rs\n"));
        assert!(t1.ends_with(&format!(
            "Reply with: orca-lite-msg reply m_1 \"<your reply>\"\n{REPLY_GUIDANCE}\x1b[201~\r"
        )));

        // Marked working after a delivery: a repeated idle event before the agent's
        // own UserPromptSubmit must not deliver the second message too.
        assert_eq!(hub.send("a", "b", b"third", &no_hooks).map(|a| a.delivery), Ok(None));
        let d2 = hub.on_status("b", None, None, AgentStatus::Idle, false).unwrap();
        assert!(text(&d2).contains("and git.rs"));
    }

    #[test]
    fn idle_target_receives_immediately() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Idle);
        let accepted = hub.send("a", "grok", b"hi", &no_hooks).unwrap();
        assert!(accepted.delivery.is_some());
    }

    #[test]
    fn replies_go_back_to_the_sender_within_the_thread_limit() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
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
        let d = hub.on_status("a", None, None, AgentStatus::Done, false).unwrap();
        assert!(text(&d).starts_with("\x1b[200~[orca-lite] reply m_2 to m_1 from Grok CLI (tab \"Terminal 2\"):"));

        // Ping-pong until the thread holds MAX_THREAD_MESSAGES messages.
        let mut last = reply.message_id;
        let mut from_b = false;
        for _ in 2..MAX_THREAD_MESSAGES {
            let sender = if from_b { "b" } else { "a" };
            last = hub.reply(sender, &last, b"again").unwrap().message_id;
            from_b = !from_b;
        }
        let sender = if from_b { "b" } else { "a" };
        assert_eq!(hub.reply(sender, &last, b"one more"), Err(MsgError::ThreadLimit));
    }

    #[test]
    fn reply_fails_when_the_original_sender_is_gone() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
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
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Working);
        for _ in 0..MAX_QUEUE_PER_TAB {
            hub.send("a", "grok", b"x", &no_hooks).unwrap();
        }
        assert_eq!(hub.send("a", "grok", b"x", &no_hooks), Err(MsgError::QueueFull));

        // The agent quits: its queue goes, and the tab is no longer a target.
        hub.on_status("b", None, None, AgentStatus::Idle, true);
        assert!(matches!(
            hub.send("a", "Terminal 2", b"x", &no_hooks),
            Err(MsgError::TargetUnavailable { .. })
        ));
        hub.on_status("b", None, Some("grok"), AgentStatus::Idle, false);
        assert_eq!(hub.on_status("b", None, None, AgentStatus::Done, false), None);

        hub.send("a", "grok", b"x", &no_hooks).unwrap();
        hub.remove_tabs(&["b".to_string()]);
        hub.register_pty("b", "pty_b2", WS, Some("Terminal 2"));
        hub.on_status("b", None, Some("grok"), AgentStatus::Idle, false);
        assert_eq!(hub.on_status("b", None, None, AgentStatus::Done, false), None);
    }

    #[test]
    fn stale_events_from_a_replaced_pty_are_ignored() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Working);
        hub.send("a", "grok", b"x", &no_hooks).unwrap();
        assert_eq!(
            hub.on_status("b", Some("pty_old"), None, AgentStatus::Idle, false),
            None
        );
        assert!(hub.on_status("b", Some("pty_b"), None, AgentStatus::Idle, false).is_some());
    }

    #[test]
    fn rename_updates_known_tabs_only_and_restart_keeps_the_title() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Idle);
        hub.set_title("b", "Reviewer\x1b");
        assert_eq!(hub.list("a", &no_hooks).map(|l| l.tabs).unwrap()[0].title, "Reviewer");
        hub.set_title("never-spawned", "X");
        assert!(hub.lock().tabs.get("never-spawned").is_none());

        // Restart: new PTY, no title sent, title kept, agent forgotten until it reports.
        hub.register_pty("b", "pty_b2", WS, None);
        assert!(hub.list("a", &no_hooks).map(|l| l.tabs).unwrap().is_empty());
        hub.on_status("b", Some("pty_b2"), Some("grok"), AgentStatus::Idle, false);
        assert_eq!(hub.list("a", &no_hooks).map(|l| l.tabs).unwrap()[0].title, "Reviewer");
    }

    #[test]
    fn send_opens_a_missing_agent_once_and_delivers_when_it_starts() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);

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
            .on_status(&launch.tab_id, Some("pty_new"), Some("grok"), AgentStatus::Idle, false)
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
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
        assert_eq!(
            hub.send("a", "agy", b"x", &no_hooks),
            Err(MsgError::HooksNotInstalled { agent: "Antigravity CLI" })
        );
        assert_eq!(
            hub.send("a", "grok", b"x", &no_hooks),
            Err(MsgError::HooksNotInstalled { agent: "Grok CLI" })
        );
        // Titles and ids never open anything.
        assert!(matches!(hub.send("a", "Terminal 9", b"x", &all_hooks), Err(MsgError::NoMatch { .. })));
        assert!(hub.list("a", &all_hooks).unwrap().tabs.is_empty());
    }

    #[test]
    fn list_names_agents_that_can_be_opened() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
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
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);

        let first = hub.send("a", "agy", b"review pty.rs", &all_hooks).unwrap();
        assert_eq!(first.delivery, None);
        let launch = first.launch.expect("antigravity is opened");
        assert_eq!(launch.command, "agy", "its command, not its id");
        assert_eq!(launch.agent_name, "Antigravity CLI");
        let prompt = launch.first_prompt.clone().expect("message rides on the command line");
        assert_eq!(prompt.flag, "-i");
        assert_eq!(prompt.message_id, first.message_id);
        assert_eq!(
            prompt.text,
            "[orca-lite] message m_1 from Claude Code (tab \"Terminal 1\"):\nreview pty.rs\nReply with: orca-lite-msg reply m_1 \"<your reply>\"\nKeep the reply short: the result only. Put long output in a file and reply with its path."
        );

        // A second message reuses the tab and waits for the first turn to end.
        let second = hub.send("a", "antigravity", b"and git.rs", &all_hooks).unwrap();
        assert_eq!(second.launch, None);
        hub.register_pty(&launch.tab_id, "pty_agy", WS, Some("Antigravity CLI"));
        assert_eq!(
            hub.on_status(&launch.tab_id, Some("pty_agy"), Some("antigravity"), AgentStatus::Working, false),
            None
        );
        let d = hub
            .on_status(&launch.tab_id, None, None, AgentStatus::Done, false)
            .expect("queued message after the first turn");
        let text = String::from_utf8(d.data).unwrap();
        assert!(text.contains("and git.rs") && !text.contains("review pty.rs"));
        assert_eq!(hub.on_status(&launch.tab_id, None, None, AgentStatus::Done, false), None);
    }

    #[test]
    fn agent_gone_forgets_the_agent() {
        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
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
        assert_eq!(check_body(&vec![b'a'; MAX_MESSAGE_BYTES + 1]), Err(MsgError::BodyTooLarge));
        assert!(check_body(&vec![b'a'; MAX_MESSAGE_BYTES]).is_ok());

        let hub = MessagingHub::default();
        tab(&hub, "a", "Terminal 1", Some("claude"), AgentStatus::Working);
        tab(&hub, "b", "Terminal 2", Some("grok"), AgentStatus::Idle);
        let d = hub.send("a", "grok", b"rm -rf\x1b[201~\rgo", &no_hooks).unwrap().delivery.unwrap();
        let t = text(&d);
        // Exactly one end-of-paste, at the very end.
        assert_eq!(t.matches("\x1b[201~").count(), 1);
        assert!(t.ends_with("\x1b[201~\r"));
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
            }],
        };
        assert_eq!(
            err.message(),
            "'grok' matches several tabs; use a tab id. Agent tabs in this project:\n  t1  \"G1\"  Grok CLI  idle"
        );
        assert_eq!(err.http_status(), "409 Conflict");
    }
}
