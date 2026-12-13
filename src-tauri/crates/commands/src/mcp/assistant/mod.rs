//! Prism's assistant's tools, the running Prism's end (`prism mcp` in an assistant's
//! conversation, `PRISM_ASSISTANT`): what it reads of Prism (the repositories it may see, the
//! tickets, MRs, agents, sprint, its memory), its read-only exploration of a repository, and its
//! proposals — a ticket, an agent, a note, a repository, a fact — each waiting for the user's click
//! in its Chat (`answer`). Nothing of a repository out of its reach (`[[repos]] assistant = false`)
//! is listed, read nor remembered.

use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, LazyLock, Mutex,
};

use anyhow::{bail, ensure, Context, Result};
use chrono::Utc;
use prism_core::assistant::{self as core, standing, told, AssistantProposal, Fact, FactKind, ProposalAction};
use prism_core::config::Config;
use serde_json::{json, Value};
use tokio::sync::oneshot;

use crate::app::AppState;

mod proposals;
mod tools;

pub use proposals::{answer, gone, standing_of};
use proposals::{proposal, propose, wait};
pub use tools::{tools, INSTRUCTIONS};

/// The state a request is answered in.
pub struct Ask<'a> {
    pub state: &'a Arc<AppState>,
    pub cfg: &'a Config,
    pub client: u64,
    pub agent: Option<String>,
}

