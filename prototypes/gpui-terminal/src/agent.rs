//! Reduced port of `src/lib/agentSignals.ts`: just the terminal-signal fallback
//! (OSC 9 / OSC 777 / title spinner / bell), enough to show the signals still work.

use crate::osc::Osc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentStatus {
    #[default]
    Idle,
    Working,
    Waiting,
    Done,
}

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

fn classify(text: &str) -> AgentStatus {
    let lower = text.to_lowercase();
    if WAITING_KEYWORDS
        .iter()
        .any(|keyword| lower.contains(keyword))
    {
        AgentStatus::Waiting
    } else {
        AgentStatus::Done
    }
}

#[derive(Default)]
pub struct AgentTracker {
    pub status: AgentStatus,
    spinning: bool,
}

impl AgentTracker {
    pub fn on_osc(&mut self, osc: &Osc) {
        let next = match osc {
            Osc::Osc9(data) => match data.strip_prefix("4;") {
                Some(progress) => match progress.split(';').next() {
                    Some("1" | "3") => AgentStatus::Working,
                    Some("2" | "4") => AgentStatus::Waiting,
                    Some("0") if self.status == AgentStatus::Working => AgentStatus::Done,
                    Some("0") => AgentStatus::Idle,
                    _ => return,
                },
                None if data.is_empty() => return,
                None => classify(data),
            },
            Osc::Osc777(data) => match data.strip_prefix("notify;") {
                Some(text) => classify(text),
                None => return,
            },
        };
        self.status = next;
    }

    pub fn on_title(&mut self, title: &str) {
        let spinning = title
            .chars()
            .any(|c| ('\u{2801}'..='\u{28ff}').contains(&c));
        if spinning != self.spinning {
            self.spinning = spinning;
            self.status = if spinning {
                AgentStatus::Working
            } else {
                AgentStatus::Done
            };
        }
    }

    pub fn on_background_bell(&mut self) {
        self.status = if self.spinning {
            AgentStatus::Waiting
        } else {
            AgentStatus::Done
        };
    }

    pub fn on_user_key(&mut self) {
        if matches!(self.status, AgentStatus::Done | AgentStatus::Waiting) {
            self.status = AgentStatus::Idle;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_then_clear_is_done() {
        let mut tracker = AgentTracker::default();
        tracker.on_osc(&Osc::Osc9("4;3".into()));
        assert_eq!(tracker.status, AgentStatus::Working);
        tracker.on_osc(&Osc::Osc9("4;0".into()));
        assert_eq!(tracker.status, AgentStatus::Done);
    }

    #[test]
    fn notifications_are_classified() {
        let mut tracker = AgentTracker::default();
        tracker.on_osc(&Osc::Osc777("notify;Claude;needs your permission".into()));
        assert_eq!(tracker.status, AgentStatus::Waiting);
        tracker.on_osc(&Osc::Osc9("Build finished".into()));
        assert_eq!(tracker.status, AgentStatus::Done);
    }

    #[test]
    fn title_spinner_toggles_working() {
        let mut tracker = AgentTracker::default();
        tracker.on_title("\u{280b} thinking");
        assert_eq!(tracker.status, AgentStatus::Working);
        tracker.on_title("zsh");
        assert_eq!(tracker.status, AgentStatus::Done);
    }
}
