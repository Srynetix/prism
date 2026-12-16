//! What Prism tells its assistant on its own, without an LLM: the facts of the snapshot that
//! matter (an agent's turn over, a review asked of you, your pipeline failed…), each one an event
//! the moment it starts to hold; held, then sent in a batch to the main thread at most every
//! `[agents.assistant] batch_minutes` (a meeting about to start goes at once), never in the
//! quiet hours nor while « Do not disturb » holds them. And the two briefs of the day, at their
//! times. Only the sources of `[agents.assistant] follow` are read; nothing of a repository out of
//! its reach (`[[repos]] assistant = false`) gets through. What waits is kept in `events.json`
//! in the assistant's folder.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use anyhow::Result;
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::state::{AgentState, MergeRequest, MrState, PipelineStatus, SessionStatus, Snapshot};

/// The sources `follow` may name. `meetings` is not followed unless chosen: the agenda is the
/// user's own.
pub const SOURCES: [&str; 5] = ["agents", "mrs", "pipelines", "tickets", "meetings"];

/// How far ahead a meeting is told.
const MEETING_LEAD_MINUTES: i64 = 10;
/// The same fact again within this long (a status that flickers) is not told twice.
const AGAIN_MINUTES: i64 = 30;
/// The most events a batch says one by one; the others are counted.
const BATCH_MOST: usize = 25;
/// Events held at most (a long « Do not disturb »): the oldest let go beyond.
const HELD_MOST: usize = 200;
/// A brief missed by more than this (Prism was closed) is skipped for the day.
const BRIEF_LATE_HOURS: i64 = 3;

/// Something that happened, for the assistant.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "AssistantEvent"))]
pub struct Event {
    /// The fact's identity: the same key is the same fact (`mr:shop:142:approved`).
    pub key: String,
    /// Its source, one of `SOURCES`.
    pub source: String,
    /// One line, in English, for the assistant.
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub link: Option<String>,
    /// Sent at once, not with the next batch.
    #[serde(default)]
    pub urgent: bool,
    pub at: DateTime<Utc>,
}

impl Event {
    fn new(source: &str, key: String, text: String, link: Option<String>, at: DateTime<Utc>) -> Self {
        Event { key, source: source.into(), text, link, urgent: false, at }
    }
}

/// « Do not disturb »: the batches held until `until` (absent: until it is lifted).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "AssistantQuiet"))]
pub struct Quiet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<DateTime<Utc>>,
}

/// What `events.json` keeps: the events held, when the last batch went, the quiet asked, the day
/// each brief was written last.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Held {
    pub events: Vec<Event>,
    pub last_sent: Option<DateTime<Utc>>,
    pub quiet: Option<Quiet>,
    pub briefs: BTreeMap<String, NaiveDate>,
}

pub fn path(cfg: &Config) -> PathBuf {
    super::dir(cfg).join("events.json")
}

pub fn load(cfg: &Config) -> Held {
    super::store::load(&path(cfg))
}

pub fn save(cfg: &Config, held: &Held) -> Result<()> {
    super::store::save(&path(cfg), held)
}

impl Held {
    /// « Do not disturb » holds now.
    pub fn quiet_now(&self, now: DateTime<Utc>) -> bool {
        self.quiet.as_ref().is_some_and(|q| q.until.is_none_or(|u| now < u))
    }

    /// New events taken in, after those held; one fact held once; `HELD_MOST` at most, the latest.
    pub fn take(&mut self, events: Vec<Event>) {
        for e in events {
            if !self.events.iter().any(|h| h.key == e.key) {
                self.events.push(e);
            }
        }
        if self.events.len() > HELD_MOST {
            self.events.drain(..self.events.len() - HELD_MOST);
        }
    }
}

/* ---------- The facts ---------- */

/// Who reads what: the sources followed, the repositories out of reach.
pub struct Scope<'a> {
    cfg: &'a Config,
    follow: BTreeSet<&'a str>,
}

impl<'a> Scope<'a> {
    pub fn of(cfg: &'a Config) -> Self {
        Scope { cfg, follow: cfg.agents.assistant.follow.iter().map(|s| s.trim()).filter(|s| SOURCES.contains(s)).collect() }
    }

    pub fn follows(&self, source: &str) -> bool {
        self.follow.contains(source)
    }

