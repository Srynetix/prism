//! The snapshot as a phone (and the window) gets it: filtered on the computer for a phone (what it may
//! not see is never sent), then as changes to the last one sent.

use prism_core::state::ErrorCategory;
use serde_json::{Map, Value};

/// The snapshot's JSON without what stays on the computer: the remote's own state (its pairing token),
/// Prism's own warnings and errors (paths, hosts, a mail's error), the mail unless `[remote]
/// mail` lets it out (its error's alert with it), and of the custom blocks those kept on the computer (`remote = false`) and their alerts,
/// everyone's declaration, error output (it may hold a secret) and diff; a routine's diff waiting
/// for trust; of an agent's proposal (`mcp`), the config it would write, its diff and its test's
/// output: answered on the computer only.
pub fn filter(mut snap: Value, mail: bool) -> Value {
    if let Some(obj) = snap.as_object_mut() {
        obj.remove("remote");
        obj.remove("problems");
        if let Some(custom) = obj.get_mut("blocks").and_then(|b| b.get_mut("custom_blocks")) {
            // Their alerts too.
            let kept: Vec<Value> = custom.get("blocks").and_then(Value::as_array).into_iter().flatten().filter(|b| b.get("remote").and_then(Value::as_bool) == Some(false)).filter_map(|b| b.get("id").cloned()).collect();
            custom_blocks(custom);
            if let Some(alerts) = obj.get_mut("alerts").and_then(Value::as_array_mut) {
                alerts.retain(|a| !(a.get("block").and_then(Value::as_str) == Some("custom_blocks") && a.get("item").is_some_and(|i| kept.contains(i))));
            }
        }
        // A routine waiting for trust: trusted on the computer only, where its diff is read.
        for r in obj.get_mut("routines").and_then(|r| r.get_mut("routines")).and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(p) = r.get_mut("pending").and_then(Value::as_object_mut) {
                p.remove("diff");
                p.remove("agents");
            }
        }
        for p in obj.get_mut("mcp").and_then(|m| m.get_mut("proposals")).and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(p) = p.as_object_mut() {
                p.retain(|k, _| ["id", "kind", "client", "agent", "why", "at", "block"].contains(&k.as_str()));
            }
        }
        if !mail {
            obj.insert("mail".into(), Value::Null);
            if let Some(errors) = obj.get_mut("errors").and_then(Value::as_object_mut) {
                errors.remove("mail");
            }
            // The alert the core made of its error, which says it too.
            if let Some(alerts) = obj.get_mut("alerts").and_then(Value::as_array_mut) {
                alerts.retain(|a| !((a.get("rule").and_then(Value::as_str) == Some("source") || a.get("kind").and_then(Value::as_str) == Some("Source")) && a.get("item").and_then(Value::as_str) == Some("mail")));
            }
        }
    }
    snap
}

fn custom_blocks(state: &mut Value) {
    let Some(blocks) = state.get_mut("blocks").and_then(Value::as_array_mut) else { return };
    blocks.retain(|b| b.get("remote").and_then(Value::as_bool) != Some(false));
    for b in blocks.iter_mut().filter_map(Value::as_object_mut) {
        b.remove("def");
        b.remove("stderr");
        if let Some(p) = b.get_mut("pending").and_then(Value::as_object_mut) {
            p.remove("diff");
        }
    }
}

/// One change: the value now at `path`, or the key removed (`delete`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Change {
    pub path: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub delete: bool,
}

/// What changed from `old` to `new`: objects compared key by key, arrays of the same length item
/// by item (the index as the path's key: an agent's status changed is that agent, not all of
/// them, a day of Tokens is that day, not the year), anything else replaced whole.
pub fn diff(old: &Value, new: &Value) -> Vec<Change> {
    let mut out = Vec::new();
    walk(&mut Vec::new(), old, new, &mut out);
    out
}

