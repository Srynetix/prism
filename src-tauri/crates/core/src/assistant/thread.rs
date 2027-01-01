//! The assistant's main thread: one conversation for the user, made of the CLI sessions that take
//! turns behind it. A session's context fills up and a day ends: Prism starts the next one (a new
//! agent in the assistant's folder) with the last words of the previous one, and the thread goes
//! on. Which sessions make it, in order, and the side threads opened from it, are kept in
//! `thread.json` in the assistant's folder, by profile.

use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::state::{Agent, AgentState};

/// Why a session of the thread started.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "ThreadRotation"))]
#[serde(rename_all = "snake_case")]
pub enum Rotation {
    /// The thread's first one.
    First,
    /// The previous one was from another day.
    Daily,
    /// The previous one's context was full past `[agents.assistant] context_percent`.
    Context,
    /// The previous one had ended (stopped, its CLI gone).
    Ended,
}

/// A session of the thread: an agent of the assistant.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "ThreadSession"))]
pub struct Session {
    pub agent: String,
    pub started_at: DateTime<Utc>,
    pub reason: Rotation,
}

/// A side thread: a conversation of its own opened from the thread for a big request, its line
/// kept in the session it was opened from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "ThreadSide"))]
pub struct Side {
    pub agent: String,
    pub title: String,
    pub at: DateTime<Utc>,
    /// The session it was opened from; absent before the thread's first one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session: Option<String>,
}

/// The thread as `thread.json` keeps it and the window shows it: its sessions, oldest first, the
/// last one current; its side threads, oldest first.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct Thread {
    pub sessions: Vec<Session>,
    pub sides: Vec<Side>,
    /// When it introduced itself (its first meeting: name, colour, tone, briefs chosen).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub met: Option<DateTime<Utc>>,
}

/// The thread keeps this many days of sessions and side threads (the current session always):
/// older ones are let go from `thread.json` and the snapshot, their CLI transcripts stay on disk.
pub const KEEP_DAYS: i64 = 30;

impl Thread {
    /// Sessions and side threads older than `KEEP_DAYS` let go; changed or not.
    pub fn prune(&mut self, now: DateTime<Utc>) -> bool {
        let since = now - chrono::Duration::days(KEEP_DAYS);
        let (sessions, sides) = (self.sessions.len(), self.sides.len());
        let last = self.sessions.len().saturating_sub(1);
        let mut i = 0;
        self.sessions.retain(|s| {
            i += 1;
            i - 1 == last || s.started_at >= since
        });
        self.sides.retain(|x| x.at >= since);
        self.sessions.len() != sessions || self.sides.len() != sides
    }

    pub fn current(&self) -> Option<&Session> {
        self.sessions.last()
    }

    /// The agent is one of the thread's sessions (not a side thread).
    pub fn holds(&self, agent: &str) -> bool {
        self.sessions.iter().any(|s| s.agent == agent)
    }
}

pub fn path(cfg: &Config) -> PathBuf {
    super::dir(cfg).join("thread.json")
}

pub fn load(cfg: &Config) -> Thread {
    load_from(&path(cfg))
}

/// Read as written; missing or unreadable (kept aside), an empty thread (it starts again, the memory stays).
pub fn load_from(file: &Path) -> Thread {
    super::store::load(file)
}

pub fn save(cfg: &Config, thread: &Thread) -> Result<()> {
    save_to(&path(cfg), thread)
}

pub fn save_to(file: &Path, thread: &Thread) -> Result<()> {
    super::store::save(file, thread)
}