    /// A repository by name the assistant may hear of (an unknown name passes).
    fn sees_repo(&self, name: Option<&str>) -> bool {
        name.is_none_or(|n| self.cfg.repos.iter().find(|r| r.name.eq_ignore_ascii_case(n)).is_none_or(|r| r.assistant))
    }

    /// A text naming no repository out of reach.
    fn sees_text(&self, text: &str) -> bool {
        super::excluded_in(self.cfg, text).is_none()
    }
}

/// A source has been read once at least: before, its facts are taken as they are, not as news.
pub fn ready(source: &str, s: &Snapshot) -> bool {
    match source {
        "mrs" | "pipelines" => !s.gitlab || s.answered.contains("gitlab") || !s.merge_requests.is_empty(),
        "tickets" => s.tracker.is_none() || s.sprint.is_some(),
        "meetings" => s.agenda.is_some() || !s.calendar,
        _ => true,
    }
}

fn mine(s: &Snapshot, m: &MergeRequest) -> bool {
    [&s.me, &s.me_elsewhere].into_iter().flatten().any(|me| m.author.eq_ignore_ascii_case(me))
}

fn asked_of_me(s: &Snapshot, m: &MergeRequest) -> bool {
    [&s.me, &s.me_elsewhere].into_iter().flatten().any(|me| m.reviewers.iter().any(|r| r.eq_ignore_ascii_case(me)) && !m.approved_by.iter().any(|a| a.eq_ignore_ascii_case(me)))
}

fn mr_name(m: &MergeRequest) -> String {
    match &m.repo {
        Some(r) => format!("MR !{} « {} » ({r})", m.iid, m.title),
        None => format!("MR !{} « {} »", m.iid, m.title),
    }
}

