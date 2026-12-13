//! Prism's assistant (`[agents.assistant]`), from the window: a request asked (« Ask Prism »), a new
//! conversation each time; its proposals answered from their cards; its memory read, changed and
//! emptied from the Assistant panel.

use super::*;
use prism_core::assistant::{self as core, events, standing, thread, told, Fact};

fn config() -> anyhow::Result<crate::config::Config> {
    crate::config::load(&crate::config_path())
}

/// A session of the assistant: an agent of its CLI in its folder, with its tools and its memory,
/// started on `prompt`; its id.
async fn launch(state: &AppState, cfg: &crate::config::Config, title: String, prompt: String, from: &str) -> anyhow::Result<String> {
    let a = &cfg.agents.assistant;
    if !a.enabled {
        anyhow::bail!("[agents.assistant] enabled is off");
    }
    let home = tokio::task::spawn_blocking({
        let cfg = cfg.clone();
        move || core::write_home(&cfg)
    })
    .await??;
    let provider = a.provider.unwrap_or(cfg.agents.provider);
    let launch = crate::agents::Launch {
        title,
        cwd: Some(home),
        prompt: Some(prompt),
        worktree: None,
        // The assistant writes nowhere: Claude Code goes without the tools that would
        // (`assistant_args`); the others in their plan mode (Codex's read-only sandbox, OpenCode's
        // plan agent, Command Code's plan mode).
        permission_mode: (provider != crate::agents::provider::Provider::Claude).then(|| "plan".to_string()),
        category: None,
        tags: Vec::new(),
        provider: Some(provider),
        account: None,
        model: a.model.clone(),
        effort: a.effort.clone(),
        then: Vec::new(),
        from: Some(from.into()),
        prism_mcp: true,
        assistant: true,
        scratch: false,
        branch: None,
    };
    state.agents.spawn(launch).await
}

fn asked(text: &str) -> anyhow::Result<String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        anyhow::bail!("{}", prism_base::i18n::tr("ask something"));
    }
    Ok(text)
}

/// Its first line, cut for a title.
fn title_of(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.chars().count() > 60 { format!("{}…", line.chars().take(59).collect::<String>()) } else { line.to_string() }
}

/// One `assistant_say` at a time: two words typed fast never start two sessions.
static SAYING: std::sync::LazyLock<tokio::sync::Mutex<()>> = std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));

/// The thread as written, in the snapshot (the window, the phones).
pub fn publish_thread(state: &AppState, thread: &thread::Thread) {
    state.hub.update(|s| {
        let changed = s.assistant.thread != *thread;
        s.assistant.thread = thread.clone();
        changed
    });
}

/// The Pet's name, from its state (`pet.json`): the assistant's. Changed or not.
pub fn pet_named(pet: &serde_json::Value) -> bool {
    core::set_name(pet.get("name").and_then(|n| n.as_str()).unwrap_or_default())
}

/// Its folder written again (its role carries its name), the config read again.
pub fn refresh() {
    if let Ok(cfg) = config() {
        crate::mcp::assistant::refresh_home(&cfg);
    }
}

/// Its first meeting done: it introduced itself, and its name, colour, voice and briefs were
/// chosen (each written where it lives: the Pet's state, `[pet]`, `[agents.assistant]`).
#[prism_macros::command]
pub async fn assistant_met(state: State<'_, AppState>) -> Cmd {
    let cfg = config()?;
    let _one = SAYING.lock().await;
    let mut th = thread::load(&cfg);
    th.met.get_or_insert_with(chrono::Utc::now);
    thread::save(&cfg, &th)?;
    publish_thread(&state, &th);
    Ok(())
}

/// The thread at launch, as `thread.json` has it, and what it told, as `told.json` has it.
pub fn load_thread(state: &AppState) {
    if let Ok(cfg) = config() {
        publish_thread(state, &thread::load(&cfg));
        publish_told(state, &told::load(&cfg));
    }
}

