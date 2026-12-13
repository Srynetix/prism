//! Prism's assistant (`[agents.assistant]`), from the window: a request asked (« Ask Prism »), a new
//! conversation each time; its proposals answered from their cards; its memory read, changed and
//! emptied from the Assistant panel.

use super::*;
use prism_core::assistant::{self as core, thread, Fact};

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

/// The thread at launch, as `thread.json` has it.
pub fn load_thread(state: &AppState) {
    if let Ok(cfg) = config() {
        publish_thread(state, &thread::load(&cfg));
    }
}

/// Words to the assistant's main thread: to its current session, or to a new one when the current
/// one has ended, is from another day or its context is full (`[agents.assistant] context_percent`),
/// given the last words of the previous one. The previous one, still running with no proposal
/// waiting on it, is stopped. The id of the session that took them.
#[prism_macros::command]
pub async fn assistant_say(state: State<'_, AppState>, text: String) -> Cmd<String> {
    let text = asked(&text)?;
    let cfg = config()?;
    let _one = SAYING.lock().await;
    let mut th = thread::load(&cfg);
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
        state.agents.send(&id, &text).await?;
        return Ok(id);
    };
    let material = match th.current() {
        Some(prev) => state.agents.handoff_material(&prev.agent, 8).await.ok(),
        None => None,
    };
    let exchanges: Vec<thread::Exchange> = material.as_ref().map(|m| m.turns.iter().map(|t| thread::Exchange { prompt: &t.prompt, reply: &t.reply }).collect()).unwrap_or_default();
    let prompt = thread::handoff(reason, &exchanges, &text);
    let day = now.with_timezone(&chrono::Local).format("%Y-%m-%d");
    let id = launch(&state, &cfg, format!("{} · {day}", prism_base::i18n::tr("Main thread")), prompt, "Main thread").await?;
    th.sessions.push(thread::Session { agent: id.clone(), started_at: now, reason });
    thread::save(&cfg, &th)?;
    publish_thread(&state, &th);
    // The one before: its CLI let go, unless a proposal of it still waits for a click.
    if let Some(prev) = current.filter(|a| matches!(a.state, crate::state::AgentState::Running) && !waiting) {
        if let Err(e) = state.agents.stop(&prev.id).await {
            tracing::debug!("assistant: previous session {} not stopped: {e:#}", prev.id);
        }
    }
    Ok(id)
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
