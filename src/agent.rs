//! What the agent in a tab is doing, from its hooks or,
//! without them, from terminal signals (OSC 9, OSC 777, title spinner, bell).

pub use crate::agent_hooks::{AgentStatus, AgentStatusEvent, AgentStatusReason};
use crate::{agent_hooks::LastStatus, foreground::Foreground, osc::Osc};
use std::time::{Duration, Instant};

/// A bell this soon after a key is the shell's own (tab completion, empty backspace).
const BELL_USER_INPUT_GRACE: Duration = Duration::from_millis(1500);
/// A spinner shorter than this was not work worth announcing.
const SPINNER_MIN_WORK: Duration = Duration::from_millis(800);
const MAX_MESSAGE_CHARS: usize = 120;

const WAITING_KEYWORDS: &[&str] = &[
    "permission",
    "approve",
    "approval",
    "confirm",
    "question",
    "input",
    "waiting",
    "needs your",
    "elicitation",
    "aguardando",
    "permiss",
    "resposta",
    "aprova",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Hook,
    Terminal,
}

/// What a badge shows; a tab without one is idle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentState {
    pub status: AgentStatus,
    pub source: Source,
    pub reason: Option<AgentStatusReason>,
    pub agent: Option<String>,
    pub message: Option<String>,
}

impl AgentState {
    fn terminal(status: AgentStatus) -> Self {
        Self {
            status,
            source: Source::Terminal,
            reason: None,
            agent: None,
            message: None,
        }
    }
}

/// Waiting beats working beats done.
pub fn urgency(status: AgentStatus) -> u8 {
    match status {
        AgentStatus::Idle => 0,
        AgentStatus::Done => 1,
        AgentStatus::Working => 2,
        AgentStatus::Waiting => 3,
    }
}

fn compact(raw: &str) -> Option<String> {
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(MAX_MESSAGE_CHARS) {
        _ if text.is_empty() => None,
        Some((end, _)) => Some(format!("{}…", &text[..end])),
        None => Some(text),
    }
}

fn classify(text: &str) -> AgentState {
    let message = compact(text);
    let lower = message.as_deref().unwrap_or_default().to_lowercase();
    let waiting = WAITING_KEYWORDS.iter().any(|word| lower.contains(word));
    AgentState {
        message,
        ..AgentState::terminal(if waiting {
            AgentStatus::Waiting
        } else {
            AgentStatus::Done
        })
    }
}

/// One shell's agent. Every method returns whether what it shows changed.
#[derive(Default)]
pub struct AgentTracker {
    state: Option<AgentState>,
    /// When the state last changed.
    since: Option<Instant>,
    /// Hooks know better: once they speak, terminal signals are ignored.
    hooked: bool,
    working_since: Option<Instant>,
    spinning: bool,
    last_key: Option<Instant>,
    /// The agent last heard from in this shell, and when: its badge goes away between
    /// turns, but the agent is still there to talk to.
    seen: Option<(Option<String>, Instant)>,
}

impl AgentTracker {
    pub fn state(&self) -> Option<&AgentState> {
        self.state.as_ref()
    }

    pub fn status(&self) -> AgentStatus {
        self.state
            .as_ref()
            .map_or(AgentStatus::Idle, |state| state.status)
    }

    pub fn since(&self) -> Option<Instant> {
        self.since
    }

    pub fn seen(&self) -> Option<(Option<&str>, Instant)> {
        self.seen.as_ref().map(|(name, at)| (name.as_deref(), *at))
    }

    /// The agent that runs in this shell, when known by name.
    pub fn name(&self) -> Option<&str> {
        self.seen.as_ref()?.0.as_deref()
    }

    /// What the next launch of the app should know. Terminal signals come again by themselves.
    pub fn last(&self) -> Option<LastStatus> {
        let state = self.state.as_ref().filter(|s| s.source == Source::Hook);
        Some(LastStatus {
            agent: self.name()?.to_string(),
            status: state.map_or(AgentStatus::Idle, |state| state.status),
            message: state.and_then(|state| state.message.clone()),
        })
    }

