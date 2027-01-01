//! Agents: coding agent sessions (Claude Code, Command Code, OpenCode, Codex or Antigravity CLI, see `provider`) that Prism launches itself.
//! Each runs in a session of Prism's tmux server, which keeps it alive without Prism; the
//! Agents view attaches to it through a pseudo-terminal to display it.

pub mod activity;
pub mod antigravity;
pub mod asides;
mod attach;
pub mod branches;
pub mod breakdown;
pub mod chain;
mod chains;
pub mod conversation;
mod continued;
mod costs;
pub mod draft;
pub mod explore;
mod failures;
pub mod files;
mod gate;
mod guard;
pub mod hook;
mod input;
mod desktop;
mod left;
mod lifecycle;
pub mod live;
mod meta;
mod pty;
mod places;
pub mod plan;
pub mod question;
mod quick;
mod reading;
mod routines;
mod suggestion;
pub mod session_source;
pub mod switch;

mod registry;
mod pod_shells;
mod shells;
pub mod slash;
mod status;
pub mod tasks;
pub mod trust;
mod term;
pub mod vcs;
mod windows;
mod workspace;
pub mod web_import;
pub use prism_collectors::notion;
/// The core's side of the agents: their providers, their context and plan use.
pub use prism_core::agents::{compaction, context, provider, usage};
pub mod tmux;
/// Prefix of the agents' tmux sessions.
pub use tmux::PREFIX as SESSION_PREFIX;
/// Key prefix of an agent's shells, in the terminal commands (`shell:<agent>:<n>`).
pub use tmux::SHELL;
pub mod worktree;

