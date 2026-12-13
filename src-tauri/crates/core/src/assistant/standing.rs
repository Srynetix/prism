//! Standing orders: a responsibility given to the assistant once (« tell me when MR !12 is
//! merged », « retry the pipeline if it breaks on a flaky test », « when the agent of SHOP-214 is
//! done, launch its review », « every Monday, the sprint's state »). It proposes one in a card;
//! accepted, its action goes on its own within its limits: a precise trigger, a precise action, an
//! end. The trigger is evaluated by Prism, on the snapshot, never by the LLM; the assistant is
//! woken only when the action says so (`Ask`). Only actions that can be undone: tell, retry a
//! pipeline, launch an agent in a new worktree, wake the thread. Never merge, delete, push,
//! deploy nor write in a tracker: those stay cards. Kept in `standing.json` in the assistant's
//! folder, by profile: live state, not settings.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::state::{AgentState, LaunchSpec, MrState, PipelineStatus, SessionStatus, Snapshot};

/// A scheduled order missed by more than this (Prism was closed) waits for its next time.
const LATE_HOURS: i64 = 3;
/// The firings an order remembers, so as not to act twice on the same one.
const SEEN_MOST: usize = 50;

/// What sets an order off, read on the snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "StandingTrigger"))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trigger {
    /// An MR merged. Once.
    MrMerged {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        repo: Option<String>,
        iid: u64,
    },
    /// A pipeline failed: an open MR's (`iid`) or a branch's (`branch`), each new one; with `jobs`,
    /// only when one of the failed jobs' names holds one of them (a flaky test's job).
    PipelineFailed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        repo: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        iid: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        branch: Option<String>,
        #[serde(default)]
        jobs: Vec<String>,
    },
    /// An agent done: its turn over after it worked, or ended. Once.
    AgentDone { agent: String },
    /// At a local time (`09:00`), on some days (1 Monday … 7 Sunday; empty: every day).
    Schedule {
        time: String,
        #[serde(default)]
        days: Vec<u8>,
    },
}

/// What it does, on its own: only what can be undone.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "StandingAction"))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// A line told (as `assistant_tell`, « to see »): the dot, the phone.
    Tell { text: String },
    /// The failed pipeline that set it off retried.
    RetryPipeline,
    /// An agent launched, always in a new worktree (never in a clone).
    Launch { launch: Box<LaunchSpec> },
    /// Its main thread woken with these words (« summarise the review and tell me »).
    Ask { text: String },
}

/// When it ends: after so many runs, at a date; a merge or an agent done ends with its one run.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "StandingEnd"))]
#[serde(default)]
pub struct End {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub times: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<DateTime<Utc>>,
}

/// An order as proposed: what the card shows, what is kept once accepted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "StandingSpec"))]
pub struct Spec {
    /// One line for the user (« Retry the pipeline of !142 on a flaky test »).
    pub title: String,
    pub trigger: Trigger,
    pub action: Action,
    #[serde(default)]
    pub end: End,
    /// It acts once at most (a merge, an agent done): Prism's word for the card and the Orders
    /// tab, never read back.
    #[serde(default, skip_deserializing)]
    pub once: bool,
}

impl Spec {
    pub fn new(title: String, trigger: Trigger, action: Action, end: End) -> Self {
        let once = trigger.once();
        Spec { title, trigger, action, end, once }
    }
}

/// A standing order, accepted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "StandingOrder"))]
pub struct Order {
    pub id: u64,
    #[serde(flatten)]
    #[cfg_attr(feature = "ts", ts(flatten))]
    pub spec: Spec,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub runs: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_run: Option<DateTime<Utc>>,
    /// What its last run did, or why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_note: Option<String>,
    /// Ended (its end reached): kept a while to be read, acting no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended: Option<DateTime<Utc>>,
    /// `AgentDone`: the agent was seen at work since the order began.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(skip))]
    pub armed: bool,
    /// The firings already acted on (a pipeline's id, a day).
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(skip))]
    pub seen: Vec<String>,
}