fn walk(path: &mut Vec<String>, old: &Value, new: &Value, out: &mut Vec<Change>) {
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => objects(path, a, b, out),
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() && !a.is_empty() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                path.push(i.to_string());
                walk(path, x, y, out);
                path.pop();
            }
        }
        _ if old == new => {}
        _ => out.push(Change { path: path.clone(), value: Some(new.clone()), delete: false }),
    }
}

fn objects(path: &mut Vec<String>, a: &Map<String, Value>, b: &Map<String, Value>, out: &mut Vec<Change>) {
    for key in a.keys().filter(|k| !b.contains_key(*k)) {
        let mut p = path.clone();
        p.push(key.clone());
        out.push(Change { path: p, value: None, delete: true });
    }
    for (key, value) in b {
        path.push(key.clone());
        match a.get(key) {
            Some(old) => walk(path, old, value, out),
            None => out.push(Change { path: path.clone(), value: Some(value.clone()), delete: false }),
        }
        path.pop();
    }
}

/// Where an agent's API error sits in the snapshot: `agents[*].failure`.
const FAILURE: [&str; 3] = ["agents", "*", "failure"];

/// An older machine's agents' API errors (its Prism from before `AgentFailure.category`) sorted here
/// as this Prism sorts them (`ErrorCategory::of` their kind): its window reads their category and
/// `resumable` (Resume, the error's words), not their kind. In its whole snapshot and in its
/// changes; an error that has them is left as it came.
pub fn sort_older_failures(msg: &mut Value) {
    match msg.get("t").and_then(Value::as_str) {
        Some("snapshot") => {
            if let Some(snap) = msg.get_mut("value") {
                failures_under(&[], snap);
            }
        }
        Some("changes") => {
            let Some(changes) = msg.get_mut("changes").and_then(Value::as_array_mut) else { return };
            let path_of = |c: &Value| -> Vec<String> { c.get("path").and_then(Value::as_array).into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect() };
            let mut more = Vec::new();
            for c in changes.iter() {
                // Its kind alone changed: an older machine says nothing of its category.
                let path = path_of(c);
                let Some(kind) = c.get("value").and_then(Value::as_str).filter(|_| path.len() == 4 && path[3] == "kind" && under(&path[..3])) else { continue };
                let sibling = |key: &str| [&path[..3], &[key.to_string()]].concat();
                if changes.iter().any(|o| path_of(o) == sibling("category")) {
                    continue;
                }
                let category = ErrorCategory::of(kind);
                more.push(serde_json::json!({ "path": sibling("category"), "value": category }));
                more.push(serde_json::json!({ "path": sibling("resumable"), "value": category.resumable() }));
            }
            for c in changes.iter_mut() {
                let path = path_of(c);
                if let Some(v) = c.get_mut("value") {
                    failures_under(&path, v);
                }
            }
            changes.extend(more);
        }
        _ => {}
    }
}

/// `path` on the way to an agent's API error, or at it (`FAILURE`).
fn under(path: &[String]) -> bool {
    path.len() <= FAILURE.len() && path.iter().zip(FAILURE).all(|(p, at)| at == "*" || p == at)
}

/// The API errors in `v`, the value at `path`, sorted where they have no category.
fn failures_under(path: &[String], v: &mut Value) {
    if under(path) {
        sort_in(&FAILURE[path.len()..], v);
    }
}

