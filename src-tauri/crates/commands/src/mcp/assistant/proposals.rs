//! The assistant's proposals waiting for the user's click: each call that proposed waits for its
//! card's answer (`answer`), or says it still waits (`assistant_wait`); the cards are in the
//! snapshot. Process-wide: a proposal belongs to the MCP connection that made it, not to a profile.

use super::*;

/// How long a proposal's call waits for the click before it says it still waits (`assistant_wait`).
const WAIT: std::time::Duration = std::time::Duration::from_secs(240);
/// A card still waiting this long wakes the phone (`[remote] assistant_push`): one clicked at the
/// desk at once never does.
const CARD_PUSH_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// A proposal and the call waiting for its answer.
struct Pending {
    view: AssistantProposal,
    client: u64,
    reply: Option<oneshot::Sender<Value>>,
    answered: Option<Value>,
}

static PENDING: LazyLock<Mutex<Vec<Pending>>> = LazyLock::new(Default::default);
static NEXT: AtomicU64 = AtomicU64::new(1);

/// The standing order a card proposes, still waiting for its click: the window accepts this one,
/// never one it would send.
pub fn standing_of(id: u64) -> Option<standing::Spec> {
    PENDING.lock().unwrap().iter().find(|p| p.view.id == id && p.answered.is_none()).and_then(|p| p.view.standing.clone())
}

pub(super) fn proposal(ask: &Ask<'_>, action: ProposalAction, repo: Option<String>, title: String, text: String, why: Option<String>) -> AssistantProposal {
    AssistantProposal { id: NEXT.fetch_add(1, Ordering::SeqCst), action, agent: ask.agent.clone(), at: Utc::now(), repo, title, text, ticket_type: None, launch: None, ticket: None, source: None, fact_kind: None, standing: None, why: why.unwrap_or_default() }
}

pub(super) async fn propose(ask: &Ask<'_>, p: AssistantProposal) -> Result<Value> {
    let id = p.id;
    let title = if p.title.trim().is_empty() { p.text.lines().next().unwrap_or_default().to_string() } else { p.title.clone() };
    let (tx, rx) = oneshot::channel();
    PENDING.lock().unwrap().push(Pending { view: p, client: ask.client, reply: Some(tx), answered: None });
    publish(ask.state);
    // Still waiting in a minute: the phone is told (not clicked at the desk meanwhile).
    let state = ask.state.clone();
    prism_base::rt::spawn(async move {
        tokio::time::sleep(CARD_PUSH_AFTER).await;
        if waits(id) {
            let text = prism_base::tr!("A card waits for your click: {title}", title = title);
            state.remote.assistant(&text, true).await;
        }
    });
    await_answer(id, rx).await
}

/// The proposal still waits for its click.
fn waits(id: u64) -> bool {
    PENDING.lock().unwrap().iter().any(|p| p.view.id == id && p.answered.is_none())
}

async fn await_answer(id: u64, rx: oneshot::Receiver<Value>) -> Result<Value> {
    match tokio::time::timeout(WAIT, rx).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(_)) => Ok(json!({ "status": "dropped", "id": id })),
        Err(_) => Ok(json!({ "status": "waiting", "id": id, "note": "still waiting for the user's click: call assistant_wait with this id to keep waiting" })),
    }
}

/// Waits again for a proposal of the connection `client`'s, or gives the answer already there:
/// another connection's is not its to wait for nor to read.
pub(super) async fn wait(client: u64, id: u64) -> Result<Value> {
    let rx = {
        let mut list = PENDING.lock().unwrap();
        let p = list.iter_mut().find(|p| p.view.id == id && p.client == client).context("no such proposal (answered and read already, or gone)")?;
        if let Some(a) = p.answered.take() {
            list.retain(|p| p.view.id != id);
            return Ok(a);
        }
        let (tx, rx) = oneshot::channel();
        p.reply = Some(tx);
        rx
    };
    await_answer(id, rx).await
}

fn publish(state: &AppState) {
    let proposals: Vec<AssistantProposal> = PENDING.lock().unwrap().iter().filter(|p| p.answered.is_none()).map(|p| p.view.clone()).collect();
    state.hub.update(|s| {
        let changed = s.assistant.proposals != proposals;
        s.assistant.proposals = proposals.clone();
        changed
    });
}

/// The connection `client` came by is gone: its proposals with it.
pub fn gone(state: &AppState, client: u64) {
    let removed = {
        let mut list = PENDING.lock().unwrap();
        let before = list.len();
        list.retain(|p| p.client != client);
        list.len() != before
    };
    if removed {
        publish(state);
    }
}

/// The user's answer to a proposal, from its card: `status` (`created`, `launched`, `added`,
/// `remembered`, `written`, `dismissed`, `modified`…) and what goes back with it (a ticket's key,
/// an agent's id, a reason, the text as changed). The assistant's waiting call gets it.
pub fn answer(state: &AppState, id: u64, status: &str, detail: Value) -> Result<()> {
    ensure!(!status.trim().is_empty(), "no status");
    let mut answer = json!({ "status": status.trim() });
    if let Value::Object(extra) = detail {
        for (k, v) in extra {
            if k != "status" && !v.is_null() {
                answer[k] = v;
            }
        }
    }
    let mut list = PENDING.lock().unwrap();
    let i = list.iter().position(|p| p.view.id == id && p.answered.is_none()).context("no such proposal (answered already, or its conversation ended)")?;
    match list[i].reply.take().map(|tx| tx.send(answer.clone())) {
        Some(Ok(())) => {
            list.remove(i);
        }
        _ => list[i].answered = Some(answer),
    }
    drop(list);
    publish(state);
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A card's answer goes to the connection that proposed it only.
    #[tokio::test]
    async fn a_proposal_is_its_connections_to_wait_for() {
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        let view = AssistantProposal { id, action: ProposalAction::Note, agent: None, at: Utc::now(), repo: None, title: "t".into(), text: String::new(), ticket_type: None, launch: None, ticket: None, source: None, fact_kind: None, standing: None, why: String::new() };
        PENDING.lock().unwrap().push(Pending { view, client: 1, reply: None, answered: Some(json!({ "status": "written" })) });
        let refused = wait(2, id).await.unwrap_err();
        assert!(refused.to_string().contains("no such proposal"), "{refused}");
        assert_eq!(wait(1, id).await.unwrap()["status"], "written");
        assert!(!PENDING.lock().unwrap().iter().any(|p| p.view.id == id), "read: gone");
    }
}