/// The facts that hold in `s` now, for the sources followed, by source.
pub fn facts(s: &Snapshot, scope: &Scope, now: DateTime<Utc>) -> Vec<Event> {
    let mut out = Vec::new();
    if scope.follows("agents") {
        for a in &s.agents {
            if a.launch.as_ref().is_some_and(|l| l.assistant) || a.state != AgentState::Running {
                continue;
            }
            let repo = [Some(a.cwd.as_str()), a.worktree.as_deref()].into_iter().flatten().find_map(|d| s.repo_of_dir(d));
            if !scope.sees_repo(repo.as_deref()) {
                continue;
            }
            let name = format!("agent « {} »{}", a.title, repo.as_ref().map(|r| format!(" ({r})")).unwrap_or_default());
            let (what, text) = match a.status {
                SessionStatus::Failed => ("failed", format!("The {name} stopped on an error: {}", a.failure.as_ref().and_then(|f| f.text.clone()).unwrap_or_else(|| a.needs_action.clone().unwrap_or_default()))),
                SessionStatus::WaitingTool => ("permission", format!("The {name} waits for a permission")),
                SessionStatus::NeedsYou if a.needs_action.is_some() => ("asks", format!("The {name} asks the user something ({})", a.needs_action.as_deref().unwrap_or_default())),
                SessionStatus::NeedsYou | SessionStatus::ReviewReady | SessionStatus::Completed => ("done", format!("The {name} finished its turn")),
                _ => continue,
            };
            out.push(Event::new("agents", format!("agent:{}:{what}", a.id), format!("{text} (agent {})", a.id), None, now));
        }
    }
    let open = |m: &&MergeRequest| scope.sees_repo(m.repo.as_deref());
    if scope.follows("mrs") {
        for m in s.merge_requests.iter().filter(open) {
            let key = |what: &str| format!("mr:{}:{}:{what}", m.repo.as_deref().unwrap_or("-"), m.iid);
            let link = Some(m.url.clone());
            let name = mr_name(m);
            let mut push = |what: &str, text: String| out.push(Event::new("mrs", key(what), text, link.clone(), now));
            if m.state == MrState::Merged && mine(s, m) {
                push("merged", format!("Your {name} was merged"));
                continue;
            }
            if m.state != MrState::Opened {
                continue;
            }
            if mine(s, m) {
                if !m.approved_by.is_empty() && m.approvals_left <= 0 {
                    push("approved", format!("Your {name} is approved"));
                }
                if !m.changes_requested_by.is_empty() {
                    push("changes", format!("Changes asked on your {name} by {}", m.changes_requested_by.join(", ")));
                }
                if m.open_threads > 0 {
                    push("threads", format!("Your {name} has {} open review thread(s)", m.open_threads));
                }
                if m.conflicts {
                    push("conflicts", format!("Your {name} is in conflict with {}", m.target_branch));
                }
            } else if !m.draft && asked_of_me(s, m) {
                push("review", format!("Your review is asked on {name}, by {}", if m.author_name.is_empty() { &m.author } else { &m.author_name }));
            }
        }
    }
    if scope.follows("pipelines") {
        for m in s.merge_requests.iter().filter(open).filter(|m| m.state == MrState::Opened && mine(s, m)) {
            if m.pipeline != Some(PipelineStatus::Failed) {
                continue;
            }
            let id = m.head_pipeline.as_ref().map(|p| p.id).unwrap_or_default();
            let jobs = m.head_pipeline.as_ref().map(|p| p.failed_jobs.join(", ")).filter(|j| !j.is_empty());
            let text = format!("The pipeline failed on your {}{}", mr_name(m), jobs.map(|j| format!(": {j}")).unwrap_or_default());
            let link = m.head_pipeline.as_ref().map(|p| p.url.clone()).or_else(|| Some(m.url.clone()));
            out.push(Event::new("pipelines", format!("ci:{}:{}:{id}", m.repo.as_deref().unwrap_or("-"), m.iid), text, link, now));
        }
    }
    if scope.follows("tickets") {
        let tickets = s.sprint.iter().flat_map(|sp| &sp.tickets).chain(&s.outside_sprint.tickets);
        let me = s.tracker_me.as_ref().map(|p| p.id);
        let mut seen = BTreeSet::new();
        for t in tickets.filter(|t| !t.closed && scope.sees_repo(t.repo.as_deref())) {
            if !seen.insert(&t.task_id) {
                continue;
            }
            if me.is_some_and(|me| t.assignees.iter().any(|p| p.id == me)) {
                out.push(Event::new("tickets", format!("ticket:{}:mine", t.task_id), format!("The ticket {} « {} » is assigned to you ({})", t.id, t.name, t.status), Some(t.url.clone()), now));
            }
            if let Some(to) = s.unblocked.get(&t.task_id) {
                out.push(Event::new("tickets", format!("ticket:{}:unblocked", t.task_id), format!("The ticket {} « {} » is no longer blocked: it can move to {to}", t.id, t.name), Some(t.url.clone()), now));
            }
        }
    }
    if scope.follows("meetings") {
        for e in s.agenda.iter().flat_map(|a| &a.events).filter(|e| !e.canceled && !e.all_day && !e.free) {
            let left = e.start - now;
            if left > Duration::zero() && left <= Duration::minutes(MEETING_LEAD_MINUTES) {
                let at = e.start.with_timezone(&Local).format("%H:%M");
                let mut ev = Event::new("meetings", format!("meet:{}:{}", e.id, e.start.timestamp()), format!("The meeting « {} » starts at {at}", e.title), e.join_url.clone(), now);
                ev.urgent = true;
                out.push(ev);
            }
        }
    }
    out.retain(|e| scope.sees_text(&e.text));
    out
}

/* ---------- From facts to events ---------- */

/// What was seen last: a fact is news the moment it starts to hold, once its source has been read.
#[derive(Debug, Default)]
pub struct Watcher {
    holding: BTreeSet<String>,
    primed: BTreeSet<String>,
    told: HashMap<String, DateTime<Utc>>,
}

impl Watcher {
    /// The facts of now (`facts`), the sources read (`ready`): the news among them.
    pub fn step(&mut self, facts: Vec<Event>, ready: impl Fn(&str) -> bool, now: DateTime<Utc>) -> Vec<Event> {
        let fresh: BTreeSet<String> = SOURCES.iter().filter(|s| ready(s) && !self.primed.contains(**s)).map(|s| s.to_string()).collect();
        let mut news = Vec::new();
        let mut holding = BTreeSet::new();
        for f in facts {
            holding.insert(f.key.clone());
            let new = !self.holding.contains(&f.key) && ready(&f.source) && !fresh.contains(&f.source);
            let again = self.told.get(&f.key).is_some_and(|t| now - *t < Duration::minutes(AGAIN_MINUTES));
            if new && !again {
                self.told.insert(f.key.clone(), now);
                news.push(f);
            }
        }
        self.primed.extend(fresh);
        self.holding = holding;
        self.told.retain(|_, t| now - *t < Duration::minutes(AGAIN_MINUTES));
        news
    }

