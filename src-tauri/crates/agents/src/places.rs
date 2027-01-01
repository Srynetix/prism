//! Where a session works besides its own folder: the git repositories and worktrees its tools
//! touch. Claude Code's `cwd` alone does not say it: a command that leaves the folders it was given
//! (`cd ../other && …`) is brought back at once, so a session can spend days in another repository
//! without its `cwd` ever moving. The hook notes, for each tool call, the root of the folder its
//! commands ran in (`cd`, `git -C`, `cwd` failing those) or of the file it read or wrote; `Places`
//! sums them up as the log is read.
//!
//! A place is shown and read, never more: the agent is not resumed in it, and it is not removed
//! with it. The log is a file any program of this user can write, and the agent picks the folders:
//! one is read only if it is a repository of the config, or a worktree of one (`git::known`).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use super::hook::Line;

/// The folders of one tool call kept (a command visiting more is a sweep, not work in each).
const PER_CALL: usize = 6;
/// The folders a session is known to have touched, and those it shows.
const KEPT: usize = 48;
const SHOWN: usize = 12;
/// The calls a folder takes to be one of the session's places (one is enough when it wrote there).
const CALLS: u32 = 3;
/// The last calls that say where it works now.
const RECENT: usize = 8;

/// The root of the repository or worktree holding `path` (which may not exist any more): the
/// nearest folder above with a `.git`. Not the home folder nor one above it (dotfiles under git):
/// everything would be in it.
pub fn root(path: &Path) -> Option<PathBuf> {
    let home = dirs::home_dir();
    let found = path.ancestors().find(|d| d.join(".git").exists())?;
    (!home.is_some_and(|h| h.starts_with(found))).then(|| found.to_path_buf())
}

/// The roots a tool call worked in, in order, each once. None for a tool that touches no folder (a
/// web page read, a question).
pub fn touched(tool: &str, input: &serde_json::Value, file: Option<&str>, cwd: &Path) -> Vec<String> {
    let s = |k: &str| input.get(k).and_then(|v| v.as_str()).filter(|v| !v.trim().is_empty());
    let folders = match tool {
        "Bash" => crate::guard::folders(s("command").unwrap_or_default(), cwd),
        "Grep" | "Glob" => vec![crate::guard::resolve(cwd, s("path").unwrap_or("."))],
        _ => file.map(|f| crate::guard::resolve(cwd, f)).into_iter().collect(),
    };
    let mut out: Vec<String> = Vec::new();
    for r in folders.iter().filter_map(|f| root(f)) {
        let r = r.display().to_string();
        // The last time counts: where the command ended.
        out.retain(|o| *o != r);
        out.push(r);
    }
    out.split_off(out.len().saturating_sub(PER_CALL))
}

/// The event of a line `worked` writes: where a call worked, and nothing else.
const WORKED: &str = "Worked";

/// A line of a Claude Code transcript, as far as its calls go.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    #[serde(default)]
    is_sidechain: bool,
    timestamp: Option<chrono::DateTime<chrono::Utc>>,
    cwd: Option<PathBuf>,
    message: Option<Message>,
}

#[derive(serde::Deserialize)]
struct Message {
    #[serde(default)]
    content: serde_json::Value,
}

/// Where a conversation no hook of Prism followed worked (a session taken on, `desktop`), as lines
/// of the log: the last calls in each of its folders, and its very last ones. Only the folders are
/// kept, nothing of what was said.
pub fn worked(transcripts: &[PathBuf]) -> Vec<Line> {
    use std::io::BufRead;
    let mut lines: Vec<Line> = Vec::new();
    let mut all = Places::default();
    for file in transcripts.iter().filter_map(|t| std::fs::File::open(t).ok()) {
        for raw in std::io::BufReader::new(file).split(b'\n').map_while(Result::ok) {
            // Most lines hold no call: not parsed.
            if !raw.windows(10).any(|w| w == b"\"tool_use\"") {
                continue;
            }
            let Ok(Said { is_sidechain, timestamp: Some(t), cwd: Some(cwd), message: Some(m) }) = serde_json::from_slice(&raw) else { continue };
            for call in m.content.as_array().into_iter().flatten().filter(|c| c["type"] == "tool_use") {
                let (Some(tool), input) = (call["name"].as_str(), &call["input"]) else { continue };
                let at = touched(tool, input, crate::hook::named_file(Some(tool), input), &cwd);
                if !at.is_empty() {
                    let line = Line { t: t.timestamp_millis(), event: WORKED.into(), tool: Some(tool.into()), at, sub: is_sidechain, ..Default::default() };
                    all.note(&line);
                    lines.push(line);
                }
            }
        }
    }
    let listed = all.listed();
    let (mut own, mut kept) = (0, std::collections::HashMap::<String, u32>::new());
    let mut out: Vec<Line> = Vec::new();
    for l in lines.into_iter().rev() {
        let recent = !l.sub && own < RECENT;
        let wrote = writes(&l);
        // Of each folder: enough calls to list it, one of them a write if it wrote there.
        let needed = l.at.iter().filter(|p| listed.contains(&p.as_str())).any(|p| wrote && !kept.contains_key(&format!("w{p}")) || kept.get(p).is_none_or(|n| *n < CALLS));
        if !recent && !needed {
            continue;
        }
        own += usize::from(!l.sub);
        for p in &l.at {
            *kept.entry(p.clone()).or_default() += 1;
            if wrote {
                kept.insert(format!("w{p}"), 1);
            }
        }
        out.push(l);
    }
    out.reverse();
    out
}