use prism_base::{git, i18n::tr, platform, tr};
use prism_core::{config, forge, profile, state, ticket};
use prism_collectors as collectors;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use anyhow::{bail, ensure, Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

use crate::{
    config::{AgentsConfig, WorktreeRepo},
    state::{Agent, AgentState, ClaudeSession, Hub, SessionOrigin, SessionStatus},
};
use provider::Provider;
pub use chains::{defines_task, takes_prompt, Notice, Sent};
pub use lifecycle::{AtWork, LaunchPreview};
pub use pod_shells::PodRef;
pub use pty::Attachment;
use registry::{Record, Registry};
use status::Fold;
use tmux::{Pane, Tmux};

const SOURCE: &str = "agents";
const POLL: Duration = Duration::from_secs(2);
/// A transcript not found (no hook named it yet) is looked for again this often.
const SEARCH_AGAIN: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct Agents {
    inner: Arc<Inner>,
}

/// What the Agents view asks for when launching an agent.
#[derive(Debug, Deserialize)]
pub struct Launch {
    pub title: String,
    /// Folder to launch the agent in, any one (`~/…` allowed); ignored with a new worktree.
    #[serde(default, deserialize_with = "home_path")]
    pub cwd: Option<PathBuf>,
    pub prompt: Option<String>,
    pub worktree: Option<NewWorktree>,
    /// `acceptEdits`, `plan`…; absent, the mode from the CLI's settings.
    pub permission_mode: Option<String>,
    /// One of the `[[agents.kinds]]`; absent, the one its prompt's command names, if any.
    pub category: Option<String>,
    /// Its first tags (free, several).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Its CLI, picked in the launcher; absent, its repository's (`[[repos]] agent`), failing that
    /// `[agents] provider`.
    #[serde(default)]
    pub provider: Option<Provider>,
    /// Its CLI's account (`[[agents.accounts]]`, its name), picked in the launcher; absent, the
    /// CLI's default account, failing that its usual folder.
    #[serde(default)]
    pub account: Option<String>,
    /// Its model, picked in the launcher, kept on resume; absent, its CLI's (`[agents.<cli>] model`).
    #[serde(default)]
    pub model: Option<String>,
    /// Its reasoning effort, picked in the launcher, kept on resume; absent, its CLI's (`[agents.<cli>] effort`).
    #[serde(default)]
    pub effort: Option<String>,
    /// Its "Then" steps (`chains`), kept with the launch.
    #[serde(default)]
    pub then: Vec<state::LaunchStep>,
    /// The action that opened the launcher, kept with the launch.
    #[serde(default)]
    pub from: Option<String>,
    /// Prism's MCP server and skill given to it whatever `[agents] prism_mcp` says ("Configure Prism").
    #[serde(default)]
    pub prism_mcp: bool,
    /// A conversation of Prism's assistant: its folder, its tools, its memory.
    #[serde(default)]
    pub assistant: bool,
    /// Outside any project: Prism makes it a folder of its own (`scratch_folder`).
    #[serde(default)]
    pub scratch: bool,
    /// In a folder (`cwd`), the branch to switch it to before the agent starts; absent, its own.
    #[serde(default)]
    pub branch: Option<String>,
}

impl From<state::LaunchSpec> for Launch {
    fn from(s: state::LaunchSpec) -> Self {
        Launch {
            title: s.title,
            cwd: s.cwd.map(PathBuf::from),
            prompt: s.prompt,
            worktree: s.worktree.map(|w| NewWorktree { repo: w.repo, name: w.name, branch: w.branch, base: w.base, also: w.also }),
            permission_mode: s.permission_mode,
            category: s.category,
            tags: s.tags,
            provider: s.provider,
            account: s.account,
            model: s.model,
            effort: s.effort,
            then: s.then,
            from: s.from,
            prism_mcp: s.prism_mcp,
            assistant: s.assistant,
            scratch: s.scratch,
            branch: s.branch,
        }
    }
}

/// A folder as the launcher gives it: `~/…` under the home folder.
fn home_path<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<PathBuf>, D::Error> {
    Ok(Option::<PathBuf>::deserialize(d)?.map(|p| config::expand_home(&p)))
}

impl Launch {
    /// The launch as asked, kept on the agent.
    pub(crate) fn spec(&self) -> state::LaunchSpec {
        let some = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        state::LaunchSpec {
            title: self.title.trim().to_string(),
            cwd: if self.worktree.is_some() { None } else { self.cwd.as_ref().map(|p| p.display().to_string()) },
            prompt: some(&self.prompt),
            worktree: self.worktree.as_ref().map(|w| state::WorktreeRequest { repo: w.repo.clone(), name: w.name.clone(), branch: w.branch.clone(), base: w.base.clone(), also: w.also.clone() }),
            permission_mode: some(&self.permission_mode),
            category: some(&self.category),
            tags: clean_tags(self.tags.clone()),
            provider: self.provider,
            account: some(&self.account),
            model: some(&self.model),
            effort: some(&self.effort),
            then: self.then.clone(),
            from: some(&self.from),
            prism_mcp: self.prism_mcp,
            assistant: self.assistant,
            scratch: self.scratch,
            branch: if self.worktree.is_some() || self.scratch { None } else { some(&self.branch) },
        }
    }
}

/// A new worktree for the agent, next to its repository.
#[derive(Debug, Deserialize)]
pub struct NewWorktree {
    /// Its repository (`[[repos]] name`); absent, the first one with worktrees (the primary one).
    #[serde(default)]
    pub repo: Option<String>,
    /// Folder name; failing that, derived from the title.
    pub name: Option<String>,
    /// Existing branch to check out (an MR's); failing that, `<prefix><name>` from the base.
    pub branch: Option<String>,
    /// Branch on `origin` the new one starts from, picked in the launcher; absent, the repository's
    /// base (`[[repos]] base_branch`, `auto`: the latest release).
    #[serde(default)]
    pub base: Option<String>,
    /// Other repositories given a worktree of the same name and branch, the agent working in all
    /// of them (`--add-dir`): Claude Code, Codex and Antigravity CLI only.
    #[serde(default)]
    pub also: Vec<String>,
}

/// Failures of the same command in a row that make an agent "going in circles".
const LOOPING: u32 = 3;

struct Inner {
    tmux: Tmux,
    /// Agents' working folder: tmux config, hooks settings, logs, intents.
    work: PathBuf,
    /// The repositories where agents create their worktrees, the primary one first; re-read on
    /// each change of the config (`set_repos`).
    worktrees: Mutex<Vec<WorktreeRepo>>,
    /// The clones whose agents run a CLI of their own (`[[repos]] agent`), rather than `[agents] provider`.
    repo_agents: Mutex<Vec<(PathBuf, Provider)>>,
    /// `[agents]`, re-read on every Settings save.
    settings: Mutex<AgentsConfig>,
    /// Hook logs, one per session (`<id>.jsonl`), written by each CLI's wiring
    /// (`Provider::wiring_file`, in `work`).
    events: PathBuf,
    folds: Mutex<HashMap<String, Fold>>,
    /// What each Claude Code agent's transcripts consumed, read as they grow.
    usages: Mutex<HashMap<String, usage::UsageFold>>,
    /// What every agent cost, closed ones too (`agent-costs.json`).
    costs: Mutex<costs::Book>,
    /// Held by a refresh from copying the folds to putting them back: a change made to a fold
    /// meanwhile would be overwritten.
    refreshing: tokio::sync::Mutex<()>,
    registry: Mutex<Registry>,
    attachments: Mutex<HashMap<String, Attachment>>,
    /// What each agent's CLI asks on its screen before it starts (`gate.rs`), as last read.
    gates: Mutex<HashMap<String, crate::state::AgentGate>>,
    /// The agents outside any project whose folder's trust is answered for them (`gate.rs`), while
    /// the question is on their screen.
    trusting: Mutex<HashMap<String, gate::AutoTrust>>,
    /// Held by a launch from switching its folder's branch until its record is written: a second
    /// one in that repository sees the first running.
    switching: tokio::sync::Mutex<()>,
    /// When each agent's CLI was last resumed or restarted: its screen read for a gate until a
    /// hook comes after (its saved status, Running or a permission, says nothing of it).
    relaunched: Mutex<HashMap<String, chrono::DateTime<Utc>>>,
    /// The prompts Claude Code suggested to each agent, its earlier ones still offered.
    suggested: Mutex<suggestion::History>,
    next_token: AtomicU64,
    /// What the assistant's keys are made from (`assistant_key`): kept in `work`, read by no one else.
    secret: Vec<u8>,
    hub: Hub,
    /// Wakes the state loop right away after a launch or a close.
    changed: Notify,
    command_code_window: Mutex<WindowCache>,
    opencode_windows: Mutex<OpenCodeWindows>,
    /// The chains and the inbox (`chains`).
    book: Mutex<chains::Book>,
    /// The resumes planned for agents stopped by an API error (`failures`).
    resumes: Mutex<failures::Book>,
    /// Wakes the chains' loop: a prompt queued, a queued one sent.
    chains_wake: Notify,
    /// The routines: their times, their runs, their trust (`routines`).
    routines: Mutex<routines::Book>,
    /// Wakes the routines' loop: the config changed.
    routines_wake: Notify,
    /// The routines' loop runs (not in the demo, whose snapshot shows sample ones).
    routines_live: std::sync::atomic::AtomicBool,
    /// What the agents flagged in passing (`asides`).
    asides: Mutex<asides::Book>,
    /// The CLIs whose screen Prism reads for what their hooks do not say, and what they keep of
    /// each agent (`status::CliWatch`).
    watchers: Mutex<Vec<Box<dyn status::CliWatch>>>,
}

/// The windows of OpenCode's models (its catalog), and when it was last read.
#[derive(Default)]
struct OpenCodeWindows {
    known: HashMap<String, u64>,
    read: Option<std::time::Instant>,
}

/// Command Code's default model and its window (`cmd status --json`), and when it was last asked.
#[derive(Default)]
struct WindowCache {
    known: Option<(String, u64)>,
    asked: Option<std::time::Instant>,
}

impl Agents {
    /// `dir`: the app's data folder (registry and tmux config); `worktrees`: the config section
    /// of the same name, absent if it does not load; `repo_agents`: the clones with a CLI of their own.
    pub fn new(dir: PathBuf, hub: Hub, worktrees: Vec<WorktreeRepo>, repo_agents: Vec<(PathBuf, Provider)>) -> Result<Self> {
        let tmux = Tmux::new(&dir.join("agents"))?;
        Self::with_tmux(dir, hub, worktrees, repo_agents, tmux)
    }

    /// `new`, on a given tmux (the tests' in memory).
    fn with_tmux(dir: PathBuf, hub: Hub, worktrees: Vec<WorktreeRepo>, repo_agents: Vec<(PathBuf, Provider)>, tmux: Tmux) -> Result<Self> {
        let work = dir.join("agents");
        let registry = Registry::load(dir.join("agents.json"));
        let book = costs::Book::new(costs::load(&dir.join("agent-costs.json")));
        let events = work.join("events");
        let secret = secret(&work.join("assistant.key"));
        // What nothing will come for: a month's attachments, and the notes of commands whose
        // end never arrived (an agent interrupted, Prism closed) — worktree paths, kept a day.
        attach::prune(&work.join("attach"));
        hook::prune_watch(&work.join("watch"));
        // One CLI's wiring not written leaves the others working: its agents only lack Prism's hooks.
        // Files of the data folder only: Antigravity CLI's plugin, in your home, waits for its first agent.
        for provider in Provider::ALL {
            if let Err(e) = write_wiring(&work, provider, false) {
                tracing::warn!("agents: {} wiring not written: {e:#}", provider.program());
            }
        }
        let agents = Self {
            inner: Arc::new(Inner {
                tmux,
                work,
                worktrees: Mutex::new(worktrees),
                repo_agents: Mutex::new(repo_agents),
                settings: Mutex::default(),
                events,
                folds: Mutex::default(),
                usages: Mutex::default(),
                costs: Mutex::new(book),
                refreshing: tokio::sync::Mutex::default(),
                registry: Mutex::new(registry),
                attachments: Mutex::default(),
                gates: Mutex::default(),
                trusting: Mutex::default(),
                switching: tokio::sync::Mutex::default(),
                relaunched: Mutex::default(),
                suggested: Mutex::default(),
                next_token: AtomicU64::new(1),
                secret,
                hub,
                changed: Notify::new(),
                command_code_window: Mutex::default(),
                opencode_windows: Mutex::default(),
                book: Mutex::new(chains::Book::load(&dir)),
                resumes: Mutex::new(failures::Book::load(&dir)),
                chains_wake: Notify::new(),
                routines: Mutex::new(routines::Book::load(&dir)),
                routines_wake: Notify::new(),
                routines_live: std::sync::atomic::AtomicBool::new(false),
                asides: Mutex::new(asides::Book::load(&dir)),
                watchers: Mutex::new(status::cli_watchers()),
            }),
        };
        agents.publish_left();
        Ok(agents)
    }

    /// Applies `[agents]`: at launch, then on every Settings save.
    /// The repositories of a config read again: the next launches create their worktrees and pick
    /// their CLI by them; the agents running stay as they are.
    pub fn set_repos(&self, worktrees: Vec<WorktreeRepo>, repo_agents: Vec<(PathBuf, Provider)>) {
        *self.inner.worktrees.lock().unwrap() = worktrees;
        *self.inner.repo_agents.lock().unwrap() = repo_agents;
    }

    pub fn configure(&self, cfg: AgentsConfig) {
        *self.inner.settings.lock().unwrap() = cfg.clone();
        self.inner.hub.update(|s| {
            let changed = s.agents_settings != cfg;
            s.agents_settings = cfg;
            changed
        });
        // The routines' times computed again from it, without a restart.
        self.publish_routines_now();
        self.inner.routines_wake.notify_one();
    }

    fn enabled(&self) -> bool {
        self.inner.settings.lock().unwrap().enabled
    }

    /// Keeps the snapshot's agent list up to date with the state of their tmux sessions.
    pub async fn run(self) {
        if let Err(e) = self.inner.tmux.reload_conf().await {
            tracing::warn!("agents: reloading the tmux config: {e:#}");
        }
        loop {
            self.refresh().await;
            tokio::select! {
                _ = tokio::time::sleep(POLL) => {}
                _ = self.inner.changed.notified() => {}
            }
        }
    }

    async fn refresh(&self) {
        let panes = match self.inner.tmux.panes().await {
            Ok(p) => p,
            // Without tmux (Windows, often) and with the agents off: nothing to report.
            Err(_) if !self.enabled() && !Tmux::installed().await => {
                self.inner.hub.set_error(SOURCE, None);
                return;
            }
            Err(e) => {
                tracing::warn!("agents: {e:#}");
                self.inner.hub.set_error(SOURCE, Some(format!("{e:#}")));
                return;
            }
        };
        let records = self.inner.registry.lock().unwrap().records.clone();
        // The logs and transcripts are read on a copy, off the async workers and without holding
        // the locks: the commands (`dir`, shells, diff…) read the folds meanwhile.
        let refreshing = self.inner.refreshing.lock().await;
        let mut folds = self.inner.folds.lock().unwrap().clone();
        let mut usages = std::mem::take(&mut *self.inner.usages.lock().unwrap());
        let events = self.inner.events.clone();
        // Each one's CLI folder (its account's), where its transcript is looked for.
        let homes: HashMap<String, PathBuf> = records.iter().filter_map(|r| Some((r.id.clone(), self.cli_home(r.provider, r.launch.as_ref().and_then(|l| l.account.as_deref()))?))).collect();
        // The repository of each one's worktree: removed under it, its branch is looked for there.
        let repos: HashMap<String, PathBuf> = records.iter().filter(|r| r.worktree.is_some()).filter_map(|r| Some((r.id.clone(), self.repo_of(r)?))).collect();
        let inner = self.inner.clone();
        let read = tokio::task::spawn_blocking(move || {
            // What the CLIs reported besides their hooks (a status line), in the logs read now.
            for w in inner.watchers.lock().unwrap().iter_mut() {
                w.before_logs(&events, &records);
            }
            folds.retain(|id, _| records.iter().any(|r| &r.id == id));
            usages.retain(|id, _| records.iter().any(|r| &r.id == id));
            let list: Vec<(Agent, Option<String>)> = records.into_iter().rev().map(|r| {
                let home = homes.get(&r.id).cloned();
                let repo = repos.get(&r.id).cloned();
                read_agent(r, home.as_deref(), repo.as_deref(), &mut folds, &mut usages, &events, &panes)
            }).collect();
            (list, folds, usages)
        })
        .await;
        let Ok((read, folds, usages)) = read else {
            tracing::error!("agents: reading the logs panicked");
            return;
        };
        let active: HashMap<String, u64> = folds.iter().map(|(id, f)| (id.clone(), f.active_ms())).collect();
        *self.inner.folds.lock().unwrap() = folds;
        *self.inner.usages.lock().unwrap() = usages;
        drop(refreshing);
        // The branch and repository of each one's worktree, kept: removed under it, it is
        // recreated on that branch, in that repository.
        let seen: Vec<(String, Option<String>, Option<PathBuf>)> = {
            let reg = self.inner.registry.lock().unwrap();
            read.iter()
                .filter_map(|(a, _)| Some((a, a.worktree.as_deref()?)))
                .map(|(a, w)| (a.id.clone(), a.branch.clone(), vcs::repo_root(Path::new(w))))
                .filter(|(id, b, repo)| reg.get(id).is_some_and(|r| (b.is_some() && r.branch != *b) || (repo.is_some() && r.repo != *repo)))
                .collect()
        };
        if !seen.is_empty() {
            let kept = self.update_registry(|reg| {
                for (id, branch, repo) in seen {
                    if let Some(r) = reg.records.iter_mut().find(|r| r.id == id) {
                        r.branch = branch.or(r.branch.take());
                        r.repo = repo.or(r.repo.take());
                    }
                }
            });
            if let Err(e) = kept {
                tracing::warn!("agents: {e:#}");
            }
        }
        // The window of the CLIs that do not tell it (Command Code, OpenCode): from their caches.
        let list: Vec<Agent> = read
            .into_iter()
            .map(|(mut a, model)| {
                if let Some(c) = a.context.as_mut().filter(|c| c.size.is_none()) {
                    c.size = self.window(a.provider, model.as_deref());
                }
                a
            })
            .collect();
        // The prompt Claude Code suggests at its prompt, read off its screen; and what a CLI asks
        // before it starts (no hook yet, or at its prompt: a resume asks too), `gate.rs`.
        let mut list = list;
        // A gate already read is read again until it is gone; an agent resumed, until a hook comes.
        let (gated, relaunched) = (self.inner.gates.lock().unwrap().clone(), self.inner.relaunched.lock().unwrap().clone());
        let asks = |a: &Agent| {
            matches!(a.provider, Provider::Claude | Provider::Codex | Provider::Antigravity)
                && a.state == AgentState::Running
                && (a.last_activity.is_none() || quick::at_prompt(a.state, a.status) || gated.contains_key(&a.id) || relaunched.get(&a.id).is_some_and(|at| a.last_activity.is_none_or(|l| l <= *at)))
        };
        // Every one's screen in a single tmux call; those of the CLIs whose screen says what their
        // hooks do not (`status::CliWatch`), while they need it.
        let ids: Vec<String> = {
            let watchers = self.inner.watchers.lock().unwrap();
            list.iter().filter(|a| (a.provider == Provider::Claude && quick::at_prompt(a.state, a.status)) || asks(a) || watchers.iter().any(|w| w.watched(a))).map(|a| a.id.clone()).collect()
        };
        let screens = self.inner.tmux.screens(&ids).await;
        for a in list.iter_mut().filter(|a| ids.contains(&a.id)) {
            a.suggestion = screens.get(&a.id).and_then(|s| suggestion::read(s));
        }
        {
            let mut suggested = self.inner.suggested.lock().unwrap();
            suggested.keep(&list.iter().map(|a| a.id.as_str()).collect());
            for a in &mut list {
                if let Some(s) = &a.suggestion {
                    suggested.note(&a.id, s);
                }
                a.suggestions = suggested.earlier(&a.id, a.suggestion.as_deref());
            }
        }
        for w in self.inner.watchers.lock().unwrap().iter_mut() {
            w.apply(&self.inner.events, &mut list, &screens);
        }
        self.apply_gates(&mut list, &screens);
        // Those marked read wait for me no more, until they move again.
        for a in &mut list {
            prism_core::read_marks::apply(&a.id, &mut a.status, &mut a.needs_action, a.moved_at.or(a.last_activity), &mut a.read);
        }
        prism_core::read_marks::flush();
        // Stopped by an API error: the resumes planned, the automatic ones, those due now.
        let retry = self.inner.settings.lock().unwrap().retry_on_error;
        let due = self.inner.resumes.lock().unwrap().tick(&mut list, retry, Utc::now());
        for id in due {
            let me = self.clone();
            tokio::spawn(async move {
                if let Err(e) = me.send_resume(&id).await {
                    tracing::warn!("agents: resuming {id} after its API error: {e:#}");
                }
            });
        }
        // Agents also appear among the Claude sessions: Claude block, menu bar,
        // notifications and alerts see them like the desktop ones.
        let sessions: Vec<ClaudeSession> = list.iter().filter(|a| a.state != AgentState::Prepared).map(as_session).collect();
        // What each one cost so far, kept past its end.
        self.note_costs(&list, &active);
        self.inner.hub.update(|s| {
            let mine = s.sessions.iter().filter(|c| c.origin == SessionOrigin::Agent).cloned().collect::<Vec<_>>();
            let changed = s.agents != list || mine != sessions;
            // Unchanged: the snapshot left as it is (its sessions not moved about unannounced).
            if changed {
                s.agents = list;
                s.sessions.retain(|c| c.origin != SessionOrigin::Agent);
                s.sessions.extend(sessions);
            }
            changed
        });
        self.inner.hub.set_error(SOURCE, None);
    }

    /// A conversation of Prism's assistant (launched as one, `LaunchSpec.assistant`).
    pub fn is_assistant(&self, id: &str) -> bool {
        self.record(id).is_ok_and(|r| r.launch.is_some_and(|l| l.assistant))
    }

    /// The key a conversation of the assistant proves itself with to Prism's MCP server
    /// (`PRISM_ASSISTANT_KEY`): its id alone, any agent may give (it reads the agents' list).
    pub fn assistant_key(&self, id: &str) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(&self.inner.secret);
        h.update([0]);
        h.update(id.as_bytes());
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Whether `key` is the one of `id`, a conversation of the assistant.
    pub fn is_assistant_by(&self, id: &str, key: &str) -> bool {
        self.is_assistant(id) && !key.is_empty() && self.assistant_key(id) == key
    }

    /// Whether the process `pid` (the other end of an MCP connection, as the system tells it) is
    /// agent `id`'s: its session's pane process or one that started, however deep. What an MCP
    /// client says it is (`PRISM_AGENT`) any process may say; this, none can claim.
    pub async fn started_by(&self, id: &str, pid: Option<u32>) -> bool {
        let (Some(pid), Some(root)) = (pid, self.inner.tmux.pane_pid(id).await) else { return false };
        tokio::task::spawn_blocking(move || descends(pid, root)).await.unwrap_or(false)
    }

    /// The repository its worktree was made in: as git said it while the worktree was there
    /// (`Record::repo`); else its launch folder, unless that is the worktree itself (a CLI Prism
    /// makes the worktree for), then the repository its launch names. None rather than a guess.
    pub(crate) fn repo_of(&self, r: &Record) -> Option<PathBuf> {
        if let Some(repo) = &r.repo {
            return Some(repo.clone());
        }
        if r.worktree.as_ref() != Some(&r.cwd) {
            return Some(r.cwd.clone());
        }
        let name = r.launch.as_ref().and_then(|l| l.worktree.as_ref()?.repo.clone())?;
        self.worktree_repo(Some(&name)).ok().map(|w| w.path)
    }

    /// The agent's record, as registered.
    fn record(&self, id: &str) -> Result<Record> {
        self.inner.registry.lock().unwrap().get(id).cloned().context(tr("unknown agent"))
    }

    /// The CLI the agent runs.
    fn provider(&self, id: &str) -> Result<Provider> {
        Ok(self.inner.registry.lock().unwrap().get(id).context(tr("unknown agent"))?.provider)
    }

    fn update_registry(&self, f: impl FnOnce(&mut Registry)) -> Result<()> {
        let mut reg = self.inner.registry.lock().unwrap();
        f(&mut reg);
        let saved = reg.save();
        drop(reg);
        self.inner.changed.notify_one();
        saved
    }
}

/// The worktree the agent works in, if it exists: the one the hook created, otherwise the planned one.
/// A Claude Code conversation of this id under `home` (its account's folder: `<home>/projects/<folder>/<id>.jsonl`):
/// its hooks may not have said where it is (an agent from before).
fn claude_conversation_exists(home: Option<&Path>, id: &str) -> bool {
    usage::find_transcript(home, id).is_some()
}

/// An agent as its record, its hook log and (Claude Code) its transcript tell it, and the model
/// it runs; the log and transcript are read from where they were left. Blocking: disk reads.
fn read_agent(r: Record, home: Option<&Path>, repo: Option<&Path>, folds: &mut HashMap<String, Fold>, usages: &mut HashMap<String, usage::UsageFold>, events: &std::path::Path, panes: &HashMap<String, Pane>) -> (Agent, Option<String>) {
    let fold = folds.entry(r.id.clone()).or_default();
    fold.read(&events.join(format!("{}.jsonl", r.id)));
    // Claude Code's transcript, named by its hooks or found by the conversation's id; Codex's
    // rollout, named by its hooks.
    let usage = r.provider.has_transcript().then(|| {
        let u = usages.entry(r.id.clone()).or_default();
        let session = fold.session.as_deref().unwrap_or(&r.id);
        let finds = !r.prepared && r.provider.finds_transcript();
        // A copy of another session: what that one consumed is not the agent's.
        u.since = r.forked.as_ref().map(|_| r.created_at);
        locate(fold.transcript.as_deref().map(Path::new), &mut u.located, &mut u.searched, finds, || usage::find_transcript(home, session));
        if let Some(path) = u.located.clone() {
            // Claude Code moved it from session to session (`continued`): every file, each reply
            // once (the new file's copy of the former's last stretch included).
            if r.provider == Provider::Claude {
                for (p, _) in continued::chain(&continued::latest(&path)) {
                    u.read(&p);
                }
            } else {
                u.read(&path);
            }
        }
        if let Some(at) = u.interrupted {
            fold.interrupted(at);
        }
        u.usage.clone()
    })
    // Back on a session it ran before: what that stretch consumed is counted there.
    .map(|u| match r.resumed.as_deref() {
        Some(session) => u.minus(&carried(&r.legs, r.provider, session)),
        None => u,
    })
    .filter(|u| u.replies > 0);
    // tmux has the last word: an exited Claude is no longer working, whatever the log says.
    let (state, exit_code, status) = match panes.get(&r.id) {
        _ if r.prepared => (AgentState::Prepared, None, SessionStatus::Idle),
        Some(Pane::Alive) => (AgentState::Running, None, fold.status),
        Some(Pane::Exited(code)) => (AgentState::Exited, Some(*code), SessionStatus::Completed),
        None => (AgentState::Gone, None, SessionStatus::Idle),
    };
    let needs_action = (state == AgentState::Running).then(|| fold.needs_action.clone()).flatten();
    let worktree = effective_worktree(&r, fold);
    let adopted: Vec<String> = fold.adopted.iter().filter(|p| own_worktree(&r, Path::new(p))).cloned().collect();
    let gone = worktree.is_none().then(|| lost_worktree(&r, fold)).flatten().map(|path| {
        // The branch it was on: as last seen in it, asked at launch, or as git still says it (its
        // folder deleted, not its worktree).
        let branch = lost_branch(&r, repo, &path);
        let branch_exists = repo.zip(branch.as_deref()).is_some_and(|(repo, b)| vcs::has_branch(repo, b));
        crate::state::WorktreeGone { path: path.display().to_string(), branch, branch_exists }
    });
    // Its worktree gone, the branch it was on, not the repository's.
    let branch = match &gone {
        Some(g) => g.branch.clone(),
        None => git_branch(worktree.as_deref().unwrap_or(&r.cwd)),
    };
    let also: Vec<String> = r.extra.iter().filter(|p| p.is_dir()).map(|p| p.display().to_string()).collect();
    let places = places_of(worktree.as_deref().unwrap_or(&r.cwd), branch.as_deref(), adopted.iter().chain(&also), &fold.places);
    let agent = Agent {
        ticket: r.ticket.clone().or_else(|| ticket::find_in_session(&r.title, branch.as_deref())),
        ticket_linked: r.ticket.is_some(),
        mr: r.mr,
        worktree: worktree.map(|w| w.display().to_string()),
        worktree_note: fold.worktree_note.clone(),
        worktree_gone: gone,
        adopted,
        also,
        places,
        id: r.id,
        provider: r.provider,
        account: r.launch.as_ref().and_then(|l| l.account.clone()),
        title: r.title,
        category: r.category,
        tags: r.tags,
        cwd: r.cwd.display().to_string(),
        branch,
        prompt: r.prompt,
        own_folder: crate::lifecycle::named_for_it(r.launch.as_ref(), &r.cwd),
        launch: r.launch,
        created_at: r.created_at,
        state,
        exit_code,
        status,
        needs_action,
        read: false,
        last_activity: fold.last_activity.or(Some(r.created_at)),
        moved_at: fold.moved_at(),
        context: fold.context,
        model: usage.as_ref().and_then(|u| u.model.clone()).or_else(|| fold.model.clone()),
        usage,
        suggestion: None,
        suggestions: Vec::new(),
        gate: None,
        planned: fold.planned,
        looping: fold.failing.clone().filter(|(_, n)| *n >= LOOPING && state == AgentState::Running).map(|(command, count)| crate::state::Looping { command, count }),
        failure: fold.failure.as_ref().filter(|_| status == SessionStatus::Failed).map(|(kind, text, at)| crate::state::AgentFailure::new(kind, text.clone(), chrono::DateTime::from_timestamp_millis(*at).unwrap_or_else(chrono::Utc::now))),
        legs: r.legs,
    };
    (agent, fold.model.clone())
}

/// Where its conversation is written (`located`): the file its hooks named, else the one found by
/// its session (`search`, `finds`: a CLI whose files can be, at most every `SEARCH_AGAIN`: a
/// folder read per project). Named but missing, it is searched too: Claude Code resumed in
/// another folder than the one it started in (its worktree, removed) names a file under that
/// folder's, and goes on writing in the first one. Still not found, the one named, once written.
fn locate(named: Option<&Path>, located: &mut Option<PathBuf>, searched: &mut Option<std::time::Instant>, finds: bool, search: impl FnOnce() -> Option<PathBuf>) {
    if let Some(t) = named.filter(|t| t.is_file()) {
        *located = Some(t.to_path_buf());
        return;
    }
    // The one found earlier, still there and still this conversation's (none named since, or the
    // named one still missing): kept.
    let held = located.as_deref().is_some_and(|l| l.is_file() && named.is_none_or(|n| l.file_name() == n.file_name()));
    if held {
        return;
    }
    if finds && searched.is_none_or(|t| t.elapsed() >= SEARCH_AGAIN) {
        *searched = Some(std::time::Instant::now());
        if let Some(found) = search() {
            *located = Some(found);
            return;
        }
    }
    if let Some(t) = named {
        *located = Some(t.to_path_buf());
    }
}

/// What the earlier stretches of `provider` on `session` consumed: a conversation resumed holds it.
fn carried(legs: &[crate::state::AgentLeg], provider: Provider, session: &str) -> usage::AgentUsage {
    let mut sum = usage::AgentUsage::default();
    for leg in legs.iter().filter(|l| l.provider == provider && l.session.as_deref() == Some(session)) {
        if let Some(u) = &leg.usage {
            sum.add(u);
        }
    }
    sum
}

/// A CLI's wiring file, owner-only: the hooks call back this very binary, so it follows the app
/// (development, release) wherever it is; and what the file says runs in every agent of that CLI.
/// `launching`: one of its agents is about to start, Antigravity CLI's plugin is written too (in
/// its folder, out of the data folder: never for a CLI you do not use).
pub(crate) fn write_wiring(work: &Path, provider: Provider, launching: bool) -> Result<()> {
    let exe = std::env::current_exe().context("locating the Prism executable")?;
    // Prism's MCP server, whole or « in passing » alone (`mcp_args`): its executable's path follows Prism's.
    if let Err(e) = provider.write_mcp(work) {
        tracing::warn!("agents: Prism's MCP files not written for {}: {e:#}", provider.program());
    }
    let wiring: Vec<u8> = match provider {
        Provider::Claude => serde_json::to_vec_pretty(&hook::hooks_settings(&exe, work))?,
        Provider::CommandCode => provider::COMMAND_CODE_MOD.into(),
        Provider::OpenCode => provider::OPENCODE_PLUGIN.into(),
        // Through a script of a path that stays (`stable_exe`): Codex asks again to approve
        // hooks whose command changed, as Prism's path does from one build or place to another.
        Provider::Codex => serde_json::to_vec_pretty(&hook::codex_overrides(&stable_exe(work, &exe)?, work))?,
        // Its hooks from Prism's plugin in its own folder, whose script runs `<work>/bin/prism`
        // (`stable_exe`); here, the settings it is launched with (`--settings`): its status line.
        Provider::Antigravity => {
            let exe = stable_exe(work, &exe)?;
            if launching {
                let dir = antigravity::plugin_dir().context("no home folder for Antigravity CLI's plugin")?;
                antigravity::write_plugin(&dir).with_context(|| format!("writing {}", dir.display()))?;
            }
            serde_json::to_vec_pretty(&antigravity::settings_json(work, &hook::command(&exe, work))?)?
        }
    };
    let file = work.join(provider.wiring_file());
    // Left alone when already right: Command Code watches its mod and reloads it, in every
    // running agent, at each write ("[mods] ✓ reloaded" in their terminals).
    if std::fs::read(&file).is_ok_and(|on_disk| on_disk == wiring) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
        }
        return Ok(());
    }
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        open.mode(0o600);
        if file.exists() {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    std::io::Write::write_all(&mut open.open(&file)?, &wiring)?;
    Ok(())
}