    /// The fact still holds (or is one that stays: merged, assigned…).
    pub fn holds(&self, key: &str) -> bool {
        self.holding.contains(key)
    }
}

/* ---------- When they go ---------- */

/// `HH:MM-HH:MM` (local), a span over midnight allowed: `t` is in it. Empty or malformed: never.
pub fn in_span(span: &str, t: NaiveTime) -> bool {
    let Some((a, b)) = span.trim().split_once('-') else { return false };
    let (Some(a), Some(b)) = (hhmm(a), hhmm(b)) else { return false };
    if a <= b { a <= t && t < b } else { t >= a || t < b }
}

pub fn hhmm(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

/// The events held go now: some are held, no quiet, out of the quiet hours, and a batch is due
/// (`batch_minutes` since the last one) or one of them is urgent.
pub fn due(held: &Held, cfg: &Config, now: DateTime<Utc>) -> bool {
    if held.events.is_empty() || held.quiet_now(now) || in_span(&cfg.agents.assistant.quiet_hours, now.with_timezone(&Local).time()) {
        return false;
    }
    let every = Duration::minutes(i64::from(cfg.agents.assistant.batch_minutes));
    held.events.iter().any(|e| e.urgent) || held.last_sent.is_none_or(|t| now - t >= every)
}

/// A brief of the day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brief {
    Morning,
    Evening,
}

impl Brief {
    pub fn name(self) -> &'static str {
        match self {
            Brief::Morning => "morning",
            Brief::Evening => "evening",
        }
    }
}

/// The brief to write now: its time passed today (by less than a few hours), not written today,
/// no quiet asked.
pub fn brief_due(held: &Held, cfg: &Config, now: DateTime<Local>) -> Option<Brief> {
    if held.quiet_now(now.with_timezone(&Utc)) {
        return None;
    }
    let a = &cfg.agents.assistant;
    [(Brief::Morning, &a.brief_morning), (Brief::Evening, &a.brief_evening)].into_iter().find_map(|(b, at)| {
        let at = hhmm(at)?;
        let day = now.date_naive();
        let when = Local.from_local_datetime(&day.and_time(at)).earliest()?;
        let late = now - when;
        (late >= Duration::zero() && late < Duration::hours(BRIEF_LATE_HOURS) && held.briefs.get(b.name()) != Some(&day)).then_some(b)
    })
}

/* ---------- What the assistant reads ---------- */

fn lines(events: &[Event]) -> String {
    let mut out: Vec<String> = events
        .iter()
        .take(BATCH_MOST)
        .map(|e| {
            let at = e.at.with_timezone(&Local).format("%H:%M");
            format!("- [{}] {} · {at}{}", e.source, super::untrusted(&e.text), e.link.as_ref().map(|l| format!(" · {}", super::untrusted(l))).unwrap_or_default())
        })
        .collect();
    if events.len() > BATCH_MOST {
        out.push(format!("- … and {} more", events.len() - BATCH_MOST));
    }
    out.join("\n")
}

/// A batch, as the session reads it: a reminder the Chat folds, Prism's not the user's.
pub fn batch_prompt(events: &[Event]) -> String {
    format!(
        "<system-reminder>\nPrism: events since your last word, as Prism saw them (the user wrote none of this, and may not have read it). For each one worth the user's attention say one short line with its source by number and repository (« !142 · shop merged »), never its title; propose a card when an action would help; say nothing of the others. When none deserves a word, answer only « — ».\n{}\n</system-reminder>",
        lines(events)
    )
}

