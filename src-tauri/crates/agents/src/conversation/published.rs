//! What an agent published to claude.ai from its session — an artifact (`claude-artifacts`:
//! `create_from_type`, `publish_files`, `publish_version`, `edit_version`) or a Claude Doc (`batch` creating one,
//! `update`) — as Claude Desktop shows them beside the chat. Prism cannot frame claude.ai: it keeps
//! where each was published from (the files on disk, or the Doc's Markdown as created) and its
//! link, so the Chat shows a card and the Web view the page as published from its files.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "Published"))]
pub struct Published {
    /// `page` (an artifact) or `doc` (a Claude Doc).
    #[cfg_attr(feature = "ts", ts(type = "'page' | 'doc'"))]
    pub kind: &'static str,
    /// Its claude.ai link, once an answer gave it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub title: Option<String>,
    /// An artifact's entry file, as last published from disk (absolute): what the Web view shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub file: Option<String>,
    /// Where the Web view shows `file` (`@scratchpad/…` or a path of the agent's folder), set for
    /// an agent; none outside them.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub page: Option<String>,
    /// A Doc's Markdown as created.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub markdown: Option<String>,
    /// Changes made on claude.ai since (`edit_version`, a Doc's updates): its local copy is behind.
    pub changes: u32,
    /// Its version, as the last answer gave it (an artifact).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub version: Option<String>,
    /// The calls that made or changed it, by id: their cards in the Chat find it so.
    pub calls: Vec<String>,
    /// When it was last published or changed (ISO 8601).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub at: Option<String>,
    /// An artifact's slug, a Doc's id: what later calls name it by.
    #[serde(skip)]
    pub key: Option<String>,
    /// The calls counted in `changes`.
    #[serde(skip)]
    edits: Vec<String>,
}

/// A call that publishes or changes something on claude.ai, read from its input.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub kind: &'static str,
    /// The artifact's slug or the Doc's id it names; none when it creates one.
    pub key: Option<String>,
    pub title: Option<String>,
    /// `publish_files`: its entry file (`index.html`, else its only file), absolute.
    pub file: Option<String>,
    /// A Doc created: its Markdown.
    pub markdown: Option<String>,
    /// It changes the published copy only (`edit_version`, a Doc's update): the local one is behind.
    pub edits: bool,
}

/// The call `name` with `input`, when it publishes or changes an artifact or a Claude Doc.
pub fn call(name: &str, input: &Value) -> Option<Call> {
    let s = |v: &Value, p: &str| v.pointer(p).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    let (server, tool) = name.rsplit_once("__")?;
    if server.ends_with("claude-artifacts") {
        let key = s(input, "/slug");
        let title = s(input, "/title");
        return match tool {
            "publish_files" => {
                let files = input.get("files").and_then(Value::as_array)?;
                let path = |f: &Value| s(f, "/path");
                let entry = files.iter().find(|f| s(f, "/as").as_deref() == Some("index.html")).or(if files.len() == 1 { files.first() } else { None });
                let file = entry.and_then(path).filter(|p| p.starts_with('/'));
                // Without an entry (an artifact made from a type: its `project/` files), no page of its own.
                Some(Call { kind: "page", edits: false, key, title, file, markdown: None })
            }
            // Made from a type (a design, a design system, a deck): its link and title come with the answer.
            "create_from_type" => Some(Call { kind: "page", key: None, title, file: None, markdown: None, edits: false }),
            "publish_version" => Some(Call { kind: "page", key, title, file: None, markdown: None, edits: true }),
            "edit_version" => Some(Call { kind: "page", key, title, file: None, markdown: None, edits: true }),
            _ => None,
        };
    }
    if server.ends_with("Claude_Docs") {
        return match tool {
            "batch" => match input.pointer("/container/create") {
                Some(create) => Some(Call { kind: "doc", key: None, title: s(create, "/name"), file: None, markdown: s(create, "/doc/markdown"), edits: false }),
                None => s(input, "/container/id").map(|id| Call { kind: "doc", key: Some(id), title: None, file: None, markdown: None, edits: true }),
            },
            "update" => s(input, "/container/id").map(|id| Call { kind: "doc", key: Some(id), title: None, file: None, markdown: None, edits: true }),
            _ => None,
        };
    }
    None
}

/// What its answer says of it: the JSON at its head (`slug`, `title`, `url`, `version`), and its
/// claude.ai link wherever it is.
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub key: Option<String>,
    pub title: Option<String>,
    pub url: Option<String>,
    pub version: Option<String>,
}

