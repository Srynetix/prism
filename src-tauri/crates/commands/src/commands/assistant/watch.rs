//! The assistant following Prism on its own: the snapshot's news held, sent to its main thread
//! in batches, and its briefs; « Do not disturb ».

use super::*;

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
pub(super) const WATCH_GAP: std::time::Duration = std::time::Duration::from_secs(5);
/// A look at least this often: the batches, the briefs and the meetings go by the clock.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
/// The config read again this often.
pub(super) const WATCH_CONFIG: std::time::Duration = std::time::Duration::from_secs(60);

/// The assistant following Prism while it runs: the news of the snapshot (`events::facts`) held,
/// then sent to the main thread in batches, and the briefs at their times. Nothing goes before
/// the thread's first session: the user starts it.
pub async fn watch(state: std::sync::Arc<AppState>) {
    let mut rx = state.hub.subscribe();
    let mut watcher = events::Watcher::default();
    let mut cached = Cached::new(WATCH_CONFIG);
    if let Ok(c) = config() {
        publish_held(&state, &events::load(&c));
    }
    loop {
        tokio::select! {
            changed = rx.changed() => if changed.is_err() { return },
            _ = tokio::time::sleep(WATCH_EVERY) => {}
        }
        tokio::time::sleep(WATCH_GAP).await;
        let Some(cfg) = cached.get() else { continue };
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
        // What to send, worked out under the lock; sent without it (« Do not disturb » never waits
        // on a session starting); what went, taken out after.
        let local = now.with_timezone(&chrono::Local);
        let send = {
            let _one = HELD.lock().await;
            let mut held = events::load(cfg);
            let before = held.clone();
            held.take(news);
            if held.quiet.is_some() && !held.quiet_now(now) {
                held.quiet = None;
            }
            // What no longer holds (an agent answered, a meeting begun) is no news anymore.
            let settle = |h: &mut events::Held| h.events.retain(|e| watcher.holds(&e.key));
            let send = if let Some(brief) = events::brief_due(&held, cfg, local) {
                settle(&mut held);
                Some((Some(brief), events::brief_prompt(brief, cfg, agenda.as_ref(), &held.events, local), keys(&held)))
            } else if events::due(&held, cfg, now) {
                settle(&mut held);
                (!held.events.is_empty()).then(|| (None, events::batch_prompt(&held.events), keys(&held)))
            } else {
                None
            };
            if held != before
                && let Err(e) = events::save(cfg, &held)
            {
                tracing::warn!("assistant: events.json not written: {e:#}");
            }
            publish_held(&state, &held);
            send
        };
        let Some((brief, prompt, sent)) = send else { continue };
        if let Err(e) = say(&state, cfg, &prompt).await {
            match brief {
                Some(b) => tracing::warn!("assistant: the {} brief not sent: {e:#}", b.name()),
                None => tracing::warn!("assistant: events not sent: {e:#}"),
            }
            continue;
        }
        let _one = HELD.lock().await;
        let mut held = events::load(cfg);
        held.events.retain(|e| !sent.contains(&e.key));
        held.last_sent = Some(now);
        if let Some(b) = brief {
            held.briefs.insert(b.name().into(), local.date_naive());
        }
        if let Err(e) = events::save(cfg, &held) {
            tracing::warn!("assistant: events.json not written: {e:#}");
        }
        publish_held(&state, &held);
    }
}

/// The keys of the events held: those a batch or a brief takes along.
fn keys(held: &events::Held) -> std::collections::HashSet<String> {
    held.events.iter().map(|e| e.key.clone()).collect()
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

