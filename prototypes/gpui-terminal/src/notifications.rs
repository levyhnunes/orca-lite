//! Port of `src/lib/agentNotifications.ts`: what a desktop notification says, and how often.

use crate::agent::{AgentState, AgentStatus, AgentStatusReason};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const COOLDOWN: Duration = Duration::from_millis(2500);

/// Whether going from `before` to `after` is worth interrupting someone.
pub fn announces(before: AgentStatus, after: AgentStatus) -> bool {
    after != before && matches!(after, AgentStatus::Waiting | AgentStatus::Done)
}

pub fn title(state: &AgentState) -> String {
    let agent = state.agent.as_deref().unwrap_or("Agent");
    let what = match (state.status, state.reason) {
        (AgentStatus::Waiting, Some(AgentStatusReason::Permission)) => "needs permission",
        (AgentStatus::Waiting, Some(AgentStatusReason::Question)) => "has a question",
        (AgentStatus::Waiting, Some(AgentStatusReason::Error)) => "hit an error",
        (AgentStatus::Waiting, None) => "is waiting for input",
        _ => "finished",
    };
    format!("{agent} {what}")
}

pub fn body(workspace: &str, tab: &str, message: Option<&str>) -> String {
    let location = format!("{workspace} · {tab}");
    match message {
        Some(message) => format!("{location}\n{message}"),
        None => location,
    }
}

/// Keeps a flapping agent from flooding the notification center.
#[derive(Default)]
pub struct Cooldown(HashMap<String, Instant>);

impl Cooldown {
    pub fn allows(&mut self, tab: &str, status: AgentStatus) -> bool {
        self.0.retain(|_, at| at.elapsed() < COOLDOWN);
        let key = format!("{tab}:{status:?}");
        let allowed = !self.0.contains_key(&key);
        if allowed {
            self.0.insert(key, Instant::now());
        }
        allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Source;

    #[test]
    fn says_what_the_app_says() {
        let mut state = AgentState {
            status: AgentStatus::Waiting,
            source: Source::Hook,
            reason: Some(AgentStatusReason::Permission),
            agent: Some("Claude Code".into()),
            message: None,
        };
        assert_eq!(title(&state), "Claude Code needs permission");
        (state.reason, state.agent) = (None, None);
        assert_eq!(title(&state), "Agent is waiting for input");
        state.status = AgentStatus::Done;
        assert_eq!(title(&state), "Agent finished");
        assert_eq!(
            body("orca (main)", "Terminal 1", Some("ok")),
            "orca (main) · Terminal 1\nok"
        );
        assert!(announces(AgentStatus::Working, AgentStatus::Done));
        assert!(!announces(AgentStatus::Done, AgentStatus::Done));
        assert!(!announces(AgentStatus::Done, AgentStatus::Working));
    }

    #[test]
    fn repeats_wait() {
        let mut cooldown = Cooldown::default();
        assert!(cooldown.allows("a", AgentStatus::Done));
        assert!(!cooldown.allows("a", AgentStatus::Done));
        assert!(cooldown.allows("a", AgentStatus::Waiting));
        assert!(cooldown.allows("b", AgentStatus::Done));
    }
}