/// One writer of `told.json` at a time.
static TOLD: std::sync::LazyLock<std::sync::Mutex<()>> = std::sync::LazyLock::new(Default::default);

fn publish_told(state: &AppState, told: &told::Told) {
    state.hub.update(|s| {
        let changed = s.assistant.told != *told;
        s.assistant.told = told.clone();
        changed
    });
}

/// A line the assistant says on its own (`assistant_tell`): kept, shown, and the phones woken at
/// `[remote] assistant_push`'s level (the push carries nothing; the phone asks for the line).
pub(crate) async fn tell(state: &AppState, cfg: &crate::config::Config, line: told::Line) -> anyhow::Result<()> {
    let (text, important) = {
        let _one = TOLD.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = told::load(cfg);
        let line = all.add(line).clone();
        told::save(cfg, &all)?;
        publish_told(state, &all);
        (line.source.map_or_else(|| line.text.clone(), |s| format!("{} · {s}", line.text)), line.level == told::Level::Notice)
    };
    state.remote.assistant(&text, important).await;
    Ok(())
}

/// What the assistant told on its own, read: the Assistant panel or the phone's tab opened.
#[prism_macros::command]
pub async fn assistant_seen(state: State<'_, AppState>) -> Cmd {
    let cfg = config()?;
    let _one = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = told::load(&cfg);
    if all.read(chrono::Utc::now()) {
        told::save(&cfg, &all)?;
        publish_told(&state, &all);
    }
    Ok(())
}

/// Words to the assistant's main thread: to its current session, or to a new one when the current
/// one has ended, is from another day or its context is full (`[agents.assistant] context_percent`),
/// given the last words of the previous one. The previous one, still running with no proposal
/// waiting on it, is stopped. The id of the session that took them.
#[prism_macros::command]
pub async fn assistant_say(state: State<'_, AppState>, text: String) -> Cmd<String> {
    let text = asked(&text)?;
    let cfg = config()?;
    Ok(say(&state, &cfg, &text).await?)
}

/// `text` to the main thread (`assistant_say`), the user's words or Prism's (a batch, a brief).
pub(crate) async fn say(state: &AppState, cfg: &crate::config::Config, text: &str) -> anyhow::Result<String> {
    let _one = SAYING.lock().await;
    let mut th = thread::load(cfg);
    let (current, waiting) = {
        let snap = state.hub.subscribe();
        let s = snap.borrow();
        let current = th.current().and_then(|c| s.agents.iter().find(|a| a.id == c.agent).cloned());
        let waiting = current.as_ref().is_some_and(|a| s.assistant.proposals.iter().any(|p| p.agent.as_deref() == Some(a.id.as_str())));
        (current, waiting)
    };
    let now = chrono::Utc::now();
    let Some(reason) = thread::rotation(th.current(), current.as_ref(), now, cfg.agents.assistant.context_percent) else {
        let id = current.map(|a| a.id).unwrap_or_default();
        state.agents.send(&id, text).await?;
        return Ok(id);
    };
    let material = match th.current() {
        Some(prev) => state.agents.handoff_material(&prev.agent, 8).await.ok(),
        None => None,
    };
    let exchanges: Vec<thread::Exchange> = material.as_ref().map(|m| m.turns.iter().map(|t| thread::Exchange { prompt: &t.prompt, reply: &t.reply }).collect()).unwrap_or_default();
    let prompt = thread::handoff(reason, &exchanges, text);
    let day = now.with_timezone(&chrono::Local).format("%Y-%m-%d");
    let id = launch(state, cfg, format!("{} · {day}", prism_base::i18n::tr("Main thread")), prompt, "Main thread").await?;
    th.sessions.push(thread::Session { agent: id.clone(), started_at: now, reason });
    thread::save(cfg, &th)?;
    publish_thread(state, &th);
    // The one before: its CLI let go, unless a proposal of it still waits for a click.
    if let Some(prev) = current.filter(|a| matches!(a.state, crate::state::AgentState::Running) && !waiting)
        && let Err(e) = state.agents.stop(&prev.id).await
    {
        tracing::debug!("assistant: previous session {} not stopped: {e:#}", prev.id);
    }
    Ok(id)
}