/// One of the assistant's methods (`assistant_…`).
pub async fn handle(ask: Ask<'_>, method: &str, params: Value) -> Result<Value> {
    ensure!(ask.cfg.agents.assistant.enabled, "[agents.assistant] enabled is off in this Prism");
    // The state, read by the arms that need it only.
    let snap = || ask.state.hub.subscribe().borrow().clone();
    // Its tools answer its own conversations only: not any agent given Prism's MCP server.
    let mine = ask.agent.as_deref().is_some_and(|a| ask.state.agents.is_assistant(a));
    ensure!(mine, "these tools are the assistant's: ask Prism from its palette (« Ask Prism »)");
    let s = |k: &str| params.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let cfg = ask.cfg;
    match method {
        "assistant_repos" => Ok(repos(cfg, &snap())),
        "assistant_find_repo" => {
            let text = s("text").context("text")?;
            // Its memory read once for both.
            let facts = core::visible_facts(cfg);
            let found = core::find_repo_in(cfg, &text, &facts);
            let remembered: Vec<Value> = core::remembered_in(&text, facts).into_iter().map(|f| json!({ "id": f.id, "kind": f.kind, "text": f.text })).collect();
            let excluded = core::excluded_in(cfg, &text);
            let mut out = json!({ "candidates": found, "remembered": remembered });
            if let Some(r) = excluded {
                out["out_of_reach"] = json!(format!("the request names {r}, a repository out of your reach: say you have no access to it, nothing more"));
            }
            if found.is_empty() {
                out["note"] = json!("no repository fits: ask the user which one, or propose to add it (assistant_propose_repo)");
            } else if found.len() > 1 && found[0].score - found[1].score < 0.15 {
                out["note"] = json!("several repositories fit as well: ask the user which one, never guess");
            }
            Ok(out)
        }
        "assistant_ticket" => {
            let id = s("id").context("id")?;
            let view = ask.state.tracker().ticket(&id).await?;
            let v = serde_json::to_value(&view)?;
            let text = format!("{} {}", view.name, view.description);
            if let Some(r) = core::excluded_in(cfg, &text) {
                bail!("this ticket is about {r}, a repository out of your reach: it may not be read");
            }
            // Its repository as the tracker files it, which its text may not name.
            let filed = ask.state.tracker().search(&view.id).await.unwrap_or_default().into_iter().find(|t| t.id.eq_ignore_ascii_case(&view.id)).and_then(|t| t.repo);
            if let Some(r) = filed.filter(|r| !visible(cfg, r)) {
                bail!("this ticket is about {r}, a repository out of your reach: it may not be read");
            }
            Ok(pick(&v, &["id", "name", "status", "task_type", "priority", "assignees", "tags", "list", "parent", "url", "description"]))
        }
        "assistant_search_tickets" => {
            let text = s("text").context("text")?;
            let found = ask.state.tracker().search(&text).await?;
            let list: Vec<Value> = found
                .iter()
                .filter(|t| t.repo.as_deref().is_none_or(|r| visible(cfg, r)) && core::excluded_in(cfg, &t.name).is_none())
                .map(|t| json!({ "id": t.id, "name": t.name, "status": t.status, "closed": t.closed, "url": t.url, "repo": t.repo }))
                .collect();
            Ok(json!({ "tickets": list, "note": if list.is_empty() { "nothing found: try other words" } else { "" } }))
        }
        "assistant_agents" => Ok(agents(cfg, &snap())),
        "assistant_mrs" => {
            let repo = s("repo");
            if let Some(r) = &repo {
                core::repo(cfg, r)?;
            }
            let list: Vec<Value> = snap()
                .merge_requests
                .iter()
                .filter(|m| m.repo.as_deref().is_none_or(|r| visible(cfg, r)))
                .filter(|m| repo.as_deref().is_none_or(|r| m.repo.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(r))))
                .map(|m| json!({ "repo": m.repo, "iid": m.iid, "title": m.title, "url": m.url, "state": m.state, "draft": m.draft, "branch": m.source_branch, "ticket": m.ticket, "author": m.author_name, "approved_by": m.approved_by, "reviewers": m.reviewers }))
                .collect();
            Ok(json!({ "merge_requests": list }))
        }
        "assistant_sprint" => {
            let snap = snap();
            let Some(sprint) = &snap.sprint else { return Ok(json!({ "sprint": null, "note": "no sprint read (no tracker, or not yet)" })) };
            let me = snap.tracker_me.as_ref().map(|p| p.name.clone());
            let tickets: Vec<Value> = sprint
                .tickets
                .iter()
                .filter(|t| t.repo.as_deref().is_none_or(|r| visible(cfg, r)) && core::excluded_in(cfg, &t.name).is_none())
                .map(|t| json!({ "id": t.id, "name": t.name, "status": t.status, "closed": t.closed, "mine": me.as_ref().is_some_and(|m| t.assignees.iter().any(|a| &a.name == m)), "repo": t.repo }))
                .collect();
            Ok(json!({ "name": sprint.name, "start": sprint.start, "end": sprint.end, "url": sprint.url, "boards": sprint.boards.iter().map(|b| &b.name).collect::<Vec<_>>(), "tickets": tickets }))
        }
        "assistant_memory" => match s("id") {
            Some(id) => {
                let f = core::visible_facts(cfg).into_iter().find(|f| f.id == id.trim_end_matches(".md")).context("no such fact: see the index")?;
                Ok(json!({ "id": f.id, "kind": f.kind, "text": f.text, "source": f.source, "at": f.at }))
            }
            None => Ok(json!(core::index_text(cfg))),
        },
        "assistant_remember" => {
            let fact = Fact { kind: s("kind").map(|k| FactKind::parse(&k)).unwrap_or_default(), text: s("text").context("text")?, source: s("source").unwrap_or_else(|| "« remember that… »".into()), ..Default::default() };
            let saved = core::save(cfg, fact)?;
            refresh_home(ask.state, cfg);
            Ok(json!({ "status": "remembered", "id": saved.id }))
        }
        "assistant_forget" => {
            core::forget(cfg, &s("id").context("id")?)?;
            refresh_home(ask.state, cfg);
            Ok(json!({ "status": "forgotten" }))
        }
        "assistant_explore" => {
            let repo = core::repo(cfg, &s("repo").context("repo")?)?.clone();
            let question = s("question").context("question")?;
            let dir = repo.path.as_deref().map(prism_core::config::expand_home).context("this repository has no local clone ([[repos]] path): nothing to explore")?;
            let provider = cfg.agents.assistant.provider.unwrap_or(cfg.agents.provider);
            // Under the CLI's own timeout for a tool (Codex's for Prism's server), past which nobody reads the answer.
            let most = if provider == prism_core::agents::provider::Provider::Codex { prism_core::mcp::CODEX_TOOL_SECONDS - 20 } else { 1800 };
            let limit = std::time::Duration::from_secs(u64::from(cfg.agents.assistant.explore_seconds.clamp(30, most)));
            let answer = ask.state.agents.explore(provider, None, &repo.name, &dir, &question, limit).await?;
            Ok(json!({ "repo": repo.name, "synthesis": answer }))
        }
        "assistant_wait" => wait(ask.client, params.get("id").and_then(Value::as_u64).context("id")?).await,
        "assistant_tell" => {
            let level = match s("level").as_deref() {
                None | Some("info") => told::Level::Info,
                Some("notice") => told::Level::Notice,
                Some(other) => bail!("level: info or notice, not {other}"),
            };
            let line = told::Line { at: Utc::now(), text: s("text").context("text")?, level, source: s("source"), agent: ask.agent.clone() };
            crate::commands::assistant::tell(ask.state, cfg, line).await?;
            Ok(json!({ "status": "told" }))
        }
        "assistant_propose_ticket" => {
            let repo = s("repo");
            if let Some(r) = &repo {
                core::repo(cfg, r)?;
            }
            let p = proposal(&ask, ProposalAction::Ticket, repo, s("title").context("title")?, s("description").unwrap_or_default(), s("why"));
            let p = AssistantProposal { ticket_type: s("type"), ..p };
            propose(&ask, p).await
        }
        "assistant_propose_launch" => {
            let repo = core::repo(cfg, &s("repo").context("repo")?)?.clone();
            let prompt = s("prompt").context("prompt")?;
            let ticket = s("ticket");
            let title = s("title").or_else(|| ticket.clone()).unwrap_or_else(|| prompt.lines().next().unwrap_or("Agent").chars().take(60).collect());
            let worktree = params.get("worktree").and_then(Value::as_bool).unwrap_or(true);
            let kind = s("kind").or_else(|| ticket.as_ref().map(|_| "Implement".to_string()));
            let category = kind.and_then(|k| cfg.agents.kinds.iter().find(|x| x.name.eq_ignore_ascii_case(&k) || x.when.eq_ignore_ascii_case(&k) || x.name.to_lowercase().starts_with(&k.to_lowercase())).map(|x| x.name.clone()));
            ensure!(!worktree || repo.path.is_some(), "{} has no local clone ([[repos]] path): no worktree to launch in", repo.name);
            let then: Vec<prism_core::state::LaunchStep> = params
                .get("then")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(|step| match step.trim().to_lowercase().as_str() {
                    "review" => Some(prism_core::state::LaunchStep { kind: prism_core::state::StepKind::Agent, when: prism_core::state::StepWhen::Ok, command: None, text: None }),
                    "mr" | "draft_mr" => Some(prism_core::state::LaunchStep { kind: prism_core::state::StepKind::Mr, when: prism_core::state::StepWhen::Ok, command: None, text: None }),
                    _ => None,
                })
                .collect();
            // The draft MR before its review, which reads it.
            let mut then = then;
            then.sort_by_key(|s| s.kind != prism_core::state::StepKind::Mr);
            let launch = prism_core::state::LaunchSpec {
                title: title.clone(),
                cwd: if worktree { None } else { repo.path.as_ref().map(|p| p.display().to_string()) },
                prompt: Some(prompt.clone()),
                // Named after its ticket and title, as a ticket's own Implement names it.
                worktree: worktree.then(|| prism_core::state::WorktreeRequest {
                    repo: Some(repo.name.clone()),
                    name: s("branch").or_else(|| ticket.as_ref().map(|t| if title.starts_with(t.as_str()) { title.clone() } else { format!("{t} {title}") })),
                    branch: None,
                    base: s("base"),
                    also: Vec::new(),
                }),
                category,
                then,
                from: None,
                ..Default::default()
            };
            let p = proposal(&ask, ProposalAction::Launch, Some(repo.name.clone()), title, prompt, s("why"));
            propose(&ask, AssistantProposal { launch: Some(launch), ticket, ..p }).await
        }
        "assistant_propose_note" => {
            let repo = s("repo");
            if let Some(r) = &repo {
                core::repo(cfg, r)?;
            }
            let text = s("text").context("text")?;
            let title = s("title").unwrap_or_else(|| text.lines().next().unwrap_or_default().chars().take(60).collect());
            let p = proposal(&ask, ProposalAction::Note, repo, title, text, s("why"));
            propose(&ask, p).await
        }
        "assistant_propose_repo" => {
            let source = s("source").context("source")?;
            let name = s("name").unwrap_or_else(|| source.trim_end_matches('/').trim_end_matches(".git").rsplit(['/', ':']).next().unwrap_or(&source).to_string());
            ensure!(!cfg.repos.iter().any(|r| r.name.eq_ignore_ascii_case(&name)), "a repository named {name} is configured already (or out of your reach)");
            let p = proposal(&ask, ProposalAction::Repo, Some(name.clone()), name, s("description").unwrap_or_default(), s("why"));
            propose(&ask, AssistantProposal { source: Some(source), ..p }).await
        }
        "assistant_propose_memory" => {
            let text = s("text").context("text")?;
            if let Some(r) = core::excluded_in(cfg, &text) {
                bail!("{r} is out of your reach: nothing of it is remembered");
            }
            let kind = s("kind").map(|k| FactKind::parse(&k)).unwrap_or_default();
            let p = proposal(&ask, ProposalAction::Memory, None, String::new(), text, s("why"));
            propose(&ask, AssistantProposal { fact_kind: Some(kind), ..p }).await
        }
        "assistant_standing" => {
            let all = standing::load(cfg);
            Ok(json!({ "orders": all.orders.iter().map(|o| json!({ "id": o.id, "title": o.spec.title, "trigger": o.spec.trigger, "action": o.spec.action, "end": o.spec.end, "paused": o.paused, "runs": o.runs, "last_run": o.last_run, "last_note": o.last_note, "ended": o.ended })).collect::<Vec<_>>() }))
        }
        "assistant_propose_standing" => {
            let spec = standing_spec(cfg, &params)?;
            standing::check(cfg, &spec)?;
            let p = proposal(&ask, ProposalAction::Standing, None, spec.title.clone(), String::new(), s("why"));
            propose(&ask, AssistantProposal { standing: Some(spec), ..p }).await
        }
        other => bail!("no method {other}"),
    }
}