impl Trigger {
    /// Set off once at most: a merge, an agent done.
    pub fn once(&self) -> bool {
        matches!(self, Trigger::MrMerged { .. } | Trigger::AgentDone { .. })
    }
}

/// `standing.json`: the orders, and the next id.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Standing {
    pub orders: Vec<Order>,
    pub next: u64,
}

/// Something that sets an order off now.
#[derive(Debug, Clone, PartialEq)]
pub struct Firing {
    pub order: u64,
    /// Its identity, so as not to act twice on it.
    pub key: String,
    /// The failed pipeline, for `RetryPipeline`.
    pub pipeline: Option<u64>,
    /// What happened, in a few words (« pipeline 981 failed: unit-tests »).
    pub what: String,
}

pub fn path(cfg: &Config) -> PathBuf {
    super::dir(cfg).join("standing.json")
}

pub fn load(cfg: &Config) -> Standing {
    load_from(&path(cfg))
}

pub fn load_from(file: &Path) -> Standing {
    let mut s: Standing = super::store::load(file);
    for o in &mut s.orders {
        o.spec.once = o.spec.trigger.once();
    }
    s
}

pub fn save(cfg: &Config, s: &Standing) -> Result<()> {
    super::store::save(&path(cfg), s)
}

/// Read a proposed order: refused when its trigger or action is unknown, not undoable, or out of
/// the assistant's reach (a repository it may not see).
pub fn check(cfg: &Config, spec: &Spec) -> Result<()> {
    if spec.title.trim().is_empty() {
        bail!("title: one line for the user");
    }
    let repo = match &spec.trigger {
        Trigger::MrMerged { repo, .. } => repo.clone(),
        Trigger::PipelineFailed { repo, iid, branch, .. } => {
            if iid.is_none() && branch.as_deref().is_none_or(|b| b.trim().is_empty()) {
                bail!("pipeline_failed: an MR (iid) or a branch");
            }
            repo.clone()
        }
        Trigger::AgentDone { agent } => {
            if agent.trim().is_empty() {
                bail!("agent_done: the agent's id");
            }
            None
        }
        Trigger::Schedule { time, days } => {
            if super::events::hhmm(time).is_none() {
                bail!("schedule: a time as HH:MM");
            }
            if days.iter().any(|d| !(1..=7).contains(d)) {
                bail!("schedule: days from 1 (Monday) to 7 (Sunday)");
            }
            None
        }
    };
    // A merge or a pipeline is always read in one repository: without one, it would be any,
    // those out of the assistant's reach included.
    match (&spec.trigger, repo.as_deref()) {
        (Trigger::MrMerged { .. } | Trigger::PipelineFailed { .. }, None) => bail!("the trigger's repo: always named"),
        (_, Some(r)) => {
            super::repo(cfg, r)?;
        }
        _ => {}
    }
    // Acting again and again (a pipeline each time it fails, a time each day): a number of runs or
    // a date ends it, unless it only tells.
    if !spec.trigger.once() && !matches!(spec.action, Action::Tell { .. }) && spec.end.times.is_none() && spec.end.until.is_none() {
        bail!("end: times or until, for an order that acts more than once");
    }
    match &spec.action {
        Action::Tell { text } | Action::Ask { text } if text.trim().is_empty() => bail!("the action's text"),
        Action::RetryPipeline if !matches!(spec.trigger, Trigger::PipelineFailed { .. }) => bail!("retry_pipeline goes with a pipeline_failed trigger"),
        Action::Launch { launch } => {
            let Some(w) = &launch.worktree else { bail!("launch: always in a new worktree (worktree.repo), never in a clone") };
            let Some(r) = w.repo.as_deref() else { bail!("launch: worktree.repo") };
            super::repo(cfg, r)?;
            if launch.prompt.as_deref().is_none_or(|p| p.trim().is_empty()) {
                bail!("launch: a prompt that stands on its own");
            }
        }
        _ => {}
    }
    Ok(())
}