/* ---------- What it follows on its own (`events`) ---------- */

/// One change of `events.json` at a time: the watch and « Do not disturb ».
static HELD: std::sync::LazyLock<tokio::sync::Mutex<()>> = std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));

/// What the window shows of what is held: « Do not disturb » while it holds, the events waiting.
fn publish_held(state: &AppState, held: &events::Held) {
    let now = chrono::Utc::now();
    let quiet = held.quiet.clone().filter(|_| held.quiet_now(now));
    let count = u32::try_from(held.events.len()).unwrap_or(u32::MAX);
    state.hub.update(|s| {
        let changed = s.assistant.quiet != quiet || s.assistant.held != count;
        s.assistant.quiet = quiet.clone();
        s.assistant.held = count;
        changed
    });
}

/// At most one look at the snapshot this often, however often it changes.
const WATCH_GAP: std::time::Duration = std::time::Duration::from_secs(5);
/// A look at least this often: the batches, the briefs and the meetings go by the clock.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
/// The config read again this often.
const WATCH_CONFIG: std::time::Duration = std::time::Duration::from_secs(60);

/// The assistant following Prism while it runs: the news of the snapshot (`events::facts`) held,
/// then sent to the main thread in batches, and the briefs at their times. Nothing goes before
/// the thread's first session: the user starts it.
pub async fn watch(state: std::sync::Arc<AppState>) {
    let mut rx = state.hub.subscribe();
    let mut watcher = events::Watcher::default();
    let mut cfg: Option<(std::time::Instant, crate::config::Config)> = None;
    if let Ok(c) = config() {
        publish_held(&state, &events::load(&c));
    }
    loop {
        tokio::select! {
            changed = rx.changed() => if changed.is_err() { return },
            _ = tokio::time::sleep(WATCH_EVERY) => {}
        }
        tokio::time::sleep(WATCH_GAP).await;
        if cfg.as_ref().is_none_or(|(at, _)| at.elapsed() > WATCH_CONFIG) {
            match config() {
                Ok(c) => cfg = Some((std::time::Instant::now(), c)),
                Err(e) => tracing::debug!("assistant: config not read: {e:#}"),
            }
        }
        let Some((_, cfg)) = cfg.as_ref() else { continue };
        if !cfg.agents.assistant.enabled {
            continue;
        }
        let now = chrono::Utc::now();
        let (news, started, agenda) = {
            let s = rx.borrow_and_update();
            let facts = events::facts(&s, &events::Scope::of(cfg), now);
            let news = watcher.step(facts, |src| events::ready(src, &s), now);
            (news, !s.assistant.thread.sessions.is_empty(), s.agenda.clone().filter(|_| events::Scope::of(cfg).follows("meetings")))
        };
        if !started {
            continue;
        }
        let _one = HELD.lock().await;
        let mut held = events::load(cfg);
        let before = held.clone();
        held.take(news);
        if held.quiet.is_some() && !held.quiet_now(now) {
            held.quiet = None;
        }
        let local = now.with_timezone(&chrono::Local);
        // What no longer holds (an agent answered, a meeting begun) is no news anymore.
        let settle = |h: &mut events::Held| h.events.retain(|e| watcher.holds(&e.key));
        if let Some(brief) = events::brief_due(&held, cfg, local) {
            settle(&mut held);
            match say(&state, cfg, &events::brief_prompt(brief, cfg, agenda.as_ref(), &held.events, local)).await {
                Ok(_) => {
                    held.briefs.insert(brief.name().into(), local.date_naive());
                    held.events.clear();
                    held.last_sent = Some(now);
                }
                Err(e) => tracing::warn!("assistant: the {} brief not sent: {e:#}", brief.name()),
            }
        } else if events::due(&held, cfg, now) {
            settle(&mut held);
            if !held.events.is_empty() {
                match say(&state, cfg, &events::batch_prompt(&held.events)).await {
                    Ok(_) => {
                        held.events.clear();
                        held.last_sent = Some(now);
                    }
                    Err(e) => tracing::warn!("assistant: events not sent: {e:#}"),
                }
            }
        }
        if held != before
            && let Err(e) = events::save(cfg, &held)
        {
            tracing::warn!("assistant: events.json not written: {e:#}");
        }
        publish_held(&state, &held);
    }
}