/// A repository the assistant may see (by name; unknown names are not refused here).
fn visible(cfg: &Config, name: &str) -> bool {
    cfg.repos.iter().find(|r| r.name.eq_ignore_ascii_case(name)).is_none_or(|r| r.assistant)
}

/// Some keys of an object.
fn pick(v: &Value, keys: &[&str]) -> Value {
    let mut out = serde_json::Map::new();
    for k in keys {
        if let Some(x) = v.get(*k).filter(|x| !x.is_null()) {
            out.insert((*k).to_string(), x.clone());
        }
    }
    Value::Object(out)
}

fn repos(cfg: &Config, snap: &prism_core::state::Snapshot) -> Value {
    let list: Vec<Value> = core::visible(cfg)
        .iter()
        .map(|r| {
            let (main, _, base) = cfg.branches(r);
            json!({
                "name": r.name,
                "aliases": r.aliases,
                "description": r.description,
                "path": r.path,
                "project": r.project,
                "forge": r.forge.unwrap_or(cfg.forge.provider),
                "worktrees": r.worktrees || r.primary,
                "main_branch": main,
                "worktree_base": base,
                "agent": r.agent,
            })
        })
        .collect();
    let boards: Vec<&String> = snap.sprint.iter().flat_map(|s| s.boards.iter().map(|b| &b.name)).collect();
    json!({
        "repositories": list,
        "tracker": { "provider": cfg.tracker.provider, "ticket_prefix": cfg.tracker.ticket_prefix, "boards": boards, "sprint": snap.sprint.as_ref().map(|s| &s.name) },
        "note": "a ticket is created on the tracker's boards, whatever the repository: name the repository in its description",
    })
}

