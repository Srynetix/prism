//! MRs held out of the merge queue (`prism_core::queue_hold`): put back into it once the MR they
//! wait for is merged, forgotten when there is nothing more to wait for. Follows the snapshot.

use std::{
    collections::HashMap,
    future::Future,
    time::{Duration, Instant},
};

use prism_core::queue_hold::{self, Held, Outcome};

use super::Actions;
use crate::state::Hub;

/// A requeue that failed is tried again this long after: said once each time, not at each change
/// of the snapshot.
const RETRY: Duration = Duration::from_secs(300);

pub async fn run(actions: Actions, hub: Hub) {
    queue_hold::load(&hub);
    let mut rx = hub.subscribe();
    let mut failed = HashMap::new();
    loop {
        let due = queue_hold::due(&rx.borrow_and_update());
        let (actions, hub_ref) = (&actions, &hub);
        let done = settle(due, &mut failed, Instant::now(), move |repo, iid| async move { actions.set_merge_queue(hub_ref, repo.as_deref(), iid, true).await }).await;
        for (h, _) in &done {
            queue_hold::release(&hub, h.repo.as_deref(), h.iid);
        }
        if done.iter().any(|(_, d)| *d == Done::Requeued) {
            hub.forge_changed();
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

/// What became of a held MR, its hold to drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Done {
    Requeued,
    Dropped,
}

/// One pass over the held MRs due: one with nothing to put back is forgotten; one whose MR it
/// waited for is merged goes back into the queue (`requeue`), its hold dropped only then. A failed
/// requeue keeps it held (the window still shows it, Forget drops it), tried again `RETRY` later.
async fn settle<F, Fut>(due: Vec<(Held, Outcome)>, failed: &mut HashMap<(Option<String>, u64), Instant>, now: Instant, mut requeue: F) -> Vec<(Held, Done)>
where
    F: FnMut(Option<String>, u64) -> Fut,
    Fut: Future<Output = anyhow::Result<()>>,
{
    failed.retain(|(repo, iid), _| due.iter().any(|(h, _)| &h.repo == repo && h.iid == *iid));
    let mut out = Vec::new();
    for (h, outcome) in due {
        let name = format!("{}!{}", h.repo.as_deref().unwrap_or_default(), h.iid);
        if outcome != Outcome::Requeue {
            tracing::info!("queue hold: {name} no longer held");
            out.push((h, Done::Dropped));
            continue;
        }
        let key = (h.repo.clone(), h.iid);
        if failed.get(&key).is_some_and(|at| now.duration_since(*at) < RETRY) {
            continue;
        }
        match requeue(h.repo.clone(), h.iid).await {
            Ok(()) => {
                tracing::info!("queue hold: {name} back in the merge queue");
                failed.remove(&key);
                out.push((h, Done::Requeued));
            }
            Err(e) => {
                tracing::warn!("queue hold: {name} not put back in the merge queue, still held (tried again in {} min): {e:#}", RETRY.as_secs() / 60);
                failed.insert(key, now);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(iid: u64, on: u64) -> Held {
        Held { repo: None, iid, on_repo: None, on_iid: on, at: chrono::Utc::now() }
    }

    /// The forge refused the requeue: the MR stays held (not left out of the queue with a log line
    /// only), tried again later, its hold dropped once it is back; one with nothing to wait for is
    /// dropped at once.
    #[tokio::test]
    async fn a_failed_requeue_keeps_the_hold_until_it_goes_through() {
        let mut failed = HashMap::new();
        let t0 = Instant::now();
        let calls = &std::cell::Cell::new(0);
        let answer = |ok: bool| {
            move |_: Option<String>, _: u64| {
                calls.set(calls.get() + 1);
                async move { if ok { Ok(()) } else { Err(anyhow::anyhow!("403 Forbidden")) } }
            }
        };
        let iids = |done: Vec<(Held, Done)>| done.into_iter().map(|(h, d)| (h.iid, d)).collect::<Vec<_>>();
        let due = || vec![(held(1, 2), Outcome::Requeue), (held(3, 4), Outcome::Drop)];
        assert_eq!(iids(settle(due(), &mut failed, t0, answer(false)).await), [(3, Done::Dropped)], "!1 kept");
        // Soon after: not asked again.
        let due = || vec![(held(1, 2), Outcome::Requeue)];
        assert!(settle(due(), &mut failed, t0 + Duration::from_secs(10), answer(true)).await.is_empty());
        assert_eq!(calls.get(), 1);
        assert_eq!(iids(settle(due(), &mut failed, t0 + RETRY, answer(true)).await), [(1, Done::Requeued)]);
        assert!(failed.is_empty());
        assert_eq!(calls.get(), 2);
    }

    /// A hold dropped meanwhile (Forget): its failure forgotten with it.
    #[tokio::test]
    async fn a_hold_no_longer_due_is_forgotten() {
        let mut failed = HashMap::from([((None, 1), Instant::now())]);
        settle(Vec::new(), &mut failed, Instant::now(), |_, _| async { Ok(()) }).await;
        assert!(failed.is_empty());
    }
}