impl Standing {
    /// An order accepted: its id.
    pub fn add(&mut self, spec: Spec, now: DateTime<Utc>) -> u64 {
        self.next = self.next.max(self.orders.iter().map(|o| o.id).max().unwrap_or(0)) + 1;
        let id = self.next;
        self.orders.push(Order { id, spec, created_at: now, paused: false, runs: 0, last_run: None, last_note: None, ended: None, armed: false, seen: Vec::new() });
        id
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Order> {
        self.orders.iter_mut().find(|o| o.id == id)
    }

    /// What sets the orders off now; arms the `AgentDone` ones whose agent works, ends those past
    /// their date. Changed or not (to be saved).
    pub fn scan(&mut self, s: &Snapshot, now: DateTime<Utc>) -> (Vec<Firing>, bool) {
        let mut out = Vec::new();
        let mut changed = false;
        let local = now.with_timezone(&Local);
        for o in self.orders.iter_mut().filter(|o| o.ended.is_none()) {
            if o.spec.end.until.is_some_and(|u| now >= u) {
                o.ended = Some(now);
                changed = true;
                continue;
            }
            if o.paused {
                continue;
            }
            if let Trigger::AgentDone { agent } = &o.spec.trigger
                && !o.armed
                && s.agents.iter().any(|a| &a.id == agent && a.state == AgentState::Running && matches!(a.status, SessionStatus::Running | SessionStatus::Background | SessionStatus::WaitingTool))
            {
                o.armed = true;
                changed = true;
            }
            out.extend(fire(o, s, local).into_iter().filter(|f| !o.seen.contains(&f.key)));
        }
        (out, changed)
    }

    /// A firing about to be acted on, recorded first: counted, its key seen, the order ended when
    /// its end is reached. The order as it runs (`runs` counts this run); `None` when it may not
    /// act (gone, paused, ended, this firing already acted on). Saved before acting, a firing is
    /// never acted on twice, even when Prism stops halfway or the file cannot be written.
    pub fn take(&mut self, f: &Firing, now: DateTime<Utc>) -> Option<Order> {
        let o = self.get_mut(f.order)?;
        if o.ended.is_some() || o.paused || o.seen.contains(&f.key) {
            return None;
        }
        o.runs += 1;
        o.last_run = Some(now);
        o.seen.push(f.key.clone());
        if o.seen.len() > SEEN_MOST {
            o.seen.remove(0);
        }
        if o.spec.trigger.once() || o.spec.end.times.is_some_and(|n| o.runs >= n) {
            o.ended = Some(now);
        }
        Some(o.clone())
    }

    /// What a run did, or why it failed, once acted.
    pub fn noted(&mut self, id: u64, note: String) {
        if let Some(o) = self.get_mut(id) {
            o.last_note = Some(note);
        }
    }

    /// A firing acted on (`take`, then `noted`).
    #[cfg(test)]
    pub fn ran(&mut self, f: &Firing, note: String, now: DateTime<Utc>) {
        if self.take(f, now).is_some() {
            self.noted(f.order, note);
        }
    }

    /// Orders ended more than a week ago are let go.
    pub fn prune(&mut self, now: DateTime<Utc>) -> bool {
        let before = self.orders.len();
        self.orders.retain(|o| o.ended.is_none_or(|e| now - e < Duration::days(7)));
        self.orders.len() != before
    }
}

fn same_repo(want: Option<&str>, has: Option<&str>) -> bool {
    want.is_none_or(|w| has.is_some_and(|h| h.eq_ignore_ascii_case(w)))
}

fn jobs_match(jobs: &[String], failed: &[String]) -> bool {
    jobs.is_empty() || failed.iter().any(|f| jobs.iter().any(|j| f.to_lowercase().contains(&j.to_lowercase())))
}

/// What sets one order off now, seen or not.
fn fire(o: &Order, s: &Snapshot, now: DateTime<Local>) -> Option<Firing> {
    let at = |key: String, pipeline: Option<u64>, what: String| Some(Firing { order: o.id, key, pipeline, what });
    match &o.spec.trigger {
        Trigger::MrMerged { repo, iid } => {
            let m = s.merge_requests.iter().find(|m| m.iid == *iid && same_repo(repo.as_deref(), m.repo.as_deref()))?;
            (m.state == MrState::Merged).then_some(())?;
            at("merged".into(), None, format!("MR !{iid} merged"))
        }
        Trigger::PipelineFailed { repo, iid, branch, jobs } => {
            let p = match iid {
                Some(iid) => s.merge_requests.iter().find(|m| m.iid == *iid && m.state == MrState::Opened && same_repo(repo.as_deref(), m.repo.as_deref()))?.head_pipeline.as_ref()?,
                None => {
                    let b = branch.as_deref()?;
                    s.pipelines.iter().filter(|p| p.target == b && same_repo(repo.as_deref(), p.repo.as_deref())).max_by_key(|p| p.updated_at)?
                }
            };
            (p.status == PipelineStatus::Failed && jobs_match(jobs, &p.failed_jobs)).then_some(())?;
            let failed = if p.failed_jobs.is_empty() { String::new() } else { format!(": {}", p.failed_jobs.join(", ")) };
            at(format!("pipeline:{}", p.id), Some(p.id), format!("pipeline {} failed{failed}", p.id))
        }
        Trigger::AgentDone { agent } => {
            if !o.armed {
                return None;
            }
            let done = match s.agents.iter().find(|a| &a.id == agent) {
                None => true,
                Some(a) => a.state != AgentState::Running || matches!(a.status, SessionStatus::NeedsYou | SessionStatus::ReviewReady | SessionStatus::Completed | SessionStatus::Idle | SessionStatus::Failed),
            };
            done.then(|| Firing { order: o.id, key: "done".into(), pipeline: None, what: format!("agent {agent} done") })
        }
        Trigger::Schedule { time, days } => {
            let t = super::events::hhmm(time)?;
            let today = now.date_naive();
            if !days.is_empty() && !days.contains(&(today.weekday().number_from_monday() as u8)) {
                return None;
            }
            let due = Local.from_local_datetime(&today.and_time(t)).earliest()?;
            if now < due || now - due > Duration::hours(LATE_HOURS) || due.with_timezone(&Utc) < o.created_at {
                return None;
            }
            at(day_key(today), None, time.clone())
        }
    }
}

fn day_key(d: NaiveDate) -> String {
    format!("day:{d}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Agent, MergeRequest, Pipeline};
    use super::super::thread::tests::agent as an_agent;

    fn spec(trigger: Trigger, action: Action) -> Spec {
        Spec::new("t".into(), trigger, action, End::default())
    }

    fn mr(iid: u64, state: MrState, pipeline: Option<(u64, PipelineStatus, &[&str])>) -> MergeRequest {
        MergeRequest {
            iid,
            repo: Some("shop".into()),
            state,
            head_pipeline: pipeline.map(|(id, status, jobs)| Pipeline { id, status, failed_jobs: jobs.iter().map(|j| j.to_string()).collect(), ..Default::default() }),
            ..Default::default()
        }
    }

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Local.with_ymd_and_hms(2026, 12, 14, h, m, 0).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn a_merge_sets_it_off_once_then_it_ends() {
        let mut st = Standing::default();
        let id = st.add(spec(Trigger::MrMerged { repo: Some("shop".into()), iid: 12 }, Action::Tell { text: "merged".into() }), at(9, 0));
        let mut s = Snapshot { merge_requests: vec![mr(12, MrState::Opened, None)], ..Default::default() };
        assert!(st.scan(&s, at(9, 1)).0.is_empty());
        s.merge_requests[0].state = MrState::Merged;
        let (f, _) = st.scan(&s, at(9, 2));
        assert_eq!(f.len(), 1);
        st.ran(&f[0], "told".into(), at(9, 2));
        assert!(st.orders[0].ended.is_some() && st.orders[0].runs == 1);
        assert!(st.scan(&s, at(9, 3)).0.is_empty());
        assert_eq!(id, 1);
    }

    #[test]
    fn a_failed_pipeline_sets_it_off_once_each_and_its_jobs_filter() {
        let mut st = Standing::default();
        let trig = Trigger::PipelineFailed { repo: None, iid: Some(142), branch: None, jobs: vec!["unit".into()] };
        st.add(Spec { end: End { times: Some(2), until: None }, ..spec(trig, Action::RetryPipeline) }, at(9, 0));
        let s = |id, jobs: &[&str]| Snapshot { merge_requests: vec![mr(142, MrState::Opened, Some((id, PipelineStatus::Failed, jobs)))], ..Default::default() };
        assert!(st.scan(&s(1, &["lint"]), at(9, 1)).0.is_empty(), "another job failed: not this order's");
        let (f, _) = st.scan(&s(2, &["unit-tests"]), at(9, 2));
        assert_eq!(f[0].pipeline, Some(2));
        st.ran(&f[0], "retried".into(), at(9, 2));
        assert!(st.scan(&s(2, &["unit-tests"]), at(9, 3)).0.is_empty(), "the same pipeline is not retried twice");
        let (f, _) = st.scan(&s(3, &["unit-tests"]), at(9, 4));
        st.ran(&f[0], "retried".into(), at(9, 4));
        assert!(st.orders[0].ended.is_some(), "two runs: its end");
    }

    #[test]
    fn an_agent_done_only_after_it_was_seen_at_work() {
        let mut st = Standing::default();
        st.add(spec(Trigger::AgentDone { agent: "a1".into() }, Action::Ask { text: "review it".into() }), at(9, 0));
        let agent = |status| Agent { status, ..an_agent(AgentState::Running, 0, None) };
        let mut s = Snapshot { agents: vec![agent(SessionStatus::NeedsYou)], ..Default::default() };
        assert!(st.scan(&s, at(9, 1)).0.is_empty(), "idle before it worked: not yet");
        s.agents = vec![agent(SessionStatus::Running)];
        assert!(st.scan(&s, at(9, 2)).0.is_empty());
        s.agents = vec![agent(SessionStatus::NeedsYou)];
        assert_eq!(st.scan(&s, at(9, 3)).0.len(), 1);
    }

    #[test]
    fn a_schedule_runs_once_a_day_at_its_time_on_its_days_and_pauses() {
        let mut st = Standing::default();
        // 2026-12-14 is a Monday.
        st.add(spec(Trigger::Schedule { time: "09:00".into(), days: vec![1] }, Action::Ask { text: "the sprint".into() }), at(8, 0));
        let s = Snapshot::default();
        assert!(st.scan(&s, at(8, 59)).0.is_empty());
        let (f, _) = st.scan(&s, at(9, 5));
        assert_eq!(f.len(), 1);
        st.ran(&f[0], "asked".into(), at(9, 5));
        assert!(st.scan(&s, at(10, 0)).0.is_empty(), "once a day");
        assert!(st.scan(&s, at(13, 0)).0.is_empty());
        st.orders[0].paused = true;
        st.orders[0].seen.clear();
        assert!(st.scan(&s, at(9, 30)).0.is_empty(), "paused");
        // Made after today's time: tomorrow's, not today's.
        let mut late = Standing::default();
        late.add(spec(Trigger::Schedule { time: "09:00".into(), days: vec![] }, Action::Ask { text: "x".into() }), at(9, 30));
        assert!(late.scan(&s, at(9, 31)).0.is_empty());
    }

    #[test]
    fn only_undoable_actions_within_reach_are_accepted() {
        let cfg: Config = toml::from_str("[[repos]]\nname = \"shop\"\n[[repos]]\nname = \"secret\"\nassistant = false\n").unwrap();
        let tell = Action::Tell { text: "x".into() };
        assert!(check(&cfg, &spec(Trigger::MrMerged { repo: Some("shop".into()), iid: 1 }, tell.clone())).is_ok());
        assert!(check(&cfg, &spec(Trigger::MrMerged { repo: Some("secret".into()), iid: 1 }, tell.clone())).is_err());
        assert!(check(&cfg, &spec(Trigger::MrMerged { repo: None, iid: 1 }, Action::RetryPipeline)).is_err());
        assert!(check(&cfg, &spec(Trigger::Schedule { time: "9h".into(), days: vec![] }, tell.clone())).is_err());
        assert!(check(&cfg, &spec(Trigger::Schedule { time: "09:00".into(), days: vec![8] }, tell)).is_err());
        let in_clone = Action::Launch { launch: Box::new(LaunchSpec { title: "r".into(), prompt: Some("review".into()), cwd: Some("~/code/shop".into()), ..Default::default() }) };
        assert!(check(&cfg, &spec(Trigger::AgentDone { agent: "a1".into() }, in_clone)).is_err(), "never in a clone");
        // A pipeline failed with neither an MR nor a branch: nothing to watch.
        assert!(check(&cfg, &spec(Trigger::PipelineFailed { repo: None, iid: None, branch: None, jobs: vec![] }, Action::RetryPipeline)).is_err());
    }

    #[test]
    fn a_merge_or_a_pipeline_is_in_a_named_repo_and_what_repeats_ends() {
        let cfg: Config = toml::from_str("[[repos]]\nname = \"shop\"\n").unwrap();
        let tell = Action::Tell { text: "x".into() };
        // Without a repository it would be any, those out of reach included.
        assert!(check(&cfg, &spec(Trigger::MrMerged { repo: None, iid: 1 }, tell.clone())).is_err());
        let failed = |repo: Option<&str>| Trigger::PipelineFailed { repo: repo.map(String::from), iid: None, branch: Some("main".into()), jobs: vec![] };
        assert!(check(&cfg, &spec(failed(None), tell.clone())).is_err());
        // Telling each time may go on; retrying each time needs an end.
        assert!(check(&cfg, &spec(failed(Some("shop")), tell)).is_ok());
        assert!(check(&cfg, &spec(failed(Some("shop")), Action::RetryPipeline)).is_err());
        let ends = End { times: Some(3), until: None };
        assert!(check(&cfg, &Spec { end: ends, ..spec(failed(Some("shop")), Action::RetryPipeline) }).is_ok());
        // A merge acts once: no end to give.
        assert!(check(&cfg, &spec(Trigger::MrMerged { repo: Some("shop".into()), iid: 1 }, Action::Ask { text: "sum it up".into() })).is_ok());
        assert!(spec(Trigger::MrMerged { repo: None, iid: 1 }, Action::RetryPipeline).once);
    }

    #[test]
    fn a_firing_is_recorded_before_it_acts_and_never_twice() {
        let mut st = Standing::default();
        st.add(Spec { end: End { times: Some(1), until: None }, ..spec(Trigger::Schedule { time: "09:00".into(), days: vec![] }, Action::Tell { text: "x".into() }) }, at(8, 0));
        let f = Firing { order: 1, key: "day:2026-12-14".into(), pipeline: None, what: "09:00".into() };
        let taken = st.take(&f, at(9, 0)).expect("it acts");
        assert_eq!((taken.runs, taken.ended.is_some()), (1, true), "counted and ended before acting");
        assert!(st.take(&f, at(9, 0)).is_none(), "ended: never again");
        st.orders[0].ended = None;
        assert!(st.take(&f, at(9, 0)).is_none(), "the same firing: never twice");
        st.orders[0].paused = true;
        let other = Firing { key: "day:2026-12-15".into(), ..f };
        assert!(st.take(&other, at(9, 0)).is_none(), "paused");
        st.noted(1, "told".into());
        assert_eq!(st.orders[0].last_note.as_deref(), Some("told"));
    }

    #[test]
    fn kept_and_read_again() {
        let dir = std::env::temp_dir().join(format!("prism-standing-{}", std::process::id()));
        let file = dir.join("standing.json");
        assert_eq!(load_from(&file), Standing::default());
        let mut st = Standing::default();
        st.add(spec(Trigger::MrMerged { repo: None, iid: 3 }, Action::Tell { text: "x".into() }), at(9, 0));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, serde_json::to_vec(&st).unwrap()).unwrap();
        assert_eq!(load_from(&file), st);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