fn agents(cfg: &Config, snap: &prism_core::state::Snapshot) -> Value {
    let list: Vec<Value> = snap
        .agents
        .iter()
        .filter(|a| !a.launch.as_ref().is_some_and(|l| l.assistant))
        .filter(|a| [Some(a.cwd.as_str()), a.worktree.as_deref()].into_iter().flatten().all(|dir| snap.repo_of_dir(dir).is_none_or(|r| visible(cfg, &r))))
        .map(|a| json!({ "id": a.id, "title": a.title, "status": a.status, "kind": a.category, "folder": a.worktree.as_deref().unwrap_or(&a.cwd), "branch": a.branch, "ticket": a.ticket, "since": a.created_at }))
        .collect();
    json!({ "agents": list })
}

/// A standing order as `assistant_propose_standing` gives it: `trigger` and `end` as kept, `action`
/// simpler for a launch (`repo`, `prompt`, `title`, `kind`: always a new worktree).
fn standing_spec(cfg: &Config, params: &Value) -> Result<standing::Spec> {
    let title = params.get("title").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).context("title")?.to_string();
    let trigger: standing::Trigger = serde_json::from_value(params.get("trigger").cloned().context("trigger")?).context("trigger: mr_merged, pipeline_failed, agent_done or schedule")?;
    let end: standing::End = params.get("end").cloned().map(serde_json::from_value).transpose().context("end: times, until")?.unwrap_or_default();
    let a = params.get("action").context("action")?;
    let field = |k: &str| a.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let action = match field("kind").as_deref() {
        Some("tell") => standing::Action::Tell { text: field("text").context("action.text")? },
        Some("ask") => standing::Action::Ask { text: field("text").context("action.text")? },
        Some("retry_pipeline") => standing::Action::RetryPipeline,
        Some("launch") => {
            let repo = core::repo(cfg, &field("repo").context("action.repo")?)?.name.clone();
            let prompt = field("prompt").context("action.prompt")?;
            let name = field("title").unwrap_or_else(|| title.clone());
            let category = field("agent_kind").and_then(|k| cfg.agents.kinds.iter().find(|x| x.name.eq_ignore_ascii_case(&k) || x.name.to_lowercase().starts_with(&k.to_lowercase())).map(|x| x.name.clone()));
            standing::Action::Launch {
                launch: Box::new(prism_core::state::LaunchSpec {
                    title: name.clone(),
                    prompt: Some(prompt),
                    worktree: Some(prism_core::state::WorktreeRequest { repo: Some(repo), name: Some(name), branch: None, base: field("base"), also: Vec::new() }),
                    category,
                    ..Default::default()
                }),
            }
        }
        Some(other) => bail!("action.kind: tell, ask, retry_pipeline or launch, not {other} (merging, pushing, deleting, deploying or writing in a tracker stay cards)"),
        None => bail!("action.kind"),
    };
    Ok(standing::Spec::new(title, trigger, action, end))
}