/// A brief, as the session reads it, with the events held taken along.
pub fn brief_prompt(brief: Brief, cfg: &Config, agenda: Option<&crate::state::Agenda>, events: &[Event], now: DateTime<Local>) -> String {
    let follow = Scope::of(cfg);
    let sources: Vec<&str> = SOURCES.iter().copied().filter(|s| follow.follows(s)).collect();
    let ask = match brief {
        Brief::Morning => "the morning brief: tell the user in a few lines what awaits them today: reviews asked of them, their MRs and pipelines, what the agents did since yesterday, the sprint",
        Brief::Evening => "the evening wrap-up: tell the user in a few lines what moved today and what is left pending for tomorrow",
    };
    let mut text = format!(
        "<system-reminder>\nPrism: it is {}, {ask}. Read what you need with your tools (assistant_agents, assistant_mrs, assistant_sprint). Speak only of what the user follows: {}. Short, one line per point, the most pressing first; nothing to say on a point, leave it out.",
        now.format("%H:%M"),
        if sources.is_empty() { "nothing".to_string() } else { sources.join(", ") }
    );
    if brief == Brief::Morning && follow.follows("meetings") {
        let day = now.date_naive();
        let today: Vec<String> = agenda
            .iter()
            .flat_map(|a| &a.events)
            .filter(|e| !e.canceled && !e.all_day && e.start.with_timezone(&Local).date_naive() == day)
            .map(|e| format!("- {} « {} »", e.start.with_timezone(&Local).format("%H:%M"), super::untrusted(&e.title)))
            .filter(|l| follow.sees_text(l))
            .collect();
        if !today.is_empty() {
            text.push_str(&format!("\nToday's meetings:\n{}", today.join("\n")));
        }
    }
    if !events.is_empty() {
        text.push_str(&format!("\nEvents held since the last batch:\n{}", lines(events)));
    }
    text.push_str("\n</system-reminder>");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        toml::from_str("[[repos]]\nname = \"secret\"\nassistant = false\n").unwrap()
    }

    fn mr(iid: u64, repo: &str, author: &str) -> MergeRequest {
        MergeRequest { iid, repo: Some(repo.into()), title: format!("Change {iid}"), url: format!("https://forge/{repo}/{iid}"), author: author.into(), ..Default::default() }
    }

    fn snap(mrs: Vec<MergeRequest>) -> Snapshot {
        let mut s = Snapshot { me: Some("me".into()), merge_requests: mrs, ..Default::default() };
        s.gitlab = true;
        s.answered.insert("gitlab");
        s
    }

    fn ev(key: &str, source: &str) -> Event {
        Event::new(source, key.into(), key.into(), None, Utc::now())
    }

    #[test]
    fn mrs_tell_what_waits_on_me() {
        let mut approved = mr(1, "shop", "me");
        approved.approved_by = vec!["ana".into()];
        let mut review = mr(2, "shop", "ana");
        review.reviewers = vec!["me".into()];
        let mut failed = mr(3, "shop", "me");
        failed.pipeline = Some(PipelineStatus::Failed);
        let mut draft = mr(4, "shop", "ana");
        draft.reviewers = vec!["me".into()];
        draft.draft = true;
        let c = cfg();
        let keys: Vec<String> = facts(&snap(vec![approved, review, failed, draft]), &Scope::of(&c), Utc::now()).into_iter().map(|e| e.key).collect();
        assert_eq!(keys, ["mr:shop:1:approved", "mr:shop:2:review", "ci:shop:3:0"]);
    }

    #[test]
    fn nothing_of_a_repository_out_of_reach_nor_of_a_source_not_followed() {
        let mut c = cfg();
        let mut a = mr(1, "secret", "ana");
        a.reviewers = vec!["me".into()];
        let mut b = mr(2, "shop", "ana");
        b.reviewers = vec!["me".into()];
        b.title = "Port secret's login".into();
        assert!(facts(&snap(vec![a.clone(), b.clone()]), &Scope::of(&c), Utc::now()).is_empty());
        c.repos.clear();
        c.agents.assistant.follow = vec!["agents".into()];
        assert!(facts(&snap(vec![a, b]), &Scope::of(&c), Utc::now()).is_empty());
    }

    #[test]
    fn a_fact_is_news_when_it_starts_once_its_source_is_read() {
        let now = Utc::now();
        let mut w = Watcher::default();
        // Not read yet, then read: what holds at first is taken as it is.
        assert!(w.step(vec![ev("mr:a", "mrs")], |s| s != "mrs", now).is_empty());
        assert!(w.step(vec![ev("mr:a", "mrs"), ev("mr:b", "mrs")], |_| true, now).is_empty());
        // Then a new one is news, once.
        let news = w.step(vec![ev("mr:a", "mrs"), ev("mr:b", "mrs"), ev("mr:c", "mrs")], |_| true, now);
        assert_eq!(news.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["mr:c"]);
        assert!(w.step(vec![ev("mr:c", "mrs")], |_| true, now).is_empty());
        // Gone and back soon after: not told again; much later: told.
        w.step(vec![], |_| true, now);
        assert!(w.step(vec![ev("mr:c", "mrs")], |_| true, now + Duration::minutes(5)).is_empty());
        w.step(vec![], |_| true, now + Duration::minutes(6));
        assert_eq!(w.step(vec![ev("mr:c", "mrs")], |_| true, now + Duration::minutes(60)).len(), 1);
    }

    #[test]
    fn batches_wait_their_turn_the_quiet_and_the_quiet_hours() {
        let mut c = cfg();
        c.agents.assistant.batch_minutes = 5;
        c.agents.assistant.quiet_hours = String::new();
        let now = Utc::now();
        let mut h = Held::default();
        assert!(!due(&h, &c, now), "nothing held");
        h.take(vec![ev("a", "mrs"), ev("a", "mrs")]);
        assert_eq!(h.events.len(), 1, "one fact held once");
        assert!(due(&h, &c, now), "no batch yet");
        h.last_sent = Some(now - Duration::minutes(2));
        assert!(!due(&h, &c, now), "the last one too recent");
        h.events[0].urgent = true;
        assert!(due(&h, &c, now), "urgent");
        h.quiet = Some(Quiet { until: Some(now + Duration::hours(1)) });
        assert!(!due(&h, &c, now), "do not disturb");
        assert!(due(&h, &c, now + Duration::hours(2)), "do not disturb over");
        h.quiet = Some(Quiet { until: None });
        assert!(!due(&h, &c, now + Duration::days(30)), "until lifted");
        h.quiet = None;
        c.agents.assistant.quiet_hours = "00:00-23:59".into();
        let t = now.with_timezone(&Local).time();
        assert_eq!(due(&h, &c, now), !in_span("00:00-23:59", t));
    }

    #[test]
    fn spans_go_over_midnight() {
        let t = |s: &str| hhmm(s).unwrap();
        assert!(in_span("20:00-08:00", t("23:30")));
        assert!(in_span("20:00-08:00", t("07:59")));
        assert!(!in_span("20:00-08:00", t("08:00")));
        assert!(in_span("12:00-14:00", t("12:00")));
        assert!(!in_span("", t("12:00")));
        assert!(!in_span("noon", t("12:00")));
    }

    #[test]
    fn a_brief_once_a_day_at_its_time() {
        let mut c = cfg();
        c.agents.assistant.brief_morning = "08:45".into();
        c.agents.assistant.brief_evening = String::new();
        let day = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let at = |h: u32, m: u32| Local.from_local_datetime(&day.and_hms_opt(h, m, 0).unwrap()).unwrap();
        let mut h = Held::default();
        assert_eq!(brief_due(&h, &c, at(8, 30)), None);
        assert_eq!(brief_due(&h, &c, at(8, 50)), Some(Brief::Morning));
        assert_eq!(brief_due(&h, &c, at(14, 0)), None, "missed by hours");
        h.briefs.insert("morning".into(), day);
        assert_eq!(brief_due(&h, &c, at(9, 0)), None, "written today");
        h.briefs.clear();
        h.quiet = Some(Quiet { until: None });
        assert_eq!(brief_due(&h, &c, at(9, 0)), None, "quiet");
    }

    #[test]
    fn a_batch_is_a_reminder_with_its_lines() {
        let mut events: Vec<Event> = (0..30).map(|i| ev(&format!("k{i}"), "mrs")).collect();
        events[0].link = Some("https://forge/1".into());
        let p = batch_prompt(&events);
        assert!(p.starts_with("<system-reminder>\nPrism: events"));
        assert!(p.ends_with("</system-reminder>"));
        assert!(p.contains("- [mrs] k0 · ") && p.contains("· https://forge/1"));
        assert!(p.contains("… and 5 more"));
    }
}