/// Whether the next words go to a new session, and why: none yet; its agent gone or ended; started
/// on another day (local time); its context filled past `percent` %. `None`: the current one takes them.
pub fn rotation(current: Option<&Session>, agent: Option<&Agent>, now: DateTime<Utc>, percent: u8) -> Option<Rotation> {
    let Some(session) = current else { return Some(Rotation::First) };
    let Some(agent) = agent else { return Some(Rotation::Ended) };
    if !matches!(agent.state, AgentState::Running) {
        return Some(Rotation::Ended);
    }
    if session.started_at.with_timezone(&Local).date_naive() != now.with_timezone(&Local).date_naive() {
        return Some(Rotation::Daily);
    }
    let full = agent.context.as_ref().and_then(|c| c.size.filter(|&s| s > 0).map(|s| c.used.saturating_mul(100) / s));
    if full.is_some_and(|p| p >= u64::from(percent.clamp(10, 100))) {
        return Some(Rotation::Context);
    }
    None
}

/// One exchange of the previous session, as handed over: your words, the end of its answer.
pub struct Exchange<'a> {
    pub prompt: &'a str,
    pub reply: &'a str,
}

/// What a new session is given before the user's words: why it starts, the last exchanges of the
/// previous one (oldest first). A block the Chat shows as a reminder, out of the user's bubble.
pub fn handoff(reason: Rotation, previous: &[Exchange<'_>], text: &str) -> String {
    let why = match reason {
        Rotation::First => return text.to_string(),
        Rotation::Daily => "a new day began",
        Rotation::Context => "the previous session's context was full",
        Rotation::Ended => "the previous session had ended",
    };
    let mut out = format!("<system-reminder>\nPrism: this is a new session of your main thread with the user ({why}). The thread goes on: do not greet them again nor say that you start over.");
    let said: Vec<&Exchange> = previous.iter().filter(|e| !e.prompt.trim().is_empty() || !e.reply.trim().is_empty()).collect();
    if said.is_empty() {
        out.push_str(" Nothing was said in the previous session.");
    } else {
        out.push_str(" What was said last, oldest first (cut):\n");
        for e in said {
            if !e.prompt.trim().is_empty() {
                out.push_str(&format!("\n— The user: {}", super::untrusted(e.prompt.trim())));
            }
            if !e.reply.trim().is_empty() {
                out.push_str(&format!("\n— You: {}", super::untrusted(e.reply.trim())));
            }
        }
        out.push('\n');
    }
    out.push_str("\nWhat is pending there (a proposal not answered, a promise) is yours to carry on. Your memory is read as usual.\n</system-reminder>\n");
    out.push_str(text);
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use chrono::TimeZone;

    /// An agent of the assistant, for the tests.
    pub(crate) fn agent(state: AgentState, used: u64, size: Option<u64>) -> Agent {
        use crate::state::SessionStatus;
        Agent {
            id: "a1".into(),
            provider: crate::agents::provider::Provider::Claude,
            account: None,
            title: "a1".into(),
            category: None,
            tags: Vec::new(),
            cwd: "/assistant".into(),
            worktree: None,
            worktree_note: None,
            worktree_gone: None,
            adopted: Vec::new(),
            places: Vec::new(),
            also: Vec::new(),
            branch: None,
            ticket: None,
            ticket_linked: false,
            mr: None,
            prompt: None,
            launch: None,
            created_at: Utc::now(),
            state,
            exit_code: None,
            status: SessionStatus::Idle,
            needs_action: None,
            own_folder: false,
            read: false,
            suggestion: None,
            suggestions: Vec::new(),
            gate: None,
            last_activity: None,
            moved_at: None,
            context: Some(crate::agents::context::ContextUse { used, size, compaction: None }),
            looping: None,
            failure: None,
            planned: false,
            usage: None,
            model: None,
            legs: Vec::new(),
        }
    }

    fn session(at: DateTime<Utc>) -> Session {
        Session { agent: "a1".into(), started_at: at, reason: Rotation::First }
    }

    #[test]
    fn rotates_when_it_must_only() {
        let now = Local.with_ymd_and_hms(2026, 12, 12, 15, 0, 0).unwrap().with_timezone(&Utc);
        let morning = Local.with_ymd_and_hms(2026, 12, 12, 8, 0, 0).unwrap().with_timezone(&Utc);
        let yesterday = Local.with_ymd_and_hms(2026, 12, 11, 23, 30, 0).unwrap().with_timezone(&Utc);
        let fresh = agent(AgentState::Running, 50_000, Some(200_000));
        assert_eq!(rotation(None, None, now, 70), Some(Rotation::First));
        assert_eq!(rotation(Some(&session(morning)), None, now, 70), Some(Rotation::Ended));
        assert_eq!(rotation(Some(&session(morning)), Some(&agent(AgentState::Exited, 0, None)), now, 70), Some(Rotation::Ended));
        assert_eq!(rotation(Some(&session(yesterday)), Some(&fresh), now, 70), Some(Rotation::Daily));
        assert_eq!(rotation(Some(&session(morning)), Some(&fresh), now, 70), None);
        assert_eq!(rotation(Some(&session(morning)), Some(&agent(AgentState::Running, 140_000, Some(200_000))), now, 70), Some(Rotation::Context));
        assert_eq!(rotation(Some(&session(morning)), Some(&agent(AgentState::Running, 139_999, Some(200_000))), now, 70), None);
        // Its window unknown: never full.
        assert_eq!(rotation(Some(&session(morning)), Some(&agent(AgentState::Running, 900_000, None)), now, 70), None);
    }

    #[test]
    fn hands_over_the_last_words() {
        assert_eq!(handoff(Rotation::First, &[], "hello"), "hello");
        let said = [Exchange { prompt: "where is the CSV export?", reply: "in shop, src/export.rs" }, Exchange { prompt: "", reply: "" }];
        let text = handoff(Rotation::Daily, &said, "and the PDF one?");
        assert!(text.starts_with("<system-reminder>\nPrism: this is a new session"));
        assert!(text.contains("(a new day began)"));
        assert!(text.contains("\n— The user: where is the CSV export?\n— You: in shop, src/export.rs\n"));
        assert!(text.ends_with("</system-reminder>\nand the PDF one?"));
        assert!(handoff(Rotation::Ended, &[], "hi").contains("Nothing was said"));
    }

    #[test]
    fn kept_and_read_again() {
        let dir = std::env::temp_dir().join(format!("prism-thread-{}", std::process::id()));
        let file = dir.join("assistant/thread.json");
        assert_eq!(load_from(&file), Thread::default());
        let at = Utc.with_ymd_and_hms(2026, 12, 12, 8, 0, 0).unwrap();
        let t = Thread { sessions: vec![session(at)], sides: vec![Side { agent: "s1".into(), title: "Plan".into(), at, session: Some("a1".into()) }], met: Some(at) };
        save_to(&file, &t).unwrap();
        assert_eq!(load_from(&file), t);
        assert!(t.holds("a1") && !t.holds("s1"));
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(load_from(&file), Thread::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_month_of_thread_is_kept_the_current_session_always() {
        use chrono::TimeZone;
        let day = |d: u32| Utc.with_ymd_and_hms(2026, 11, d, 9, 0, 0).unwrap();
        let mut t = Thread::default();
        for d in [1, 2, 20] {
            t.sessions.push(Session { agent: format!("s{d}"), started_at: day(d), reason: Rotation::Daily });
            t.sides.push(Side { agent: format!("x{d}"), title: "x".into(), at: day(d), session: None });
        }
        assert!(t.prune(day(25) + chrono::Duration::days(10)));
        assert_eq!(t.sessions.iter().map(|s| s.agent.as_str()).collect::<Vec<_>>(), ["s20"]);
        assert_eq!(t.sides.len(), 1);
        // Long idle: the current session stays, however old.
        assert!(t.prune(day(20) + chrono::Duration::days(90)));
        assert_eq!(t.sessions.len(), 1);
        assert!(!t.prune(day(20) + chrono::Duration::days(90)));
    }
}