/// A script in the data folder that runs this Prism (`<work>/bin/prism`), rewritten when Prism is
/// elsewhere: its path, in the hooks' command, stays the same from one build or place to another.
/// Owner-only. One per data folder: another Prism using it (a development build) points it at
/// itself, the running agents' Codex hooks with it, until this one writes it again (a launch, a
/// resume); worth it, as Codex would otherwise ask to approve its hooks at every update.
/// On Windows, Prism's own path (the CLIs run it from Git Bash, cmd or PowerShell).
pub(crate) fn stable_exe(work: &Path, exe: &Path) -> Result<PathBuf> {
    static NEXT_TMP: AtomicU64 = AtomicU64::new(0);
    if cfg!(windows) {
        return Ok(exe.to_path_buf());
    }
    let dir = work.join("bin");
    let script = dir.join("prism");
    let text = format!("#!/bin/sh\nexec {} \"$@\"\n", hook::quote(&exe.display().to_string()));
    if std::fs::read_to_string(&script).is_ok_and(|t| t == text) {
        return Ok(script);
    }
    std::fs::create_dir_all(&dir)?;
    // Its own temporary file: two launches at once each write theirs, the last rename wins.
    let tmp = dir.join(format!("prism.{}.{}.tmp", std::process::id(), NEXT_TMP.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&tmp, &text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700))?;
    }
    if let Err(e) = std::fs::rename(&tmp, &script) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(script)
}