fn sort_in(rest: &[&str], v: &mut Value) {
    match rest.split_first() {
        None => {
            if let Some(f) = v.as_object_mut().filter(|f| !f.contains_key("category")) {
                let category = ErrorCategory::of(f.get("kind").and_then(Value::as_str).unwrap_or("unknown"));
                f.insert("category".into(), serde_json::json!(category));
                f.insert("resumable".into(), Value::Bool(category.resumable()));
            }
        }
        Some((&"*", rest)) => v.as_array_mut().into_iter().flatten().for_each(|x| sort_in(rest, x)),
        Some((key, rest)) => {
            if let Some(x) = v.get_mut(*key) {
                sort_in(rest, x);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What the page does with the changes (`remote/live.ts`), to check the round trip.
    fn apply(mut v: Value, changes: &[Change]) -> Value {
        for c in changes {
            let Some((last, parents)) = c.path.split_last() else {
                v = c.value.clone().unwrap();
                continue;
            };
            let mut at = &mut v;
            for p in parents {
                at = match at {
                    Value::Array(a) => &mut a[p.parse::<usize>().unwrap()],
                    _ => at.as_object_mut().unwrap().entry(p.clone()).or_insert(json!({})),
                };
            }
            if let Value::Array(a) = at {
                a[last.parse::<usize>().unwrap()] = c.value.clone().unwrap();
                continue;
            }
            let obj = at.as_object_mut().unwrap();
            if c.delete {
                obj.remove(last);
            } else {
                obj.insert(last.clone(), c.value.clone().unwrap());
            }
        }
        v
    }

    #[test]
    fn changes_rebuild_the_new_snapshot_nulls_included() {
        let old = json!({ "usage": { "pct": 10 }, "agents": [1, 2], "errors": { "gitlab": "x" }, "tracker": "clickup", "same": { "a": 1 } });
        let new = json!({ "usage": null, "agents": [1, 2, 3], "errors": {}, "tracker": "clickup", "same": { "a": 1 }, "sprint": { "n": 4 } });
        let changes = diff(&old, &new);
        assert_eq!(apply(old.clone(), &changes), new);
        assert!(!changes.iter().any(|c| c.path == ["same"] || c.path == ["tracker"]));
        assert!(diff(&new, &new).is_empty());
    }

    #[test]
    fn an_array_of_the_same_length_changes_item_by_item() {
        let old = json!({ "agents": [{ "id": "a", "status": "running" }, { "id": "b", "status": "idle" }], "days": [1, 2, 3] });
        let new = json!({ "agents": [{ "id": "a", "status": "running" }, { "id": "b", "status": "needs_you" }], "days": [1, 2, 4] });
        let changes = diff(&old, &new);
        assert_eq!(changes.iter().map(|c| c.path.join(".")).collect::<Vec<_>>(), ["agents.1.status", "days.2"]);
        assert_eq!(apply(old, &changes), new);
        // Grown or shrunk: replaced whole.
        let longer = json!({ "days": [1, 2, 3, 4] });
        assert_eq!(diff(&json!({ "days": [1, 2, 3] }), &longer)[0].path, ["days"]);
    }

    #[test]
    fn the_mail_error_alert_stays_on_the_computer() {
        // As the core makes it, from the mail's error.
        let mut s = prism_core::state::Snapshot::default();
        s.errors.insert("mail", "imap.example.com: login refused".into());
        s.errors.insert("gitlab", "down".into());
        s.alerts = prism_core::alerts::compute(&s, &Default::default(), chrono::Utc::now());
        let snap = serde_json::to_value(&s).unwrap();
        let texts = |v: &Value| v["alerts"].as_array().unwrap().iter().map(|a| a["text"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(texts(&snap).len(), 2);
        let out = filter(snap.clone(), false);
        assert_eq!(texts(&out), ["gitlab unreachable: down"]);
        assert!(!out.to_string().contains("imap.example.com"));
        assert_eq!(texts(&filter(snap, true)).len(), 2);
    }

    #[test]
    fn the_mail_and_the_pairing_stay_on_the_mac() {
        let snap = json!({ "mail": { "unread": [1] }, "errors": { "mail": "x", "gitlab": "y" }, "remote": { "pairing": { "url": "secret" } }, "problems": [{ "message": "x" }] });
        let out = filter(snap.clone(), false);
        assert_eq!(out, json!({ "mail": null, "errors": { "gitlab": "y" } }));
        assert_eq!(filter(snap, true)["mail"], json!({ "unread": [1] }));
    }

    #[test]
    fn a_phone_gets_no_custom_block_kept_on_the_computer_nor_secrets() {
        let alerts = json!([{ "kind": "Custom blocks", "block": "custom_blocks", "item": "a", "text": "A: x" }, { "kind": "Custom blocks", "block": "custom_blocks", "item": "b", "text": "B: secret" }, { "kind": "CI", "text": "main failed" }]);
        let snap = json!({ "blocks": { "custom_blocks": { "blocks": [{ "id": "a", "remote": true, "def": { "script": "x" }, "stderr": "token=x", "pending": { "diff": [], "reason": "new" } }, { "id": "b", "remote": false }], "errors": [] } }, "alerts": alerts });
        let out = filter(snap, false);
        assert_eq!(out["blocks"]["custom_blocks"], json!({ "blocks": [{ "id": "a", "remote": true, "pending": { "reason": "new" } }], "errors": [] }));
        assert_eq!(out["alerts"].as_array().unwrap().iter().map(|a| a["text"].as_str().unwrap()).collect::<Vec<_>>(), ["A: x", "main failed"], "nor its alerts");
        let snap = json!({ "routines": { "routines": [{ "name": "N", "pending": { "reason": "new", "hash": "h", "diff": ["+ x"], "agents": ["a"] } }], "runs": [] } });
        assert_eq!(filter(snap, false)["routines"]["routines"][0]["pending"], json!({ "reason": "new", "hash": "h" }), "a routine is trusted on the computer");
    }

    #[test]
    fn a_phone_gets_no_proposal_s_config() {
        let snap = json!({ "mcp": { "clients": [], "proposals": [{ "id": 1, "kind": "config", "client": "codex", "why": "w", "at": "t", "text": "[x]\ntoken = 1", "diff": [], "test": { "stderr": "s" }, "warnings": [] }] } });
        assert_eq!(filter(snap, false)["mcp"]["proposals"][0], json!({ "id": 1, "kind": "config", "client": "codex", "why": "w", "at": "t" }));
    }

    #[test]
    fn an_older_machine_s_api_errors_are_sorted_here() {
        let failure = |kind: &str| json!({ "kind": kind, "text": null, "at": "t", "resume_at": null });
        let mut whole = json!({ "t": "snapshot", "value": { "agents": [{ "id": "a", "failure": failure("overloaded") }, { "id": "b", "failure": null }] } });
        sort_older_failures(&mut whole);
        assert_eq!(whole["value"]["agents"][0]["failure"]["category"], "passing");
        assert_eq!(whole["value"]["agents"][0]["failure"]["resumable"], true);
        assert_eq!(whole["value"]["agents"][1]["failure"], Value::Null, "no error, nothing made up");

        let mut changes = json!({ "t": "changes", "changes": [
            { "path": ["agents", "0", "failure"], "value": failure("rate_limit") },
            { "path": ["agents", "1"], "value": { "id": "b", "failure": failure("authentication_failed") } },
            { "path": ["agents", "2", "failure", "kind"], "value": "model_not_found" },
            { "path": ["agents", "3", "title"], "value": "kind" },
        ] });
        sort_older_failures(&mut changes);
        let c = &changes["changes"];
        assert_eq!((c[0]["value"]["category"].as_str(), c[0]["value"]["resumable"].as_bool()), (Some("limit"), Some(false)));
        assert_eq!(c[1]["value"]["failure"]["category"], "login");
        assert_eq!(c[4], json!({ "path": ["agents", "2", "failure", "category"], "value": "model" }), "its kind alone changed");
        assert_eq!(c[5], json!({ "path": ["agents", "2", "failure", "resumable"], "value": false }));
        assert_eq!(c.as_array().unwrap().len(), 6, "an agent's title is no error");

        // A machine as new as this one: its words kept.
        let mut new = json!({ "t": "snapshot", "value": { "agents": [{ "failure": { "kind": "overloaded", "category": "unknown", "resumable": false } }] } });
        sort_older_failures(&mut new);
        assert_eq!(new["value"]["agents"][0]["failure"]["category"], "unknown");
        let mut both = json!({ "t": "changes", "changes": [{ "path": ["agents", "0", "failure", "kind"], "value": "overloaded" }, { "path": ["agents", "0", "failure", "category"], "value": "unknown" }] });
        sort_older_failures(&mut both);
        assert_eq!(both["changes"].as_array().unwrap().len(), 2);
    }
}