/// The call wrote a file.
fn writes(l: &Line) -> bool {
    matches!(l.tool.as_deref(), Some("Write" | "Edit" | "MultiEdit" | "NotebookEdit" | "apply_patch"))
}

#[derive(Debug, Clone, PartialEq)]
struct Seen {
    path: String,
    calls: u32,
    wrote: bool,
    last: i64,
}

/// The folders a session's tools touched, as its log says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Places {
    seen: Vec<Seen>,
    /// Where its last calls worked, the latest last (a subagent's aside).
    recent: VecDeque<String>,
    active: Option<String>,
}

impl Places {
    pub fn note(&mut self, l: &Line) {
        let wrote = writes(l);
        let named = |p: &&String| {
            let p = Path::new(p.as_str());
            p.is_absolute() && !p.components().any(|c| matches!(c, std::path::Component::ParentDir))
        };
        for path in l.at.iter().take(PER_CALL).filter(named) {
            match self.seen.iter_mut().find(|s| s.path == *path) {
                Some(s) => (s.calls, s.wrote, s.last) = (s.calls.saturating_add(1), s.wrote || wrote, s.last.max(l.t)),
                None => self.seen.push(Seen { path: path.clone(), calls: 1, wrote, last: l.t }),
            }
        }
        if self.seen.len() > KEPT
            && let Some(oldest) = self.seen.iter().enumerate().min_by_key(|(_, s)| s.last).map(|(i, _)| i)
        {
            self.seen.remove(oldest);
        }
        if l.sub {
            return;
        }
        let Some(here) = l.at.iter().rfind(named) else { return };
        self.recent.push_back(here.clone());
        if self.recent.len() > RECENT {
            self.recent.pop_front();
        }
        // It moves once several of its last calls are there, more than where it was: a look
        // elsewhere is not a move.
        let count = |p: &str| self.recent.iter().filter(|r| *r == p).count();
        if self.active.as_deref() != Some(here.as_str()) && count(here) >= CALLS as usize && count(here) > self.active.as_deref().map_or(0, count) {
            self.active = Some(here.clone());
        }
    }