/// The folders an agent works in (`Agent::places`): `own` first, those linked to it, then those its
/// tools touch, while they exist. Empty when its own is the only one.
fn places_of<'a>(own: &Path, branch: Option<&str>, linked: impl Iterator<Item = &'a String>, seen: &'a places::Places) -> Vec<crate::state::AgentPlace> {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    // Its folder may be inside its repository: the repository touched is its own folder still.
    let top = real(own);
    let top = places::root(&top).unwrap_or(top);
    let mut roots = vec![top];
    let mut others: Vec<PathBuf> = Vec::new();
    for p in linked.map(String::as_str).chain(seen.listed()).map(Path::new) {
        let root = real(p);
        if p.join(".git").exists() && !roots.contains(&root) {
            roots.push(root);
            others.push(p.to_path_buf());
        }
    }
    if others.is_empty() {
        return Vec::new();
    }
    let active = seen.active().map(|a| real(Path::new(a))).and_then(|a| roots.iter().position(|r| *r == a)).unwrap_or(0);
    let name = |p: &Path| vcs::repo_root(p).as_deref().unwrap_or(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let place = |i: usize, p: &Path, branch: Option<String>, known: bool| crate::state::AgentPlace { path: p.display().to_string(), repo: name(p), branch, active: i == active, known, root: (!known).then(|| vcs::repo_root(p).unwrap_or_else(|| p.to_path_buf()).display().to_string()) };
    std::iter::once(place(0, own, branch.map(String::from), true))
        .chain(others.iter().enumerate().map(|(i, p)| place(i + 1, p, git_branch(p), prism_base::git::known(p))))
        .collect()
}