/// « Do not disturb »: `hour`, `tomorrow` (until the morning brief's time, else 08:00), `on`
/// (until lifted) or `off`. The events held go once it is lifted.
#[prism_macros::command]
pub async fn assistant_quiet(state: State<'_, AppState>, mode: String) -> Cmd {
    quiet(&state, &mode).await.map_err(Into::into)
}

/// « Do not disturb » set (`assistant_quiet`), from the window, the phone or the menu bar's menu.
pub async fn quiet(state: &AppState, mode: &str) -> anyhow::Result<()> {
    let cfg = config()?;
    let now = chrono::Utc::now();
    let quiet = match mode {
        "off" => None,
        "on" => Some(events::Quiet { until: None }),
        "hour" => Some(events::Quiet { until: Some(now + chrono::Duration::hours(1)) }),
        "tomorrow" => {
            use chrono::TimeZone;
            let at = events::hhmm(&cfg.agents.assistant.brief_morning).unwrap_or_else(|| chrono::NaiveTime::from_hms_opt(8, 0, 0).expect("08:00"));
            let day = chrono::Local::now().date_naive() + chrono::Duration::days(1);
            let until = chrono::Local.from_local_datetime(&day.and_time(at)).earliest().map(|t| t.with_timezone(&chrono::Utc));
            Some(events::Quiet { until: Some(until.unwrap_or(now + chrono::Duration::hours(12))) })
        }
        other => anyhow::bail!("unknown mode {other}: hour, tomorrow, on or off"),
    };
    let _one = HELD.lock().await;
    let mut held = events::load(&cfg);
    held.quiet = quiet;
    events::save(&cfg, &held)?;
    publish_held(state, &held);
    Ok(())
}

/// A side thread: a conversation of its own for a big request (a new session of the assistant,
/// out of the main thread), its line kept in the main thread's current session.
#[prism_macros::command]
pub async fn assistant_ask(state: State<'_, AppState>, text: String) -> Cmd<String> {
    let text = asked(&text)?;
    let cfg = config()?;
    let title = title_of(&text);
    let id = launch(&state, &cfg, title.clone(), text, "Ask Prism").await?;
    let _one = SAYING.lock().await;
    let mut th = thread::load(&cfg);
    th.sides.push(thread::Side { agent: id.clone(), title, at: chrono::Utc::now(), session: th.current().map(|s| s.agent.clone()) });
    thread::save(&cfg, &th)?;
    publish_thread(&state, &th);
    Ok(id)
}

/// A proposal of the assistant answered from its card: what became of it (`created`, `launched`,
/// `added`, `written`, `remembered`, `modified`, `dismissed`) and what goes back with it.
#[prism_macros::command]
pub fn assistant_answer(state: State<'_, AppState>, id: u64, status: String, detail: Option<serde_json::Value>) -> Cmd {
    crate::mcp::assistant::answer(&state, id, &status, detail.unwrap_or_default()).map_err(Into::into)
}

/// The assistant's memory: its facts, and the folder they are in.
#[derive(serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AssistantMemory {
    pub dir: String,
    pub facts: Vec<Fact>,
}

#[prism_macros::command]
pub fn assistant_memory() -> Cmd<AssistantMemory> {
    let cfg = config()?;
    Ok(AssistantMemory { dir: core::memory_dir(&cfg).display().to_string(), facts: core::facts(&cfg) })
}