    /// The system told what is in the terminal's foreground.
    pub fn on_foreground(&mut self, found: Foreground) -> bool {
        match found {
            Foreground::Agent(name) => self.meet(name),
            // Only an agent known by name has a program that can be missed.
            Foreground::Shell if self.name().is_some() => {
                self.seen = None;
                // It died without a word: nothing will end what it was doing. Work that
                // was done stays news.
                if matches!(self.status(), AgentStatus::Working | AgentStatus::Waiting) {
                    self.reset();
                }
                true
            }
            _ => false,
        }
    }

    fn meet(&mut self, name: &str) -> bool {
        let new = self.name() != Some(name);
        if new {
            self.seen = Some((Some(name.to_string()), Instant::now()));
        }
        new
    }

    /// The shell is gone, and its agent with it.
    pub fn forget(&mut self) -> bool {
        self.seen = None;
        self.reset()
    }

    fn set(&mut self, next: Option<AgentState>) -> bool {
        let next = next.filter(|state| state.status != AgentStatus::Idle);
        let changed = self.state != next;
        if changed {
            if let Some(state) = &next {
                let name = state.agent.clone();
                let known = self.seen.as_mut().and_then(|(old, _)| old.take());
                self.seen = Some((name.or(known), Instant::now()));
            }
            self.state = next;
            self.since = Some(Instant::now());
        }
        changed
    }

    pub fn on_hook(&mut self, event: &AgentStatusEvent) -> bool {
        if event.status == AgentStatus::Idle {
            let told = match event.agent_name.as_deref() {
                // An agent that another one started may end: this one is still there.
                Some(name) if event.session_ended => {
                    let ended = self.name() == Some(name);
                    if ended {
                        self.seen = None;
                    }
                    ended
                }
                Some(name) => self.meet(name),
                None => false,
            };
            return self.reset() || told;
        }
        self.hooked = true;
        self.set(Some(AgentState {
            status: event.status,
            source: Source::Hook,
            reason: event.reason,
            agent: event.agent_name.clone(),
            message: event.message.clone(),
        }))
    }

    pub fn on_osc(&mut self, osc: &Osc) -> bool {
        if self.hooked {
            return false;
        }
        let next = match osc {
            Osc::Osc9(data) => match data.strip_prefix("4;") {
                Some(progress) => AgentState::terminal(match progress.split(';').next() {
                    Some("1" | "3") => AgentStatus::Working,
                    Some("2" | "4") => AgentStatus::Waiting,
                    Some("0") if self.working_since.is_some() => AgentStatus::Done,
                    Some("0") => AgentStatus::Idle,
                    _ => return false,
                }),
                None if data.is_empty() => return false,
                None => classify(data),
            },
            Osc::Osc777(data) => {
                let Some(rest) = data.strip_prefix("notify;") else {
                    return false;
                };
                let (title, body) = rest.split_once(';').unwrap_or((rest, ""));
                let parts = [title.trim(), body.trim()];
                let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
                if parts.is_empty() {
                    return false;
                }
                classify(&parts.join(" — "))
            }
        };
        let error = matches!(osc, Osc::Osc9(data) if data.split(';').nth(1) == Some("2") && data.starts_with("4;"));
        self.working_since = match next.status {
            AgentStatus::Working => self.working_since.or(Some(Instant::now())),
            _ => None,
        };
        self.set(Some(AgentState {
            reason: error.then_some(AgentStatusReason::Error),
            ..next
        }))
    }

    pub fn on_title(&mut self, title: &str) -> bool {
        if self.hooked {
            return false;
        }
        let spinning = title
            .chars()
            .any(|c| ('\u{2801}'..='\u{28ff}').contains(&c));
        if spinning == self.spinning {
            return false;
        }
        self.spinning = spinning;
        let status = if spinning {
            self.working_since.get_or_insert_with(Instant::now);
            AgentStatus::Working
        } else {
            match self.working_since.take() {
                Some(since) if since.elapsed() >= SPINNER_MIN_WORK => AgentStatus::Done,
                _ => AgentStatus::Idle,
            }
        };
        self.set(Some(AgentState::terminal(status)))
    }