fn effective_worktree(r: &Record, fold: &Fold) -> Option<PathBuf> {
    fold.worktree.as_ref().map(PathBuf::from).filter(|p| own_worktree(r, p)).or_else(|| r.worktree.clone()).filter(|p| p.is_dir())
}

/// The worktree it worked in, removed under it (a command of its own, a script, by hand): the one
/// Prism prepared for it, or one Claude Code made in its folder. Not one Claude Code removed by its
/// own tool (`WorktreeRemove`): it left it first. Nor one never made (its creation failed): it was
/// seen, by its hook (`WorktreeCreate`) or its branch read in it.
pub(crate) fn lost_worktree(r: &Record, fold: &Fold) -> Option<PathBuf> {
    if fold.worktree.is_none() && r.branch.is_none() {
        return None;
    }
    let bases = [Some(r.cwd.as_path()), r.worktree.as_deref()];
    let made = fold.worktree.as_deref().map(Path::new).filter(|p| p.parent().is_some_and(|parent| bases.iter().flatten().any(|b| parent == b.join(".claude/worktrees"))));
    made.map(Path::to_path_buf).or_else(|| r.worktree.clone()).filter(|p| !p.exists())
}

/// The branch its worktree at `path` (removed) was on: as last seen in it, asked at launch, or as
/// git still says it (its folder deleted, not its worktree).
pub(crate) fn lost_branch(r: &Record, repo: Option<&Path>, path: &Path) -> Option<String> {
    r.branch.clone().or_else(|| r.launch.as_ref().and_then(|l| l.worktree.as_ref()?.branch.clone())).or_else(|| stale_branch(repo?, path))
}