    /// Where it works now; `None` until it says.
    pub fn active(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// The folders it works in, in the order it came to them: the latest `SHOWN`.
    pub fn listed(&self) -> Vec<&str> {
        let mut by_last: Vec<&Seen> = self.seen.iter().filter(|s| s.wrote || s.calls >= CALLS).collect();
        by_last.sort_by_key(|s| std::cmp::Reverse(s.last));
        by_last.truncate(SHOWN);
        self.seen.iter().filter(|s| by_last.iter().any(|b| b.path == s.path)).map(|s| s.path.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(t: i64, tool: &str, at: &[&str]) -> Line {
        Line { t, event: "PostToolUse".into(), tool: Some(tool.into()), at: at.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn moves_once_its_calls_did() {
        let mut p = Places::default();
        for t in 0..4 {
            p.note(&call(t, "Bash", &["/w/a"]));
        }
        assert_eq!(p.active(), Some("/w/a"));
        // A look elsewhere: neither a move nor a place.
        p.note(&call(5, "Read", &["/w/b"]));
        p.note(&call(6, "Bash", &["/w/a"]));
        assert_eq!((p.active(), p.listed()), (Some("/w/a"), vec!["/w/a"]));
        for t in 7..12 {
            p.note(&call(t, "Bash", &["/w/b"]));
        }
        assert_eq!((p.active(), p.listed()), (Some("/w/b"), vec!["/w/a", "/w/b"]));
        // And back.
        for t in 12..18 {
            p.note(&call(t, "Bash", &["/w/a"]));
        }
        assert_eq!(p.active(), Some("/w/a"));
    }

    #[test]
    fn a_write_makes_a_place_and_a_subagent_no_move() {
        let mut p = Places::default();
        p.note(&call(1, "Edit", &["/w/c"]));
        assert_eq!(p.listed(), ["/w/c"]);
        for t in 2..8 {
            p.note(&Line { sub: true, ..call(t, "Bash", &["/w/d"]) });
        }
        assert_eq!((p.active(), p.listed()), (None, vec!["/w/c", "/w/d"]));
        // A forged line: a path not written plainly is no place.
        p.note(&call(9, "Edit", &["/w/c/../../etc"]));
        p.note(&call(10, "Edit", &["etc"]));
        assert_eq!(p.listed().len(), 2);
    }

    #[test]
    fn keeps_the_latest_only() {
        let mut p = Places::default();
        for n in 0..100 {
            p.note(&call(n, "Write", &[&format!("/w/{n}")]));
        }
        assert_eq!((p.seen.len(), p.listed().len(), p.listed()[SHOWN - 1]), (KEPT, SHOWN, "/w/99"));
    }

    /// A session taken on: its folders found again in its conversation, in a few lines.
    #[test]
    fn finds_where_a_conversation_worked() {
        let base = std::env::temp_dir().join(format!("prism-worked-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        for d in ["a/.git", "b/.git", "c/.git", "d/.git"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        let base = base.canonicalize().unwrap();
        let s = |d: &str| base.join(d).display().to_string();
        let said = |n: usize, sub: bool, tool: &str, input: serde_json::Value| {
            let t = chrono::DateTime::from_timestamp(1_800_000_000 + n as i64, 0).unwrap();
            serde_json::json!({ "type": "assistant", "isSidechain": sub, "timestamp": t, "cwd": s("a"), "message": { "content": [{ "type": "text", "text": "secret" }, { "type": "tool_use", "name": tool, "input": input }] } }).to_string()
        };
        let bash = |n: usize, d: &str| said(n, false, "Bash", serde_json::json!({ "command": format!("cd {} && ls", s(d)) }));
        let mut text = vec![said(0, false, "Write", serde_json::json!({ "file_path": s("c/x.md") })), bash(1, "d"), "not json \"tool_use\"".into()];
        text.extend((2..400).map(|n| bash(n, "a")));
        text.extend((400..450).map(|n| bash(n, "b")));
        let file = base.join("t.jsonl");
        std::fs::write(&file, text.join("\n")).unwrap();
        let lines = worked(&[file]);
        assert!(lines.len() < 20, "{}", lines.len());
        let mut p = Places::default();
        lines.iter().for_each(|l| p.note(l));
        let listed: Vec<String> = ["c", "a", "b"].map(s).into();
        assert_eq!((p.active().map(String::from), p.listed()), (Some(s("b")), listed.iter().map(String::as_str).collect()), "written once: listed; seen once: not");
        assert!(!serde_json::to_string(&lines).unwrap().contains("secret") && lines.iter().all(|l| l.what.is_none() && l.cmd.is_none()));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn reads_where_a_call_worked() {
        let base = std::env::temp_dir().join(format!("prism-places-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        for d in ["a/.git", "a/src", "b/.git", "b/web"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        let base = base.canonicalize().unwrap();
        let (a, b) = (base.join("a"), base.join("b"));
        let s = |p: &Path| p.display().to_string();
        let bash = |c: &str| touched("Bash", &serde_json::json!({ "command": c }), None, &a.join("src"));
        assert_eq!(bash("cargo test"), [s(&a)], "its cwd");
        assert_eq!(bash("cd ../../b && pnpm test"), [s(&b)]);
        assert_eq!(bash(&format!("git -C {} status", b.display())), [s(&b)]);
        assert_eq!(bash("ls; (cd ../../b/web && ls)"), [s(&a), s(&b)]);
        assert_eq!(bash("cd /usr"), Vec::<String>::new(), "no repository there");
        let file = b.join("web/gone.ts").display().to_string();
        assert_eq!(touched("Edit", &serde_json::json!({}), Some(&file), &a), [s(&b)]);
        assert_eq!(touched("Grep", &serde_json::json!({ "path": s(&b.join("web")) }), None, &a), [s(&b)]);
        assert!(touched("WebFetch", &serde_json::json!({ "url": "https://x.y" }), None, &a).is_empty());
        std::fs::remove_dir_all(base).unwrap();
    }
}