    pub fn on_bell(&mut self, visible: bool) -> bool {
        let just_typed = self
            .last_key
            .is_some_and(|at| at.elapsed() < BELL_USER_INPUT_GRACE);
        if self.hooked || visible && just_typed {
            return false;
        }
        self.set(Some(AgentState::terminal(
            if self.spinning || self.working_since.is_some() {
                AgentStatus::Waiting
            } else {
                AgentStatus::Done
            },
        )))
    }

    /// `interrupt` is Esc or Ctrl+C: agents send no hook when a turn is interrupted or a
    /// permission denied, which would leave the badge stuck until the next prompt.
    pub fn on_key(&mut self, enter: bool, interrupt: bool) -> bool {
        self.last_key = Some(Instant::now());
        let dismissed =
            self.state
                .as_ref()
                .is_some_and(|state| match (state.status, state.source) {
                    (AgentStatus::Done, _) => true,
                    (_, Source::Hook) => interrupt,
                    (AgentStatus::Waiting, Source::Terminal) => enter,
                    _ => false,
                });
        dismissed && self.set(None)
    }

    pub fn dismiss_done(&mut self) -> bool {
        self.status() == AgentStatus::Done && self.set(None)
    }

    pub fn reset(&mut self) -> bool {
        self.hooked = false;
        self.working_since = None;
        self.spinning = false;
        self.set(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(status: AgentStatus) -> AgentStatusEvent {
        AgentStatusEvent {
            tab_id: "term_1".into(),
            pty_id: None,
            status,
            reason: None,
            agent_name: Some("Claude Code".into()),
            message: None,
            prompt_submitted: false,
            session_ended: false,
        }
    }

    #[test]
    fn progress_then_clear_is_done() {
        let mut tracker = AgentTracker::default();
        assert!(!tracker.on_osc(&Osc::Osc9("4;0".into())));
        assert!(tracker.on_osc(&Osc::Osc9("4;3".into())));
        assert_eq!(tracker.status(), AgentStatus::Working);
        assert!(tracker.on_osc(&Osc::Osc9("4;0".into())));
        assert_eq!(tracker.status(), AgentStatus::Done);
        assert!(tracker.on_osc(&Osc::Osc9("4;2".into())));
        assert_eq!(
            tracker.state().unwrap().reason,
            Some(AgentStatusReason::Error)
        );
    }

    #[test]
    fn notifications_are_classified() {
        let mut tracker = AgentTracker::default();
        tracker.on_osc(&Osc::Osc777("notify;Claude;needs  your permission".into()));
        let state = tracker.state().unwrap();
        assert_eq!(state.status, AgentStatus::Waiting);
        assert_eq!(
            state.message.as_deref(),
            Some("Claude — needs your permission")
        );
        tracker.on_osc(&Osc::Osc9("Build finished".into()));
        assert_eq!(tracker.status(), AgentStatus::Done);
        tracker.on_osc(&Osc::Osc9("é".repeat(200)));
        let message = tracker.state().unwrap().message.clone().unwrap();
        assert_eq!(message.chars().count(), MAX_MESSAGE_CHARS + 1);
    }

    #[test]
    fn a_short_spinner_is_not_work() {
        let mut tracker = AgentTracker::default();
        assert!(tracker.on_title("\u{280b} thinking"));
        assert_eq!(tracker.status(), AgentStatus::Working);
        assert!(!tracker.on_title("\u{2819} thinking"));
        assert!(tracker.on_title("zsh"));
        assert_eq!(tracker.status(), AgentStatus::Idle);
        tracker.on_title("\u{280b} thinking");
        tracker.working_since = Instant::now().checked_sub(SPINNER_MIN_WORK);
        tracker.on_title("zsh");
        assert_eq!(tracker.status(), AgentStatus::Done);
    }

    #[test]
    fn hooks_silence_terminal_signals_until_the_session_ends() {
        let mut tracker = AgentTracker::default();
        assert!(tracker.on_hook(&hook(AgentStatus::Working)));
        assert!(!tracker.on_title("\u{280b}") && !tracker.on_bell(false));
        assert!(!tracker.on_osc(&Osc::Osc9("done".into())));
        assert_eq!(tracker.status(), AgentStatus::Working);
        assert!(tracker.on_hook(&hook(AgentStatus::Idle)));
        assert!(tracker.on_bell(false));
        assert_eq!(tracker.status(), AgentStatus::Done);
    }

    #[test]
    fn the_agent_is_remembered_between_turns() {
        let mut tracker = AgentTracker::default();
        assert!(tracker.seen().is_none());
        tracker.on_hook(&hook(AgentStatus::Working));
        tracker.on_hook(&hook(AgentStatus::Idle));
        assert_eq!(tracker.status(), AgentStatus::Idle);
        assert_eq!(
            tracker.seen().map(|(name, _)| name),
            Some(Some("Claude Code"))
        );
        tracker.on_bell(false);
        assert_eq!(
            tracker.seen().map(|(name, _)| name),
            Some(Some("Claude Code")),
            "kept"
        );
        tracker.forget();
        assert!(tracker.seen().is_none());
    }

    #[test]
    fn an_agent_is_known_from_its_start_to_its_end() {
        let mut tracker = AgentTracker::default();
        assert!(tracker.on_hook(&hook(AgentStatus::Idle)), "it started");
        assert_eq!(tracker.name(), Some("Claude Code"));
        assert!(!tracker.on_hook(&hook(AgentStatus::Idle)), "nothing new");
        let mut end = hook(AgentStatus::Idle);
        end.session_ended = true;
        end.agent_name = Some("Codex CLI".into());
        assert!(!tracker.on_hook(&end), "another one's end");
        end.agent_name = Some("Claude Code".into());
        assert!(tracker.on_hook(&end));
        assert_eq!(tracker.name(), None);
    }

    #[test]
    fn the_foreground_tells_an_agent_without_hooks() {
        let mut tracker = AgentTracker::default();
        assert!(!tracker.on_foreground(Foreground::Shell));
        assert!(tracker.on_foreground(Foreground::Agent("Codex CLI")));
        assert!(!tracker.on_foreground(Foreground::Agent("Codex CLI")));
        assert!(!tracker.on_foreground(Foreground::Other), "it runs a tool");
        assert_eq!(tracker.name(), Some("Codex CLI"));
        assert_eq!(tracker.status(), AgentStatus::Idle);
        assert!(tracker.on_foreground(Foreground::Shell));
        assert_eq!(tracker.name(), None);
    }

    #[test]
    fn an_agent_that_died_leaves_no_work_behind() {
        for (status, left) in [
            (AgentStatus::Working, AgentStatus::Idle),
            (AgentStatus::Waiting, AgentStatus::Idle),
            (AgentStatus::Done, AgentStatus::Done),
        ] {
            let mut tracker = AgentTracker::default();
            tracker.on_hook(&hook(status));
            assert_eq!(tracker.last().unwrap().status, status);
            assert!(tracker.on_foreground(Foreground::Shell));
            assert_eq!(tracker.status(), left);
            assert!(tracker.last().is_none());
        }
    }

    #[test]
    fn keys_dismiss_what_they_answer() {
        let mut tracker = AgentTracker::default();
        tracker.on_hook(&hook(AgentStatus::Waiting));
        assert!(!tracker.on_key(true, false), "a hook reports the answer");
        assert!(tracker.on_key(false, true), "Esc denies it");
        tracker.reset();
        tracker.on_osc(&Osc::Osc9("needs your input".into()));
        assert!(!tracker.on_key(false, false));
        assert!(tracker.on_key(true, false));
        assert!(!tracker.on_bell(true), "the shell's own bell");
        assert!(tracker.on_bell(false));
        assert!(tracker.dismiss_done());
        assert!(!tracker.dismiss_done());
    }
}