/// Its folder written again (its instructions name its memory and the repositories): after a
/// fact, a change of the config.
/// Not before its first conversation.
pub fn refresh_home(state: &AppState, cfg: &Config) {
    if !core::dir(cfg).is_dir() {
        return;
    }
    let name = state.hub.subscribe().borrow().assistant.name.clone();
    if let Err(e) = core::write_home(cfg, &name) {
        tracing::warn!("assistant: its folder not written: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        toml::from_str(
            r#"
            [[repos]]
            name = "shop"
            aliases = ["the front"]

            [[repos]]
            name = "payroll"
            assistant = false
            "#,
        )
        .unwrap()
    }

    #[test]
    fn visible_hides_the_repositories_out_of_reach_only() {
        let cfg = cfg();
        assert!(visible(&cfg, "shop"));
        assert!(visible(&cfg, "SHOP"), "names compared without case");
        assert!(!visible(&cfg, "payroll"));
        assert!(!visible(&cfg, "Payroll"));
        assert!(visible(&cfg, "unknown"), "an unknown name is not refused here");
    }

    #[test]
    fn pick_keeps_the_keys_asked_and_set() {
        let v = json!({ "id": "SHOP-1", "name": "Cart", "status": null, "secret": "x" });
        assert_eq!(pick(&v, &["id", "name", "status", "missing"]), json!({ "id": "SHOP-1", "name": "Cart" }));
        assert_eq!(pick(&json!("text"), &["id"]), json!({}));
    }

    #[test]
    fn repos_lists_the_visible_ones() {
        let out = repos(&cfg(), &prism_core::state::Snapshot::default());
        let names: Vec<&str> = out["repositories"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["shop"]);
        assert_eq!(out["repositories"][0]["aliases"][0], "the front");
        assert!(out["tracker"]["sprint"].is_null(), "no sprint read");
    }

    #[test]
    fn tools_are_named_once_and_require_what_they_declare() {
        let tools = tools();
        let tools = tools.as_array().unwrap();
        let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.iter().all(|n| n.starts_with("assistant_")));
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "a tool named twice");
        for t in tools {
            let schema = &t["inputSchema"];
            assert_eq!(schema["type"], "object", "{}", t["name"]);
            for r in schema["required"].as_array().unwrap() {
                assert!(schema["properties"].get(r.as_str().unwrap()).is_some(), "{} requires {r}, not among its properties", t["name"]);
            }
            assert!(!t["description"].as_str().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn waiting_for_an_unknown_proposal_is_refused() {
        let err = wait(1, u64::MAX).await.unwrap_err();
        assert!(err.to_string().contains("no such proposal"), "{err}");
    }
}