/// A fact written (a new one without id), from the Memory tab.
#[prism_macros::command]
pub fn assistant_memory_save(fact: Fact) -> Cmd<Fact> {
    let cfg = config()?;
    let saved = core::save(&cfg, fact)?;
    crate::mcp::assistant::refresh_home(&cfg);
    Ok(saved)
}

#[prism_macros::command]
pub fn assistant_memory_forget(id: String) -> Cmd {
    let cfg = config()?;
    core::forget(&cfg, &id)?;
    crate::mcp::assistant::refresh_home(&cfg);
    Ok(())
}

/// Every fact forgotten; how many.
#[prism_macros::command]
pub fn assistant_memory_clear() -> Cmd<usize> {
    let cfg = config()?;
    let n = core::forget_all(&cfg)?;
    crate::mcp::assistant::refresh_home(&cfg);
    Ok(n)
}

/// The memory's folder opened in the file manager (`finder`) or the `[open_with]` editor.
#[prism_macros::command]
pub async fn assistant_open(state: State<'_, AppState>, with: String) -> Cmd {
    let cfg = config()?;
    let dir = core::memory_dir(&cfg);
    std::fs::create_dir_all(&dir).map_err(anyhow::Error::from)?;
    let apps = state.hub.subscribe().borrow().open_with.clone();
    super::system::open_folder(&dir.display().to_string(), &with, apps).await
}

/* ---------- Its standing orders (`standing`) ---------- */

/// One change of `standing.json` at a time: the cards, the panel, the watch.
static STANDING: std::sync::LazyLock<tokio::sync::Mutex<()>> = std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));
/// How often the orders are read again on their own (a schedule's time).
const STANDING_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

fn publish_standing(state: &AppState, all: &standing::Standing) {
    state.hub.update(|s| {
        let changed = s.assistant.standing != all.orders;
        s.assistant.standing = all.orders.clone();
        changed
    });
}

/// The standing order a card proposes, accepted: kept as the card has it (the window names it,
/// it does not send it), and the assistant told. Its id.
#[prism_macros::command]
pub async fn assistant_standing_add(state: State<'_, AppState>, proposal: u64) -> Cmd<u64> {
    let cfg = config()?;
    let spec = crate::mcp::assistant::standing_of(proposal).ok_or_else(|| anyhow::anyhow!("no such standing order waiting for a click"))?;
    standing::check(&cfg, &spec)?;
    let id = {
        let _one = STANDING.lock().await;
        let mut all = standing::load(&cfg);
        let id = all.add(spec, chrono::Utc::now());
        standing::save(&cfg, &all)?;
        publish_standing(&state, &all);
        id
    };
    crate::mcp::assistant::answer(&state, proposal, "taken", serde_json::json!({ "standing": id }))?;
    Ok(id)
}

/// A standing order paused or taken up again.
#[prism_macros::command]
pub async fn assistant_standing_pause(state: State<'_, AppState>, id: u64, paused: bool) -> Cmd {
    let cfg = config()?;
    let _one = STANDING.lock().await;
    let mut all = standing::load(&cfg);
    all.get_mut(id).ok_or_else(|| anyhow::anyhow!("no standing order #{id}"))?.paused = paused;
    standing::save(&cfg, &all)?;
    publish_standing(&state, &all);
    Ok(())
}

/// A standing order deleted.
#[prism_macros::command]
pub async fn assistant_standing_remove(state: State<'_, AppState>, id: u64) -> Cmd {
    let cfg = config()?;
    let _one = STANDING.lock().await;
    let mut all = standing::load(&cfg);
    all.orders.retain(|o| o.id != id);
    standing::save(&cfg, &all)?;
    publish_standing(&state, &all);
    Ok(())
}

/// The orders at launch, as `standing.json` has them.
pub fn load_standing(state: &AppState) {
    if let Ok(cfg) = config() {
        publish_standing(state, &standing::load(&cfg));
    }
}

