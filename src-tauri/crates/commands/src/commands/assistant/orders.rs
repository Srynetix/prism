//! Its standing orders: accepted from a card, paused, deleted, and run by Prism within their
//! limits (`prism_core::assistant::standing`).

use super::*;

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

/// A standing order paused: it acts no more until taken up again.
#[prism_macros::command]
pub async fn assistant_standing_pause(state: State<'_, AppState>, id: u64) -> Cmd {
    paused(&state, id, true).await.map_err(Into::into)
}

/// A paused standing order taken up again: it acts alone again (from a phone, with the passkey,
/// as when it was accepted).
#[prism_macros::command]
pub async fn assistant_standing_resume(state: State<'_, AppState>, id: u64) -> Cmd {
    paused(&state, id, false).await.map_err(Into::into)
}

async fn paused(state: &AppState, id: u64, paused: bool) -> anyhow::Result<()> {
    let cfg = config()?;
    let _one = STANDING.lock().await;
    let mut all = standing::load(&cfg);
    all.get_mut(id).ok_or_else(|| anyhow::anyhow!("no standing order #{id}"))?.paused = paused;
    standing::save(&cfg, &all)?;
    publish_standing(state, &all);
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
/// (« Pipeline retried (2/3) · order #4 »). Nothing while the assistant is off or no order acts.
///
/// A run is recorded and saved before it acts (`Standing::take`): a firing is never acted on
/// twice, even when the file cannot be written (then nothing acts) or Prism stops halfway. The
/// lock is let go while it acts: pausing or deleting an order never waits on a forge or an agent.
pub async fn standing_watch(state: std::sync::Arc<AppState>) {
    let mut rx = state.hub.subscribe();
    let mut cached = Cached::new(WATCH_CONFIG);
    loop {
        tokio::select! {
            changed = rx.changed() => if changed.is_err() { return },
            _ = tokio::time::sleep(STANDING_EVERY) => {}
        }
        tokio::time::sleep(WATCH_GAP).await;
        // No order that acts: nothing to read, not even the config.
        if !rx.borrow().assistant.standing.iter().any(|o| o.ended.is_none() && !o.paused) {
            let _ = rx.borrow_and_update();
            continue;
        }
        let Some(cfg) = cached.get() else { continue };
        if !cfg.agents.assistant.enabled {
            continue;
        }
        let now = chrono::Utc::now();
        let taken = {
            let _one = STANDING.lock().await;
            let mut all = standing::load(cfg);
            let (firings, mut changed) = {
                let s = rx.borrow_and_update();
                all.scan(&s, now)
            };
            changed |= all.prune(now);
            let taken: Vec<(standing::Order, standing::Firing)> = firings.into_iter().filter_map(|f| all.take(&f, now).map(|o| (o, f))).collect();
            changed |= !taken.is_empty();
            if changed {
                if let Err(e) = standing::save(cfg, &all) {
                    // Not recorded, not acted on: it would act again at the next look.
                    tracing::warn!("assistant: standing.json not written, no order run: {e:#}");
                    continue;
                }
                publish_standing(&state, &all);
            }
            taken
        };
        for (order, f) in taken {
            let note = match run_order(&state, cfg, &order, &f).await {
                Ok(note) => note,
                Err(e) => {
                    tracing::warn!("assistant: standing order #{} failed: {e:#}", order.id);
                    prism_base::tr!("failed: {error}", error = format!("{e:#}"))
                }
            };
            {
                let _one = STANDING.lock().await;
                let mut all = standing::load(cfg);
                all.noted(order.id, note.clone());
                match standing::save(cfg, &all) {
                    Ok(()) => publish_standing(&state, &all),
                    Err(e) => tracing::warn!("assistant: standing.json not written: {e:#}"),
                }
            }
            let count = order.spec.end.times.map_or_else(|| format!("{}", order.runs), |n| format!("{}/{n}", order.runs));
            let line = told::Line {
                at: now,
                text: format!("{} ({count}) · {note}", order.spec.title),
                level: if matches!(order.spec.action, standing::Action::Tell { .. }) { told::Level::Notice } else { told::Level::Info },
                source: Some(prism_base::tr!("standing order #{id}", id = order.id)),
                agent: None,
            };
            if let Err(e) = tell(&state, cfg, line).await {
                tracing::warn!("assistant: standing order #{} not noted: {e:#}", order.id);
            }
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
                w.name = Some(format!("{base} {}", order.runs));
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
            let prompt = format!("<system-reminder>\nPrism: your standing order #{} « {} » was set off ({}). Do what it asks:\n</system-reminder>\n{text}", order.id, order.spec.title, core::untrusted(&f.what));
            say(state, cfg, &prompt).await?;
            Ok(prism_base::tr!("its thread woken"))
        }
    }
}