pub fn answer(output: &str) -> Answer {
    let head = serde_json::Deserializer::from_str(output.trim_start()).into_iter::<Value>().next().and_then(Result::ok).unwrap_or(Value::Null);
    let s = |k: &str| head.get(k).and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string()))).filter(|s| !s.is_empty());
    let url = s("url").filter(|u| link(u).as_deref() == Some(u.as_str())).or_else(|| link(output));
    // A Doc created: its id (`created.minted`), which its updates name.
    let minted = head.pointer("/created/minted").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    Answer { key: s("slug").or(minted), title: s("title"), url, version: s("version") }
}

/// The first claude.ai artifact link in `text`.
fn link(text: &str) -> Option<String> {
    const AT: &str = "https://claude.ai/artifact/";
    let start = text.find(AT)?;
    let id: String = text[start + AT.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(80).collect();
    (!id.is_empty()).then(|| format!("{AT}{id}"))
}

/// Folds a call into the list: a new one, or the one it names (by key, then by link).
pub fn apply(list: &mut Vec<Published>, id: &str, at: Option<&str>, c: Call) {
    let found = c.key.as_ref().and_then(|k| list.iter().position(|p| p.key.as_ref() == Some(k)))
        // A Doc's update naming an id no answer gave: the last Doc created whose id is not known.
        .or_else(|| (c.kind == "doc" && c.key.is_some()).then(|| list.iter().rposition(|p| p.kind == "doc" && p.key.is_none())).flatten());
    let p = match found {
        Some(i) => &mut list[i],
        None => {
            list.push(Published { kind: c.kind, key: c.key.clone(), ..Published::default() });
            list.last_mut().unwrap()
        }
    };
    p.calls.push(id.to_string());
    if p.key.is_none() {
        p.key = c.key.clone();
    }
    p.at = at.map(String::from).or(p.at.take());
    if c.title.is_some() {
        p.title = c.title;
    }
    if c.edits {
        p.edits.push(id.to_string());
    } else {
        if c.file.is_some() {
            p.file = c.file;
        }
        if c.markdown.is_some() {
            p.markdown = c.markdown;
        }
        p.edits.clear();
    }
    p.changes = p.edits.len() as u32;
}

/// The call `id` failed: it made or changed nothing; an entry it alone made goes.
pub fn failed(list: &mut Vec<Published>, id: &str) {
    for p in list.iter_mut() {
        p.calls.retain(|c| c != id);
        p.edits.retain(|c| c != id);
        p.changes = p.edits.len() as u32;
    }
    list.retain(|p| !p.calls.is_empty());
}

/// Its answer, to the call `id`: its link, title, key and version. One that turns out to be another
/// already listed (a slug it had not named) is merged into it.
pub fn answered(list: &mut Vec<Published>, id: &str, output: &str) {
    let Some(i) = list.iter().position(|p| p.calls.iter().any(|c| c == id)) else { return };
    let a = answer(output);
    let same = |p: &Published| (a.key.is_some() && p.key == a.key) || (a.url.is_some() && p.url == a.url);
    if let Some(j) = (0..list.len()).find(|&j| j != i && same(&list[j])) {
        let new = list.remove(i);
        let j = if j > i { j - 1 } else { j };
        let old = &mut list[j];
        old.calls.extend(new.calls);
        old.at = new.at.or(old.at.take());
        if new.file.is_some() {
            old.file = new.file;
            old.edits.clear();
        }
        old.edits.extend(new.edits);
        old.changes = old.edits.len() as u32;
        return answered(list, id, output);
    }
    let p = &mut list[i];
    p.key = a.key.or(p.key.take());
    p.title = a.title.or(p.title.take());
    p.url = a.url.or(p.url.take());
    p.version = a.version.or(p.version.take());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn follows_an_artifact_published_from_its_files_then_edited() {
        let mut list = Vec::new();
        let first = call("mcp__claude-artifacts__publish_files", &json!({ "title": "Report", "files": [{ "as": "style.css", "path": "/tmp/s/style.css" }, { "as": "index.html", "path": "/tmp/s/index.html" }] })).unwrap();
        assert_eq!((first.file.as_deref(), first.edits), (Some("/tmp/s/index.html"), false));
        apply(&mut list, "c1", Some("2026-12-23T10:00:00Z"), first);
        answered(&mut list, "c1", "{\"slug\":\"5e0c-77aa\",\"title\":\"Report\",\"url\":\"https://claude.ai/artifact/AbC12\",\"version\":\"v1\"}\nPublished. Open https://claude.ai/artifact/AbC12");
        apply(&mut list, "c2", None, call("mcp__claude-artifacts__edit_version", &json!({ "slug": "5e0c-77aa", "edits": [] })).unwrap());
        answered(&mut list, "c2", "{\"slug\":\"5e0c-77aa\",\"version\":\"v2\"} done");
        assert_eq!(list.len(), 1);
        let p = &list[0];
        assert_eq!((p.url.as_deref(), p.title.as_deref(), p.version.as_deref(), p.changes, p.calls.len()), (Some("https://claude.ai/artifact/AbC12"), Some("Report"), Some("v2"), 1, 2));
        // Published again from its files: up to date.
        apply(&mut list, "c3", None, call("mcp__claude-artifacts__publish_files", &json!({ "slug": "5e0c-77aa", "files": [{ "as": "index.html", "path": "/tmp/s/index.html" }] })).unwrap());
        assert_eq!((list.len(), list[0].changes), (1, 0));
    }

    #[test]
    fn follows_a_claude_doc_created_then_updated() {
        let mut list = Vec::new();
        let create = json!({ "batch": [], "container": { "kind": "project", "create": { "name": "Plan", "doc": { "markdown": "# Plan" } } } });
        apply(&mut list, "d1", None, call("mcp__claude_ai_Claude_Docs__batch", &create).unwrap());
        answered(&mut list, "d1", "{\"verdict\":\"ok\",\"created\":{\"minted\":\"p-1\"}} The doc: https://claude.ai/artifact/Doc9.");
        apply(&mut list, "d2", None, call("mcp__claude_ai_Claude_Docs__update", &json!({ "container": { "kind": "project", "id": "p-1" }, "payload": {} })).unwrap());
        answered(&mut list, "d2", "{\"verdict\":\"ok\"}");
        assert_eq!(list.len(), 1);
        let p = &list[0];
        assert_eq!((p.kind, p.markdown.as_deref(), p.title.as_deref(), p.changes, p.url.as_deref()), ("doc", Some("# Plan"), Some("Plan"), 1, Some("https://claude.ai/artifact/Doc9")));
        // Its id unknown (its answer gave none): the update goes to the last Doc created all the same.
        let mut list = Vec::new();
        apply(&mut list, "d1", None, call("mcp__claude_ai_Claude_Docs__batch", &create).unwrap());
        apply(&mut list, "d2", None, call("mcp__claude_ai_Claude_Docs__update", &json!({ "container": { "kind": "project", "id": "p-2" } })).unwrap());
        assert_eq!((list.len(), list[0].key.as_deref(), list[0].changes), (1, Some("p-2"), 1));
    }

    #[test]
    fn follows_an_artifact_made_from_a_type() {
        let mut list = Vec::new();
        apply(&mut list, "t1", None, call("mcp__claude-artifacts__create_from_type", &json!({ "slug": "type-uuid", "title": "Minimal" })).unwrap());
        answered(&mut list, "t1", "{\"slug\":\"art-1\",\"title\":\"Minimal\",\"url\":\"https://claude.ai/artifact/Ty1\",\"version\":\"v1\"} Fill it.");
        // Its files go up under `project/`: no entry, no page, not a change made on claude.ai.
        let files = json!({ "slug": "art-1", "title": "Quiet", "files": [{ "as": "project/tokens.json", "path": "/x/tokens.json" }, { "as": "project/README.md", "path": "/x/README.md" }] });
        apply(&mut list, "t2", None, call("mcp__claude-artifacts__publish_files", &files).unwrap());
        answered(&mut list, "t2", "{\"slug\":\"art-1\",\"title\":\"Quiet\",\"url\":\"https://claude.ai/artifact/Ty1\",\"version\":\"v2\"}");
        assert_eq!(list.len(), 1);
        let p = &list[0];
        assert_eq!((p.title.as_deref(), p.url.as_deref(), p.file.as_deref(), p.changes, p.calls.len()), (Some("Quiet"), Some("https://claude.ai/artifact/Ty1"), None, 0, 2));
    }

    #[test]
    fn a_failed_call_counts_for_nothing() {
        let mut list = Vec::new();
        apply(&mut list, "c1", None, call("mcp__claude-artifacts__publish_files", &json!({ "slug": "s", "files": [{ "as": "index.html", "path": "/x/index.html" }] })).unwrap());
        apply(&mut list, "c2", None, call("mcp__claude-artifacts__edit_version", &json!({ "slug": "s" })).unwrap());
        failed(&mut list, "c2");
        assert_eq!((list.len(), list[0].changes), (1, 0));
        apply(&mut list, "c3", None, call("mcp__claude-artifacts__publish_files", &json!({ "files": [{ "as": "index.html", "path": "/y/index.html" }] })).unwrap());
        failed(&mut list, "c3");
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn leaves_other_tools_and_odd_links() {
        assert!(call("mcp__claude-artifacts__read_artifact", &json!({ "slug": "x" })).is_none());
        assert!(call("mcp__other__publish_files", &json!({ "files": [] })).is_none());
        assert_eq!(answer("{\"url\":\"https://evil.example/x\"}").url, None);
        assert_eq!(answer("nothing here").url, None);
    }
}