/// The branch git still names for the worktree at `path` of the repository `repo`, its folder
/// deleted by hand (`.git/worktrees/<name>`, until a `git worktree prune`).
fn stale_branch(repo: &Path, path: &Path) -> Option<String> {
    let admin = repo.join(".git/worktrees");
    std::fs::read_dir(admin).ok()?.flatten().find_map(|d| {
        let gitdir = std::fs::read_to_string(d.path().join("gitdir")).ok()?;
        (Path::new(gitdir.trim()).parent()? == path).then(|| std::fs::read_to_string(d.path().join("HEAD")).ok()?.trim().strip_prefix("ref: refs/heads/").map(String::from)).flatten()
    })
}

/// A worktree its log names is the agent's: the one Prism prepared for it, or one Claude Code
/// made in its folder (`.claude/worktrees/<name>`). The log is a file any program of this user
/// can write: a path elsewhere (another agent's worktree, a home folder) would become the
/// agent's folder — served, resumed in, removed when it closes.
fn own_worktree(r: &Record, path: &Path) -> bool {
    let Ok(path) = path.canonicalize() else { return false };
    let canon = |p: &Path| p.canonicalize().ok();
    if r.worktree.as_deref().and_then(canon).is_some_and(|w| w == path) {
        return true;
    }
    [Some(r.cwd.as_path()), r.worktree.as_deref()].into_iter().flatten().filter_map(|base| canon(&base.join(".claude/worktrees"))).any(|root| path.parent() == Some(root.as_path()))
}

fn as_session(a: &Agent) -> ClaudeSession {
    ClaudeSession {
        id: a.id.clone(),
        title: a.title.clone(),
        folder: std::path::Path::new(&a.cwd).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        worktree: a.worktree.clone(),
        branch: a.branch.clone(),
        ticket: a.ticket.clone(),
        status: a.status,
        needs_action: a.needs_action.clone(),
        read: a.read,
        last_activity: a.last_activity,
        group: Some(a.category.clone().unwrap_or_else(|| "Prism agents".into())),
        group_order: None,
        order_in_group: None,
        origin: SessionOrigin::Agent,
        repo: None,
        transcript: None,
        path: None,
        cwd: None,
    }
}

/// One of an agent's shells, for the Shell panel's tabs.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "AgentShellInfo"))]
pub struct Shell {
    /// Its terminal key, `shell:<agent>:<n>`.
    pub key: String,
    pub n: u32,
    /// The program in its foreground: the shell itself, or what it runs.
    pub command: String,
    pub busy: bool,
}

/// A shell with no agent still open (`open_shells`): a worktree's, or a pod's.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OpenShell {
    /// Its terminal key, `shell:<owner>:<n>`.
    pub key: String,
    pub n: u32,
    /// The worktree it runs in; `None` for a pod's.
    pub folder: Option<String>,
    pub pod: Option<PodRef>,
    /// The program in its foreground.
    pub command: String,
    /// A worktree's shell running a program rather than at its prompt.
    pub busy: bool,
    /// A pod's shell whose `kubectl exec` has exited (pod gone, rights, no shell in the image).
    pub ended: bool,
    /// When it was opened, Unix seconds.
    pub started: i64,
}

/// `wt` and the FNV-1a fingerprint of a worktree's path: never an agent's id (a UUID, hex only).
fn folder_owner(path: &str) -> String {
    fingerprint("wt", path)
}

/// `kp` and the fingerprint of a pod's container (`pod_shells`): like a worktree, no agent.
fn pod_owner(context: &str, namespace: &str, pod: &str, container: Option<&str>) -> String {
    fingerprint("kp", &[context, namespace, pod, container.unwrap_or_default()].join("\0"))
}

fn fingerprint(prefix: &str, text: &str) -> String {
    let hash = text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
    format!("{prefix}{hash:016x}")
}