/// Runs the standing orders: their triggers read on each change of the snapshot (and every 30 s
/// for a schedule), each firing acted on once, counted, and noted as a line the assistant told
/// (« Pipeline retried (2/3) · order #4 »). Nothing while the assistant is off.
pub async fn standing_watch(state: std::sync::Arc<AppState>) {
    let mut rx = state.hub.subscribe();
    loop {
        tokio::select! {
            changed = rx.changed() => if changed.is_err() { return },
            _ = tokio::time::sleep(STANDING_EVERY) => {}
        }
        tokio::time::sleep(WATCH_GAP).await;
        let Ok(cfg) = config() else { continue };
        if !cfg.agents.assistant.enabled {
            continue;
        }
        let now = chrono::Utc::now();
        let _one = STANDING.lock().await;
        let mut all = standing::load(&cfg);
        let (firings, mut changed) = {
            let s = rx.borrow_and_update();
            all.scan(&s, now)
        };
        changed |= all.prune(now);
        for f in &firings {
            let Some(order) = all.orders.iter().find(|o| o.id == f.order).cloned() else { continue };
            let note = match run_order(&state, &cfg, &order, f).await {
                Ok(note) => note,
                Err(e) => {
                    tracing::warn!("assistant: standing order #{} failed: {e:#}", order.id);
                    prism_base::tr!("failed: {error}", error = format!("{e:#}"))
                }
            };
            all.ran(f, note.clone(), now);
            changed = true;
            let count = order.spec.end.times.map_or_else(|| format!("{}", order.runs + 1), |n| format!("{}/{n}", order.runs + 1));
            let line = told::Line {
                at: now,
                text: format!("{} ({count}) · {note}", order.spec.title),
                level: if matches!(order.spec.action, standing::Action::Tell { .. }) { told::Level::Notice } else { told::Level::Info },
                source: Some(prism_base::tr!("standing order #{id}", id = order.id)),
                agent: None,
            };
            if let Err(e) = tell(&state, &cfg, line).await {
                tracing::warn!("assistant: standing order #{} not noted: {e:#}", order.id);
            }
        }
        if changed {
            if let Err(e) = standing::save(&cfg, &all) {
                tracing::warn!("assistant: standing.json not written: {e:#}");
            }
            publish_standing(&state, &all);
        }
    }
}

/// One run of an order: what it did, in a few words.
async fn run_order(state: &AppState, cfg: &crate::config::Config, order: &standing::Order, f: &standing::Firing) -> anyhow::Result<String> {
    use standing::Action;
    match &order.spec.action {
        Action::Tell { text } => Ok(text.clone()),
        Action::RetryPipeline => {
            let id = f.pipeline.ok_or_else(|| anyhow::anyhow!("no pipeline to retry"))?;
            state.forge().retry_pipeline(&state.hub, id).await?;
            Ok(prism_base::tr!("pipeline {id} retried", id = id))
        }
        Action::Launch { launch } => {
            // A new worktree each run: named after the order and its run.
            let mut spec = (**launch).clone();
            if let Some(w) = spec.worktree.as_mut() {
                let base = w.name.clone().unwrap_or_else(|| order.spec.title.clone());
                w.name = Some(format!("{base} {}", order.runs + 1));
            } else {
                anyhow::bail!("launch: no worktree");
            }
            spec.from = Some(format!("standing order #{}", order.id));
            let mut launch: crate::agents::Launch = spec.into();
            launch.cwd = None;
            let id = state.agents.spawn(launch).await?;
            Ok(prism_base::tr!("agent {id} launched", id = id))
        }
        Action::Ask { text } => {
            let prompt = format!("<system-reminder>\nPrism: your standing order #{} « {} » was set off ({}). Do what it asks:\n</system-reminder>\n{text}", order.id, order.spec.title, f.what);
            say(state, cfg, &prompt).await?;
            Ok(prism_base::tr!("its thread woken"))
        }
    }
}