/// The owner of shells with no agent: a worktree's or a pod's.
fn is_folder_owner(id: &str) -> bool {
    id.len() == 18 && (id.starts_with("wt") || id.starts_with("kp")) && id[2..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn shell_key(id: &str, n: u32) -> String {
    format!("{}{id}:{n}", tmux::SHELL)
}

/// A shell at its prompt, rather than a program it runs (`pane_current_command`).
fn is_shell(command: &str) -> bool {
    matches!(command.trim_start_matches('-').to_ascii_lowercase().as_str(), "sh" | "bash" | "zsh" | "fish" | "dash" | "ksh" | "mksh" | "tcsh" | "csh" | "nu" | "xonsh" | "elvish" | "pwsh" | "powershell" | "cmd")
}

/// Current branch of a folder, read from `HEAD` without running git (repository or worktree).
fn git_branch(dir: &std::path::Path) -> Option<String> {
    let dot = dir.join(".git");
    let git_dir = if dot.is_file() {
        let link = std::fs::read_to_string(&dot).ok()?;
        PathBuf::from(link.trim().strip_prefix("gitdir:")?.trim())
    } else {
        dot
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    head.trim().strip_prefix("ref: refs/heads/").map(String::from)
}

/// What `relabel` renames on the agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Label {
    Category,
    Tag,
}

/// `from` becomes `to` on the records carrying it (`to` empty: taken off).
fn relabel(records: &mut [Record], kind: Label, from: &str, to: &str) {
    let to = to.trim();
    for r in records {
        match kind {
            Label::Category => {
                if r.category.as_deref() == Some(from) {
                    r.category = (!to.is_empty()).then(|| to.to_string());
                }
            }
            Label::Tag => {
                if r.tags.iter().any(|t| t == from) {
                    r.tags = clean_tags(r.tags.iter().map(|t| if t == from { to.to_string() } else { t.clone() }).collect());
                }
            }
        }
    }
}

/// Tags trimmed, without empty ones nor duplicates, in their order.
fn clean_tags(tags: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let t = t.trim().to_string();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// Whether process `pid` is `root` or was started by it, however deep.
fn descends(pid: u32, root: u32) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let Ok(mut sys) = System::new() else { return false };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let mut at = Pid::from_u32(pid);
    for _ in 0..64 {
        if at.as_u32() == root {
            return true;
        }
        match sys.process(at).and_then(|p| p.parent()) {
            Some(parent) if parent != at => at = parent,
            _ => return false,
        }
    }
    false
}

/// The secret kept at `path` (written there the first time, the owner's only): the assistant's
/// keys outlive a restart of Prism, as its conversations do.
fn secret(path: &std::path::Path) -> Vec<u8> {
    if let Some(kept) = std::fs::read(path).ok().map(|b| b.trim_ascii().to_vec()).filter(|b| b.len() >= 64) {
        return kept;
    }
    let fresh = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple()).into_bytes();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = prism_base::files::write_private(path, &fresh) {
        tracing::warn!("agents: {} not written: {e}", path.display());
    }
    fresh
}

#[cfg(test)]
mod lifecycle_tests;

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    /// Its own folder first, then those its tools touch: none when it stayed home.
    #[test]
    fn lists_the_folders_an_agent_works_in() {
        let base = std::env::temp_dir().join(format!("prism-placed-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        for d in ["own/.git", "own/web", "next/.git", "left/.git"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        let base = base.canonicalize().unwrap();
        std::fs::write(base.join("next/.git/HEAD"), "ref: refs/heads/feat/x\n").unwrap();
        let path = |d: &str| base.join(d).display().to_string();
        let mut seen = places::Places::default();
        let mut call = |d: &str| (0..8).for_each(|t| seen.note(&hook::Line { t, event: "PostToolUse".into(), tool: Some("Bash".into()), at: vec![path(d)], ..Default::default() }));
        call("own");
        call("left");
        call("next");
        std::fs::remove_dir_all(base.join("left")).unwrap();
        let none: [String; 0] = [];
        let got = places_of(&base.join("own/web"), Some("main"), none.iter(), &seen);
        let brief: Vec<_> = got.iter().map(|p| (p.path.clone(), p.repo.as_str(), p.branch.as_deref(), p.active)).collect();
        assert_eq!(brief, [(path("own/web"), "web", Some("main"), false), (path("next"), "next", Some("feat/x"), true)]);
        assert!(got[0].known && !got[1].known, "its own is read; one it went to, once configured");
        assert!(places_of(&base.join("own"), None, none.iter(), &places::Places::default()).is_empty());
        std::fs::remove_dir_all(base).unwrap();
    }

    /// A process started by another descends from it; the other way round, or a stranger, does not.
    #[test]
    fn a_process_descends_from_what_started_it() {
        let me = std::process::id();
        assert!(descends(me, me));
        let mut child = std::process::Command::new(if cfg!(windows) { "cmd" } else { "sleep" }).args(if cfg!(windows) { &["/C", "ping -n 3 127.0.0.1 >NUL"][..] } else { &["2"][..] }).spawn().unwrap();
        assert!(descends(child.id(), me));
        assert!(!descends(me, child.id()));
        let _ = child.kill();
        let _ = child.wait();
    }

    /// Codex's hook command: the same path whatever Prism's, the script following Prism.
    #[cfg(unix)]
    #[test]
    fn codex_hooks_go_through_a_path_that_stays() {
        let work = std::env::temp_dir().join(format!("prism-stable-exe-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        let a = stable_exe(&work, Path::new("/Applications/Prism.app/Contents/MacOS/prism")).unwrap();
        let b = stable_exe(&work, Path::new("/tmp/dev build/prism")).unwrap();
        assert_eq!(a, b);
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "#!/bin/sh\nexec '/tmp/dev build/prism' \"$@\"\n");
        let _ = std::fs::remove_dir_all(&work);
    }

    #[test]
    fn a_launch_is_kept_as_asked() {
        let launch: Launch = serde_json::from_value(serde_json::json!({
            "title": " SHOP-433 · Implement ", "cwd": "/repo", "prompt": "Implement SHOP-433.", "permission_mode": "acceptEdits",
            "worktree": { "repo": "shop", "branch": "fix/x" }, "tags": ["a", "a", " "], "provider": "codex",
            "then": [{ "kind": "task", "when": "done", "command": "npm test" }], "from": "Implement",
        }))
        .unwrap();
        let spec = launch.spec();
        assert_eq!(spec.title, "SHOP-433 · Implement");
        // With a new worktree, the folder sent along is not where it runs.
        assert_eq!(spec.cwd, None);
        assert_eq!(spec.worktree.unwrap().branch.as_deref(), Some("fix/x"));
        assert_eq!((spec.provider, spec.permission_mode.as_deref(), spec.from.as_deref()), (Some(Provider::Codex), Some("acceptEdits"), Some("Implement")));
        assert_eq!(spec.tags, ["a"]);
        assert_eq!(spec.then[0].command.as_deref(), Some("npm test"));
        // An older window sends neither steps nor origin.
        let bare: Launch = serde_json::from_value(serde_json::json!({ "title": "T", "cwd": "/repo" })).unwrap();
        assert_eq!((bare.spec().cwd.as_deref(), bare.spec().then.len()), (Some("/repo"), 0));
        // Any folder picked, under the home folder written `~/…`.
        let home: Launch = serde_json::from_value(serde_json::json!({ "title": "T", "cwd": "~/notes" })).unwrap();
        assert_eq!(home.cwd, Some(dirs::home_dir().unwrap().join("notes")));
    }

    /// A worktree's shells: one owner per path, the same after a restart, never taken for an agent.
    #[test]
    fn a_worktree_owns_its_shells() {
        let a = folder_owner("/Users/me/work/prism-feat");
        assert_eq!(a, folder_owner("/Users/me/work/prism-feat"));
        assert_ne!(a, folder_owner("/Users/me/work/prism-fix"));
        assert!(is_folder_owner(&a));
        assert!(!is_folder_owner("3f2b9c1e-7a4d-4e8b-9c0a-1b2c3d4e5f60"));
        // tmux session names: no `:` nor `.`, and `-` only before the shell's number.
        assert!(!a.contains([':', '.', '-']));
    }

    /// A pod's shells: one owner per container, never a worktree's nor an agent's.
    #[test]
    fn a_pod_owns_its_shells() {
        let p = pod_owner("prod", "shop", "api-7d9f-x2", None);
        assert_eq!(p, pod_owner("prod", "shop", "api-7d9f-x2", None));
        assert_ne!(p, pod_owner("prod", "shop", "api-7d9f-x2", Some("sidecar")));
        assert_ne!(p, pod_owner("prod", "shopapi-7d9f-x2", "", None), "fields kept apart");
        assert!(is_folder_owner(&p) && p.starts_with("kp"));
        assert!(!p.contains([':', '.', '-']));
    }

    /// A worktree its log names is taken only if it is the agent's: the one prepared for it, or
    /// one Claude Code made in its folder; never another folder.
    #[test]
    fn takes_only_its_own_worktree_from_its_log() {
        let dir = std::env::temp_dir().join(format!("prism-own-worktree-{}", std::process::id()));
        let (repo, planned, other) = (dir.join("repo"), dir.join("wt/fix"), dir.join("wt/other"));
        for d in [repo.join(".claude/worktrees/entered"), planned.clone(), other.clone()] {
            std::fs::create_dir_all(d).unwrap();
        }
        let r = Record { id: "a".into(), provider: Default::default(), title: "T".into(), cwd: repo.clone(), prompt: None, worktree: Some(planned.clone()), category: None, tags: Vec::new(), ticket: None, mr: None, launch: None, prepared: false, extra: Vec::new(), legs: Vec::new(), resumed: None, forked: None, branch: None, repo: None, created_at: Utc::now() };
        assert!(own_worktree(&r, &planned));
        assert!(own_worktree(&r, &repo.join(".claude/worktrees/entered")), "one Claude Code made in its folder");
        assert!(!own_worktree(&r, &other), "another agent's");
        assert!(!own_worktree(&r, &dir), "a folder above");
        let mut fold = Fold::default();
        fold.worktree = Some(other.display().to_string());
        assert_eq!(effective_worktree(&r, &fold), Some(planned), "the forged one ignored");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Renaming a kind or a tag in Manage: the agents carrying it follow, the others stay.
    #[test]
    fn relabels_the_agents_carrying_it() {
        let record = |category: &str, tags: &[&str]| Record {
            id: "a".into(),
            provider: Default::default(),
            title: "T".into(),
            cwd: "/tmp".into(),
            prompt: None,
            worktree: None,
            category: Some(category.into()),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ticket: None,
            mr: None,
            launch: None,
            prepared: false,
            extra: Vec::new(),
            legs: Vec::new(),
            resumed: None,
            forked: None,
            branch: None,
            repo: None,
            created_at: Utc::now(),
        };
        let mut records = vec![record("Review", &["api", "ui"]), record("Development", &["ui"])];
        relabel(&mut records, Label::Category, "Review", "Code review");
        relabel(&mut records, Label::Tag, "api", "ui");
        assert_eq!(records[0].category.as_deref(), Some("Code review"));
        assert_eq!(records[1].category.as_deref(), Some("Development"));
        assert_eq!(records[0].tags, ["ui"], "merged with the tag it already had");
        assert_eq!(clean_tags(vec![" a ".into(), "".into(), "b".into(), "a".into()]), ["a", "b"]);
    }

    /// An agent's full path, without Claude: tmux session, attached terminal, keystrokes,
    /// resizing, program exit. Skipped without tmux installed.
    #[tokio::test]
    async fn attaches_types_and_sees_exit() {
        if std::process::Command::new("tmux").arg("-V").output().is_err() {
            return;
        }
        let s = tmux::tests::scratch("attach");
        attach_type_exit(&s.tmux, &s.dir, "t1").await;
    }

    /// The same path in the sessions Prism holds itself (Windows').
    #[cfg(unix)]
    #[tokio::test]
    async fn attaches_types_and_sees_exit_in_prisms_own_sessions() {
        let dir = std::env::temp_dir().join(format!("prism-local-attach-{}", std::process::id()));
        let tmux = Tmux::local(&dir).unwrap();
        attach_type_exit(&tmux, &dir, "lt1").await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn attach_type_exit(tmux: &Tmux, dir: &Path, id: &str) {
        let argv: Vec<String> = ["sh", "-c", "printf 'ready\\n'; read line; printf 'got:%s\\n' \"$line\"; exit 3"].map(String::from).to_vec();
        tmux.new_session(id, dir, &[], &argv).await.unwrap();
        assert_eq!(tmux.panes().await.unwrap().get(id), Some(&Pane::Alive));

        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let (end_tx, end_rx) = mpsc::channel::<()>();
        let mut att = tmux.attach(id, id, tmux::Client::Desk, 100, 30, 1, move |b| { let _ = tx.send(b); }, move || { let _ = end_tx.send(()); }).unwrap();
        let mut seen = String::new();
        let until = |seen: &mut String, needle: &str| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !seen.contains(needle) && std::time::Instant::now() < deadline {
                if let Ok(b) = rx.recv_timeout(Duration::from_millis(100)) {
                    seen.push_str(&String::from_utf8_lossy(&b));
                }
            }
            seen.contains(needle)
        };
        assert!(until(&mut seen, "ready"), "no prompt in {seen:?}");
        att.resize(80, 20).unwrap();
        att.write(b"hello\r").unwrap();
        assert!(until(&mut seen, "got:hello"), "no echo in {seen:?}");

        // Once the program has exited, the session stays on its last screen, with its code.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while tmux.panes().await.unwrap().get(id) != Some(&Pane::Exited(3)) && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(tmux.panes().await.unwrap().get(id), Some(&Pane::Exited(3)));
        assert!(tmux.history(id, 100, true).await.unwrap().contains("got:hello"));

        // Detaching the terminal does not stop the session; killing it ends the attachment.
        drop(att);
        assert!(end_rx.recv_timeout(Duration::from_secs(5)).is_ok());
        assert!(tmux.panes().await.unwrap().contains_key(id));
        tmux.kill(id).await.unwrap();
        assert!(!tmux.panes().await.unwrap().contains_key(id));
    }

    /// Detaching a terminal sends nothing to the program: portable-pty's writer, dropped, types
    /// `\n` and Ctrl-D into the tmux client, which passed them on (a dev server read the end
    /// of its input and quit). Several rounds: it was a race with the client's death.
    #[tokio::test]
    async fn detaching_sends_nothing_to_the_program() {
        if std::process::Command::new("tmux").arg("-V").output().is_err() {
            return;
        }
        let s = tmux::tests::scratch("detach");
        let (tmux, dir) = (&s.tmux, &s.dir);
        let out = dir.join("typed");
        let argv: Vec<String> = ["sh", "-c", &format!("cat > '{}'", out.display())].map(String::from).to_vec();
        tmux.new_session("d1", dir, &[], &argv).await.unwrap();
        for round in 0..5 {
            let att = Attachment::spawn("d1", &tmux.attach_argv("d1"), 80, 24, round, |_| {}, || {}).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(att);
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(tmux.panes().await.unwrap().get("d1"), Some(&Pane::Alive), "cat read an end of input at round {round}");
        }
        assert_eq!(std::fs::read_to_string(&out).unwrap_or_default(), "", "something was typed");
        tmux.kill("d1").await.unwrap();
    }
}
