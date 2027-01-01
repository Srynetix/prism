//! Antigravity CLI (`agy`): how Prism follows it. Observed with agy 1.5.20.
//!
//! - **Hooks**: agy loads none from its command line nor from `--settings`, only from its folder
//!   (`~/.gemini/config/hooks.json`), a workspace's (`.agents/hooks.json`) or a plugin's. Prism's
//!   is a plugin of its own, `~/.gemini/config/plugins/prism` (`write_plugin`): its script calls
//!   `prism hook` for the agents Prism launched only (`PRISM_AGENT`, `PRISM_EVENTS` in their
//!   environment), and does nothing for the sessions you start yourself. agy hands a plugin's
//!   hook only a command inside the plugin (`./hook.sh`).
//! - **Events** (`translate`): `SessionStart`, `PreInvocation` / `PostInvocation` (each model
//!   call), `PreToolUse` / `PostToolUse`, `Stop`; in camelCase (`conversationId`, `toolCall`),
//!   put here in Claude Code's words for `prism hook`. No event says a permission is asked nor
//!   that Esc interrupted the turn: both are read off its screen (`screen`, `Watch`) and
//!   written to its log as a hook would.
//! - **Answers**: an empty output leaves agy to decide (`{}` refuses the tool).
//! - **Status line**: its `statusLine` command is handed, at each refresh (many times a second
//!   while it works), its context window and its plan's quota, which no hook nor file of its
//!   tells. Prism gives its agents its own (`--settings`, `settings_json`): a small script
//!   (`STATUS_SCRIPT`) that leaves what it is told in the agent's events folder and shows the
//!   text Prism last made of it, without starting Prism. Prism reads it at its next refresh
//!   (`read_status`): the context to the agent's log, the quota to the usage cache, the text for
//!   the script. It replaces, in Prism's agents only, a status line of your own.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime},
};

use serde_json::{json, Value};

/// The event is Antigravity CLI's: its words (`conversationId`, `hookEventName`), not Claude Code's.
pub fn is_its(raw: &str) -> bool {
    serde_json::from_str::<Value>(raw).is_ok_and(|v| v.get("conversationId").is_some() && v.get("session_id").is_none())
}

/// Antigravity CLI's event as Claude Code would send it (`hook::Input`); `None` for those Prism has
/// no use for (a model call but the first of a turn).
pub fn translate(raw: &str) -> Option<String> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|t| !t.is_empty());
    let session = s("conversationId")?;
    // Its `cwd` is empty in an interactive session: its first workspace instead.
    let cwd = s("cwd").map(str::to_string).or_else(|| v.get("workspacePaths")?.as_array()?.first()?.as_str().filter(|p| !p.is_empty()).map(str::to_string));
    let mut out = json!({ "session_id": session, "cwd": cwd, "transcript_path": s("transcriptPath") });
    let call = v.get("toolCall");
    let event = match s("hookEventName")? {
        "SessionStart" => "SessionStart",
        // The first model call of a turn: your prompt sent (or a resume's).
        "PreInvocation" if v.get("invocationNum").and_then(Value::as_u64) == Some(0) => "UserPromptSubmit",
        // Its question waits for you as Claude Code's does (`AskUserQuestion` through the
        // permissions): your turn.
        "PreToolUse" if call.and_then(|c| c.get("name")).and_then(Value::as_str) == Some("ask_question") => "PermissionRequest",
        "PreToolUse" => "PreToolUse",
        "PostToolUse" if s("error").is_some() => "PostToolUseFailure",
        "PostToolUse" => "PostToolUse",
        "Stop" => match failure(s("terminationReason"), s("error")) {
            Some(kind) => {
                out["error"] = json!(kind);
                out["last_assistant_message"] = json!(s("error").unwrap_or_default());
                "StopFailure"
            }
            None => {
                // Not idle yet: work goes on in the background (a command, a subagent). When it
                // ends, agy reports it (`PostToolUse`), takes a turn of its own on it and stops
                // again, idle: its `Stop` ends the background as Claude Code's does.
                if v.get("fullyIdle").and_then(Value::as_bool) == Some(false) {
                    out["background_tasks"] = json!([{}]);
                }
                "Stop"
            }
        },
        _ => return None,
    };
    out["hook_event_name"] = json!(event);
    if let Some(call) = call.filter(|_| event.contains("ToolUse") || event == "PermissionRequest") {
        let name = call.get("name").and_then(Value::as_str).unwrap_or_default();
        out["tool_name"] = json!(tool(name));
        let args = call.get("args").unwrap_or(&Value::Null);
        out["tool_input"] = question_input(args).unwrap_or_else(|| input(args));
        out["tool_use_id"] = json!(call.get("id").and_then(Value::as_str));
    }
    Some(out.to_string())
}

/// Its tools under Claude Code's names, those Prism reads (a command, a file written); the others
/// as they are.
pub(crate) fn tool(name: &str) -> &str {
    match name {
        "run_command" => "Bash",
        "write_file" | "write_to_file" => "Write",
        "replace_file_content" | "multi_replace_file_content" | "edit_file" => "Edit",
        "view_file" | "read_file" => "Read",
        "list_dir" => "LS",
        "grep_search" => "Grep",
        "find_by_name" => "Glob",
        "search_web" => "WebSearch",
        "read_url_content" => "WebFetch",
        "invoke_subagent" => "Task",
        "ask_question" => "AskUserQuestion",
        other => other,
    }
}

/// A tool's arguments under Claude Code's keys, those Prism reads: the command, its summary, the
/// file, the URL — never a file's content.
fn input(args: &Value) -> Value {
    let s = |keys: &[&str]| keys.iter().find_map(|k| args.get(*k).and_then(Value::as_str)).filter(|t| !t.is_empty());
    let mut out = serde_json::Map::new();
    for (key, from) in [("command", &["CommandLine", "Command"][..]), ("description", &["toolSummary"]), ("file_path", &["Path", "TargetFile", "AbsolutePath", "File", "FilePath"]), ("url", &["Url", "URL"])] {
        if let Some(v) = s(from) {
            out.insert(key.into(), json!(v));
        }
    }
    Value::Object(out)
}

/// Its question (`ask_question`: `questions`, each its `question`, its `options` as labels,
/// `is_multi_select`) as Claude Code's `AskUserQuestion` input; `None` for anything else.
fn question_input(args: &Value) -> Option<Value> {
    let questions: Vec<Value> = args
        .get("questions")?
        .as_array()?
        .iter()
        .map(|q| {
            let options: Vec<Value> = q.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|o| json!({ "label": o })).collect();
            json!({ "question": q.get("question").and_then(Value::as_str).unwrap_or_default(), "header": "", "multiSelect": q.get("is_multi_select").and_then(Value::as_bool) == Some(true), "options": options })
        })
        .collect();
    Some(json!({ "questions": questions }))
}

/// A tool's arguments for its Chat (`conversation`): those of `input`, and what shows an edit as
/// Claude Code's does (a file's content, the text replaced), and a search's pattern; its question
/// as Claude Code's.
pub(crate) fn chat_input(args: &Value) -> Value {
    if let Some(q) = question_input(args) {
        return q;
    }
    let mut out = input(args);
    let s = |keys: &[&str]| keys.iter().find_map(|k| args.get(*k).and_then(Value::as_str)).map(str::to_string);
    for (key, from) in [("content", &["Content", "CodeContent"][..]), ("old_string", &["TargetContent"]), ("new_string", &["ReplacementContent"]), ("pattern", &["Query", "Pattern", "SearchPattern"])] {
        if let (Some(v), Some(o)) = (s(from), out.as_object_mut()) {
            o.insert(key.into(), json!(v));
        }
    }
    out
}

/// Its conversation's transcript, by its id (`conversationId`): what its `SessionStart` names.
pub fn transcript_of(conversation: &str) -> Option<PathBuf> {
    if conversation.is_empty() || !conversation.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return None;
    }
    let path = dirs::home_dir()?.join(".gemini/antigravity-cli/brain").join(conversation).join(".system_generated/logs/transcript_full.jsonl");
    path.is_file().then_some(path)
}

// Subagents. agy runs a subagent (`invoke_subagent`) as a conversation of its own, in the same
// process: its hooks reach Prism as the agent's, and nothing in them names its parent. Its
// `SessionStart` would make it the agent's conversation (its Chat, its Resume). agy writes the
// link in its summaries' database (`parent_conversation_id`), once it has summed it up.

/// agy's summaries of its conversations, where a subagent's names its parent.
fn summaries() -> Option<PathBuf> {
    Some(dirs::home_dir()?.join(".gemini/antigravity-cli/conversation_summaries.db")).filter(|p| p.is_file())
}

/// The conversation `conversation` is a subagent of, as agy's summaries say (`None`: none, or not
/// summed up yet). Read only, never waiting on agy's lock.
pub fn parent_of(conversation: &str) -> Option<String> {
    parent_in(&summaries()?, conversation)
}

fn parent_in(db: &Path, conversation: &str) -> Option<String> {
    use rusqlite::{Connection, OpenFlags};
    let c = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    let parent: String = c.query_row("SELECT parent_conversation_id FROM conversation_summaries WHERE conversation_id = ?1", [conversation], |r| r.get(0)).ok()?;
    Some(parent).filter(|p| !p.is_empty() && p != conversation)
}

/// The conversation a subagent's belongs to, through its parents (a subagent's own subagents
/// included); the conversation itself when it has none. A link found is kept: it never changes;
/// none found is asked again only past `ASK_AGAIN` (the Chat reads it every second or so).
pub fn root_of(conversation: &str) -> String {
    const ASK_AGAIN: std::time::Duration = std::time::Duration::from_secs(60);
    /// Each conversation's root, and when it was found to have none (asked again later).
    type Roots = HashMap<String, (String, Option<std::time::Instant>)>;
    static ROOTS: std::sync::LazyLock<std::sync::Mutex<Roots>> = std::sync::LazyLock::new(Default::default);
    if let Some((root, asked)) = ROOTS.lock().unwrap().get(conversation)
        && asked.is_none_or(|at| at.elapsed() < ASK_AGAIN)
    {
        return root.clone();
    }
    let root = summaries().map(|db| root_in(&db, conversation)).unwrap_or_else(|| conversation.to_string());
    let asked = (root == conversation).then(std::time::Instant::now);
    let mut roots = ROOTS.lock().unwrap();
    // Those without a parent, a few hundred at most.
    if roots.len() > 512 {
        roots.retain(|_, (_, asked)| asked.is_none());
    }
    roots.insert(conversation.to_string(), (root.clone(), asked));
    root
}

fn root_in(db: &Path, conversation: &str) -> String {
    let mut at = conversation.to_string();
    for _ in 0..8 {
        match parent_in(db, &at) {
            Some(p) => at = p,
            None => break,
        }
    }
    at
}

/// The transcript the agent's Chat reads for `transcript`: its root conversation's, when it is a
/// subagent's (an agent that took a subagent's `SessionStart` for its own, before Prism knew).
pub fn main_transcript(transcript: &Path) -> PathBuf {
    let conversation = transcript.ancestors().find(|p| p.parent().and_then(Path::file_name).is_some_and(|n| n == "brain")).and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned());
    match conversation {
        Some(c) if root_of(&c) != c => transcript_of(&root_of(&c)).unwrap_or_else(|| transcript.to_path_buf()),
        _ => transcript.to_path_buf(),
    }
}

/// Whose an event is: the agent's own conversation's, or a subagent's.
#[derive(Debug, PartialEq)]
pub enum Role {
    Own,
    Sub,
}

/// What `role` remembers of an agent, beside its log (`<agent>.agy-main`): its conversation, whether
/// its turn is on (a conversation starting then is a subagent's, not a `/clear`), its subagents'.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Main {
    #[serde(default)]
    main: Option<String>,
    #[serde(default)]
    busy: bool,
    #[serde(default)]
    subs: Vec<String>,
}

/// Whose `event` (in Claude Code's words, `translate`) of `conversation` is, for the agent `agent`:
/// a conversation agy says is a subagent's, or one first heard of while the agent works, is a
/// subagent's for good; another, heard of while it waits for you, its next (`/clear`). `background`:
/// a `Stop` leaving work running. `parent`: agy's word (`parent_of`), asked only for a stranger.
pub fn role(events: &Path, agent: &str, conversation: &str, event: &str, background: bool, parent: impl FnOnce(&str) -> Option<String>) -> Role {
    if !valid_agent(agent) || conversation.is_empty() {
        return Role::Own;
    }
    let file = events.join(format!("{agent}.agy-main"));
    // One hook at a time (agy fires the subagent's beside the agent's): none loses the other's change.
    let _lock = std::fs::create_dir_all(events).ok().and_then(|_| std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(events.join(format!("{agent}.agy-main.lock"))).ok()).filter(|f| f.lock().is_ok());
    let mut m: Main = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let before = serde_json::to_vec(&m).unwrap_or_default();
    let role = if m.main.as_deref() == Some(conversation) {
        Role::Own
    } else if m.subs.iter().any(|s| s == conversation) {
        Role::Sub
    } else if parent(conversation).is_some() || (m.main.is_some() && m.busy) {
        m.subs.push(conversation.to_string());
        // A few only: those of the last turns.
        if m.subs.len() > 32 {
            m.subs.remove(0);
        }
        Role::Sub
    } else {
        m.main = Some(conversation.to_string());
        m.busy = false;
        Role::Own
    };
    if role == Role::Own {
        match event {
            "UserPromptSubmit" | "PreToolUse" | "PermissionRequest" => m.busy = true,
            "Stop" | "StopFailure" => m.busy = background,
            _ => {}
        }
    }
    let after = serde_json::to_vec(&m).unwrap_or_default();
    if after != before {
        // Beside it first: another hook reading meanwhile never reads half of it.
        let tmp = events.join(format!("{agent}.agy-main.{}", std::process::id()));
        if std::fs::create_dir_all(events).is_ok() && std::fs::write(&tmp, &after).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    }
    role
}

/// The kind of API error (`prism_core::state::ERROR_KINDS`) that ended its turn: only when its reason says an
/// error did (`error`, `ERROR`), not a turn cancelled or ended with a message; from its message,
/// status codes matched as whole words. `None`: it ended well.
fn failure(reason: Option<&str>, error: Option<&str>) -> Option<&'static str> {
    if !reason?.to_ascii_lowercase().contains("error") {
        return None;
    }
    let low = error.unwrap_or_default().to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|w| !w.is_empty()).collect();
    let code = |c: &str| words.contains(&c);
    let has = |t: &str| low.contains(t);
    Some(if has("resource_exhausted") || has("quota") || has("rate limit") || code("429") {
        "rate_limit"
    } else if has("overloaded") || code("unavailable") || code("503") || code("529") {
        "overloaded"
    } else if code("unauthenticated") || code("401") || has("sign in") || has("log in") {
        "authentication_failed"
    } else if has("not found") && has("model") {
        "model_not_found"
    } else if code("500") || code("internal") {
        "server_error"
    } else {
        "unknown"
    })
}

/// The value of `PRISM_CLI` in the environment of the Antigravity CLI agents Prism launches.
pub const CLI: &str = "antigravity";

/// Prism's plugin in agy's folder.
pub fn plugin_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".gemini").join("config").join("plugins").join("prism"))
}

/// Its hook script: Prism's Antigravity CLI agents only (`PRISM_CLI`: every CLI's agent has
/// `PRISM_AGENT`, and may run `agy`), through the data folder their environment names
/// (`PRISM_EVENTS`, its `events` folder): the same script for every profile, its `bin/prism`
/// (`stable_exe`) following the Prism that launched it.
pub const HOOK_SCRIPT: &str = r#"#!/bin/sh
# Prism: reports the state of the Antigravity CLI agents Prism launched to it; nothing for the
# others (your own sessions, an agy another agent's command starts).
[ "$PRISM_CLI" = antigravity ] && [ -n "$PRISM_AGENT" ] && [ -n "$PRISM_EVENTS" ] || exit 0
work=$(dirname "$PRISM_EVENTS")
[ -x "$work/bin/prism" ] || exit 0
exec "$work/bin/prism" hook "$work"
"#;

/// The events it listens to.
pub const EVENTS: [&str; 5] = ["SessionStart", "PreInvocation", "PreToolUse", "PostToolUse", "Stop"];

/// Its `hooks.json`: every event calls the script; a tool's events for every tool.
pub fn hooks_json() -> Value {
    let hook = json!({ "type": "command", "command": "./hook.sh", "timeout": 10 });
    let events: serde_json::Map<String, Value> = EVENTS
        .iter()
        .map(|e| (e.to_string(), if e.ends_with("ToolUse") { json!([{ "matcher": "*", "hooks": [hook.clone()] }]) } else { json!([hook.clone()]) }))
        .collect();
    json!({ "prism": events })
}

/// Writes Prism's plugin into `dir` (`plugin_dir`), each file only when it differs: agy reads it
/// at each start.
pub fn write_plugin(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let manifest = json!({ "name": "prism", "description": "Tells Prism the state of the agents it launched; does nothing in other sessions." });
    let files: [(&str, Vec<u8>, u32); 3] = [
        ("plugin.json", serde_json::to_vec_pretty(&manifest)?, 0o644),
        ("hooks.json", serde_json::to_vec_pretty(&hooks_json())?, 0o644),
        ("hook.sh", HOOK_SCRIPT.as_bytes().to_vec(), 0o755),
    ];
    for (name, content, _mode) in files {
        let path = dir.join(name);
        if std::fs::read(&path).is_ok_and(|c| c == content) {
            continue;
        }
        std::fs::write(&path, &content)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(_mode))?;
        }
    }
    Ok(())
}

/// Its status line's script (`<work>/bin/agy-status`, `write_status_script`), run by agy at each
/// refresh: it leaves what agy tells it in the agent's events folder, whole (written beside, then
/// renamed), for Prism's next refresh (`read_status`), and shows the text Prism last made of it.
/// No Prism started for it. Prism's Antigravity CLI agents only (`PRISM_CLI`), their id checked
/// as Prism checks it (`valid_agent`): it names the files.
pub const STATUS_SCRIPT: &str = r#"#!/bin/sh
# Prism: the status line of the Antigravity CLI agents Prism launched. What agy tells it is left
# for Prism to read; the text Prism made of it is shown.
[ "$PRISM_CLI" = antigravity ] && [ -n "$PRISM_EVENTS" ] || exit 0
case $PRISM_AGENT in ''|*[!0-9a-fA-F-]*) exit 0 ;; esac
umask 077
mkdir -p "$PRISM_EVENTS" || exit 0
t="$PRISM_EVENTS/.$PRISM_AGENT.agy-status.$$"
if cat > "$t"; then mv -f "$t" "$PRISM_EVENTS/$PRISM_AGENT.agy-status"; else rm -f "$t"; fi
cat "$PRISM_EVENTS/$PRISM_AGENT.agy-line" 2>/dev/null
exit 0
"#;

/// The agent's id names its files: a UUID's characters only (as `hook` checks a session's).
fn valid_agent(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// The agent `id`'s status line files in the events folder: what agy told it (`STATUS_SCRIPT`),
/// the text Prism made of it for the script to show.
fn status_files(events: &Path, id: &str) -> (PathBuf, PathBuf) {
    (events.join(format!("{id}.agy-status")), events.join(format!("{id}.agy-line")))
}

/// Writes its status line's script into the data folder `work` when it differs (owner-only,
/// beside it first: an agent running it meanwhile never reads half of it). Its path.
pub(crate) fn write_status_script(work: &Path) -> std::io::Result<PathBuf> {
    static NEXT_TMP: AtomicU64 = AtomicU64::new(0);
    let dir = work.join("bin");
    let script = dir.join("agy-status");
    if std::fs::read_to_string(&script).is_ok_and(|t| t == STATUS_SCRIPT) {
        return Ok(script);
    }
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!("agy-status.{}.{}.tmp", std::process::id(), NEXT_TMP.fetch_add(1, Ordering::Relaxed)));
    let written = std::fs::write(&tmp, STATUS_SCRIPT).and_then(|()| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700))?;
        }
        std::fs::rename(&tmp, &script)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written.map(|()| script)
}

/// The settings Prism's agents are launched with (`--settings <file>`, for their session only):
/// its status line, through its script (`STATUS_SCRIPT`, written into `work`); without a POSIX
/// shell (Windows), through `prism hook` (`hook`, its command), which hands it over the same way
/// (`hand_over`).
pub fn settings_json(work: &Path, hook: &str) -> std::io::Result<Value> {
    let command = if cfg!(windows) { hook.to_string() } else { crate::hook::quote(&write_status_script(work)?.display().to_string()) };
    Ok(json!({ "statusLine": { "type": "command", "command": command } }))
}

/// The JSON is its status line's (`statusLine`), not a hook's event.
pub fn is_status(v: &Value) -> bool {
    v.get("product").and_then(Value::as_str) == Some("antigravity") && v.get("context_window").is_some_and(Value::is_object) && v.get("hookEventName").is_none()
}

/// How much of its window the context fills, as its status line is told (`context_window`).
fn context_of(v: &Value) -> Option<crate::context::ContextUse> {
    let w = v.get("context_window")?;
    let size = w.get("context_window_size").and_then(Value::as_u64).filter(|s| *s > 0)?;
    let pct = w.get("used_percentage").and_then(Value::as_f64)?;
    let used = (pct / 100.0 * size as f64).round() as u64;
    (used > 0).then_some(crate::context::ContextUse { used, size: Some(size), compaction: None })
}

/// The text its status line shows: its model, how full its context is, what is used of its 5 h.
fn status_text(v: &Value) -> String {
    let model = v.pointer("/model/display_name").and_then(Value::as_str).filter(|m| !m.is_empty());
    let context = v.pointer("/context_window/used_percentage").and_then(Value::as_f64).map(|p| format!("{p:.0}% context"));
    let five = v.pointer("/quota/gemini-5h/remaining_fraction").and_then(Value::as_f64).map(|left| format!("5h {:.0}%", ((1.0 - left) * 100.0).clamp(0.0, 100.0)));
    [model.map(String::from), context, five].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Its status line `raw` (`v`, read) handed to Prism by `prism hook`, where its script does not run
/// (`settings_json`, a settings file written before it): left as the script leaves it, for the
/// agent `agent` of the events folder `events`; the text to show, made at once.
pub fn hand_over(events: &Path, agent: Option<&str>, raw: &str, v: &Value) -> String {
    if let Some(agent) = agent.filter(|a| valid_agent(a)) {
        // Not left: its context waits for the next one, its text is shown all the same.
        let _ = std::fs::create_dir_all(events).and_then(|()| prism_base::files::write_private(&status_files(events, agent).0, raw));
    }
    status_text(v)
}

/// A status line's file read at most: its JSON is a few KB.
const STATUS_MAX: u64 = 1 << 20;

/// What Prism keeps of an agent's status line between two refreshes (`read_status`).
#[derive(Default)]
struct StatusSeen {
    /// Its file as last read: when it was written, its length.
    stamp: Option<(Option<SystemTime>, u64)>,
    /// The context last written to its log (`None`: not read yet since Prism started, its log
    /// asked first, `logged_context`).
    context: Option<u64>,
    /// The text last left for its script.
    text: Option<String>,
}

/// The agent `id`'s status line, as its script left it, when it changed since last read (`seen`):
/// its context written to its log when it changed (a `Context` line, as Command Code's mod
/// writes), its quota to the usage cache, the text to show left for the script (`STATUS_SCRIPT`).
fn read_status(events: &Path, id: &str, seen: &mut StatusSeen) {
    let (status, line) = status_files(events, id);
    let Ok(meta) = std::fs::metadata(&status) else { return };
    let stamp = (meta.modified().ok(), meta.len());
    if seen.stamp == Some(stamp) {
        return;
    }
    seen.stamp = Some(stamp);
    let mut raw = Vec::new();
    let read = std::fs::File::open(&status).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, STATUS_MAX), &mut raw));
    let Some(v) = read.ok().and_then(|_| serde_json::from_slice::<Value>(&raw).ok()).filter(is_status) else { return };
    if seen.context.is_none() {
        seen.context = logged_context(events, id);
    }
    if let Some(context) = context_of(&v).filter(|c| seen.context != Some(c.used)) {
        let model = v.pointer("/model/id").and_then(Value::as_str).map(String::from);
        let line = crate::hook::Line { t: chrono::Utc::now().timestamp_millis(), event: "Context".into(), context: Some(context), model, ..Default::default() };
        match crate::hook::append(events, id, &line) {
            Ok(()) => seen.context = Some(context.used),
            Err(e) => tracing::warn!("agents: {id}: its context not logged: {e}"),
        }
    }
    if let Some(quota) = v.get("quota").filter(|q| q.is_object()) {
        prism_collectors::usage::antigravity::save(quota);
    }
    let text = status_text(&v);
    if seen.text.as_deref() != Some(text.as_str()) {
        match prism_base::files::write_private(&line, format!("{text}\n")) {
            Ok(()) => seen.text = Some(text),
            Err(e) => tracing::warn!("agents: {id}: its status line's text not written: {e}"),
        }
    }
}

/// The log's end read for its last `Context` line: at most this much.
const LOG_TAIL: u64 = 64 << 10;

/// The context the agent `id`'s log last says (its last `Context` line, near its end): written
/// before Prism restarted, not written again.
fn logged_context(events: &Path, id: &str) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(events.join(format!("{id}.jsonl"))).ok()?;
    let start = f.metadata().ok()?.len().saturating_sub(LOG_TAIL);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    f.read_to_end(&mut tail).ok()?;
    tail.split(|b| *b == b'\n').rev().filter_map(|l| serde_json::from_slice::<crate::hook::Line>(l).ok()).find(|l| l.event == "Context").and_then(|l| l.context).map(|c| c.used)
}

/// The agent `id` closed: its status line's files removed (and the context's mark Prism kept
/// before them, `.agy-context`).
pub(crate) fn forget(events: &Path, id: &str) {
    let (status, line) = status_files(events, id);
    for file in [status, line, events.join(format!("{id}.agy-context")), events.join(format!("{id}.agy-main")), events.join(format!("{id}.agy-main.lock"))] {
        let _ = std::fs::remove_file(file);
    }
}

/// What agy shows on its screen that its hooks do not say.
#[derive(Debug, Clone, PartialEq)]
pub enum Screen {
    /// Its permission menu: « Requesting permission for: <what> … > 1. Yes, … / 4. No, cancel »;
    /// `what`, its lines, when its header is still on the screen (a long command pushes it off).
    Permission { what: Option<String> },
    /// Working, no menu (« esc to cancel »).
    Working,
    /// At its prompt, its turn over (« ? for shortcuts »).
    Idle,
    /// Nothing known for sure.
    Other,
}

/// A line of a numbered menu (`> 1. Yes, run command`): its words after the number.
fn option(l: &str) -> Option<&str> {
    let l = l.trim_start().trim_start_matches('>').trim_start();
    let (n, rest) = l.split_once(". ")?;
    (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then_some(rest)
}

/// Reads agy's screen (`capture-pane`, its colours out).
pub fn screen(text: &str) -> Screen {
    let lines: Vec<String> = text.lines().map(crate::suggestion::visible).collect();
    let Some(last) = lines.iter().rposition(|l| !l.trim().is_empty()) else { return Screen::Other };
    // Its menu is under its last rule, its history above (a reply's « 1. Yes » list is no menu).
    let rule = lines.iter().rposition(|l| l.trim().starts_with("────")).map_or(0, |r| r + 1);
    let below = &lines[rule..];
    // Its question's menu (`ask_question`, its last choice « Write-in... »), a « Yes / No » one
    // included: no permission.
    if below.iter().any(|l| option(l).is_some_and(|r| r.starts_with("Write-in"))) {
        return Screen::Other;
    }
    let yes = below.iter().any(|l| option(l).is_some_and(|r| r.starts_with("Yes")));
    let no = below.iter().any(|l| option(l).is_some_and(|r| r.starts_with("No")));
    if yes && no {
        let what = below.iter().rposition(|l| l.trim() == "Requesting permission for:").and_then(|at| {
            let lines = below;
            let what: Vec<&str> = lines[at + 1..].iter().map(|l| l.trim()).take_while(|l| !l.is_empty() && !l.ends_with('?') && option(l).is_none()).collect();
            (!what.is_empty()).then(|| what.join(" ")).map(|w| if w.chars().count() > 160 { format!("{}…", w.chars().take(159).collect::<String>()) } else { w })
        });
        return Screen::Permission { what };
    }
    let footer = lines[last].trim_start();
    if footer.starts_with("? for shortcuts") {
        Screen::Idle
    } else if footer.starts_with("esc to cancel") {
        Screen::Working
    } else {
        Screen::Other
    }
}

/// Its screen is read while it works, waits on a permission read there, or works in the background
/// (it may go on, and ask, with no event).
fn watched(a: &crate::state::Agent) -> bool {
    use crate::state::{AgentState, SessionStatus};
    a.provider == crate::provider::Provider::Antigravity && a.state == AgentState::Running && matches!(a.status, SessionStatus::Running | SessionStatus::WaitingTool | SessionStatus::Background)
}

/// How long its prompt is seen back, its hooks saying nothing, before its turn is taken for over:
/// its `Stop` comes within moments of a turn's end, none after Esc.
const IDLE_FOR: Duration = Duration::from_secs(3);

/// How long its menu, seen again after Prism answered it, is taken for the one answered: agy may
/// not have redrawn its screen yet.
const ANSWER_SHOWN_FOR: Duration = Duration::from_secs(2);

/// What Prism keeps of each of its Antigravity CLI agents between two refreshes (`CliWatch`,
/// owned by the agents' state).
#[derive(Default)]
pub(crate) struct Watch {
    /// Since when its prompt is seen back while its log says it works.
    idle_since: HashMap<String, Instant>,
    /// When Prism last answered its permission (`answered`).
    answered: HashMap<String, Instant>,
    /// Its status line as last read (`read_status`).
    status: HashMap<String, StatusSeen>,
}

impl crate::status::CliWatch for Watch {
    fn watched(&self, a: &crate::state::Agent) -> bool {
        watched(a)
    }

    /// Its agents' status lines, each one's as its script last left it (`read_status`).
    fn before_logs(&mut self, events: &Path, records: &[crate::registry::Record]) {
        let mine = |r: &&crate::registry::Record| r.provider == crate::provider::Provider::Antigravity;
        self.status.retain(|id, _| records.iter().filter(mine).any(|r| r.id == *id));
        for r in records.iter().filter(mine) {
            read_status(events, &r.id, self.status.entry(r.id.clone()).or_default());
        }
    }

    /// What the screens of its agents say that their hooks do not, written to their logs as Claude
    /// Code's hooks would (where it stays, and the rest follows: Allow, its alerts): a permission
    /// asked (`PermissionRequest`), then answered in its terminal (`PermissionReplied`: its menu
    /// gone, working again or its prompt back); its turn ended by Esc, its prompt back for a while
    /// (`Interrupt`, as Codex's) — not in the background, where its prompt is back too.
    fn apply(&mut self, events: &Path, list: &mut [crate::state::Agent], screens: &HashMap<String, String>) {
        self.idle_since.retain(|id, _| list.iter().any(|a| a.id == *id && watched(a)));
        self.answered.retain(|_, at| at.elapsed() < ANSWER_SHOWN_FOR);
        for a in list.iter_mut().filter(|a| watched(a)) {
            let Some(text) = screens.get(&a.id) else { continue };
            if let Some(line) = self.apply_one(&a.id, text, &mut a.status, &mut a.needs_action)
                && let Err(e) = crate::hook::append(events, &a.id, &line)
            {
                tracing::warn!("agents: {}: {} not logged: {e}", a.id, line.event);
            }
        }
    }

    /// Its menu, still on the screen for a moment, is no new request.
    fn answered(&mut self, id: &str) {
        self.answered.insert(id.to_string(), Instant::now());
    }
}

impl Watch {
    /// One agent's screen `text` applied to its `status` and `needs_action` (`apply_screen`), what
    /// Prism keeps of it brought up to date. Its menu seen again just after Prism answered it is
    /// the one answered. The line to write to its log, if any.
    fn apply_one(&mut self, id: &str, text: &str, status: &mut crate::state::SessionStatus, needs_action: &mut Option<String>) -> Option<crate::hook::Line> {
        let seen = screen(text);
        let permission = matches!(seen, Screen::Permission { .. });
        if permission && self.answered.get(id).is_some_and(|at| at.elapsed() < ANSWER_SHOWN_FOR) {
            return None;
        }
        let line = apply_screen(text, status, needs_action, self.idle_since.get(id).copied());
        if seen == Screen::Idle && *status == crate::state::SessionStatus::Running {
            self.idle_since.entry(id.to_string()).or_insert_with(Instant::now);
        } else {
            self.idle_since.remove(id);
        }
        line
    }
}

/// One agent's screen `text` applied to its `status` and `needs_action`; `idle_since`: since when
/// its prompt is seen back. The line to write to its log, if any.
fn apply_screen(text: &str, status: &mut crate::state::SessionStatus, needs_action: &mut Option<String>, idle_since: Option<Instant>) -> Option<crate::hook::Line> {
    use crate::state::SessionStatus;
    let t = chrono::Utc::now().timestamp_millis();
    match screen(text) {
        // Shown at once as its log line will say it (`PermissionRequest`, `status.rs`).
        Screen::Permission { what } if *status != SessionStatus::WaitingTool => {
            let tool = if text.contains("Run this command?") { "Bash" } else { "a tool" };
            *needs_action = Some(crate::status::allow_text(Some(tool), what.as_deref()));
            *status = SessionStatus::WaitingTool;
            Some(crate::hook::Line { t, event: "PermissionRequest".into(), tool: Some(tool.into()), what, ..Default::default() })
        }
        // Its menu gone: answered in its terminal, working again — or, in the background or after
        // Esc, its prompt back at once. Its log then says whether it is still in the background.
        Screen::Working | Screen::Idle if *status == SessionStatus::WaitingTool => {
            (*status, *needs_action) = (SessionStatus::Running, None);
            Some(crate::hook::Line { t, event: "PermissionReplied".into(), ..Default::default() })
        }
        Screen::Idle if *status == SessionStatus::Running && idle_since.is_some_and(|at| at.elapsed() >= IDLE_FOR) => {
            (*status, *needs_action) = (SessionStatus::NeedsYou, None);
            Some(crate::hook::Line { t, event: "Interrupt".into(), ..Default::default() })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(raw: Value) -> Value {
        serde_json::from_str(&translate(&raw.to_string()).unwrap()).unwrap()
    }

    /// agy 1.5.20's, as captured (paths shortened).
    #[test]
    fn puts_its_events_in_claude_code_s_words() {
        let start = json!({ "artifactDirectoryPath": "/h/brain/a6af", "conversationId": "a6af0e2a-004c", "cwd": "", "hookEventName": "SessionStart", "lastUserInput": "go", "modelName": "gemini-4-neon-high", "transcriptPath": "/h/brain/a6af/.system_generated/logs/transcript_full.jsonl", "workspacePaths": ["/w/app"] });
        assert!(is_its(&start.to_string()));
        let s = read(start);
        assert_eq!((s["session_id"].as_str(), s["hook_event_name"].as_str(), s["cwd"].as_str()), (Some("a6af0e2a-004c"), Some("SessionStart"), Some("/w/app")));
        assert_eq!(s["transcript_path"], "/h/brain/a6af/.system_generated/logs/transcript_full.jsonl");
        let pre = json!({ "conversationId": "a6af", "cwd": "/w/app", "hookEventName": "PreToolUse", "stepIdx": 2, "toolCall": { "args": { "CommandLine": "ls -a", "WaitMsBeforeAsync": 5000, "toolSummary": "List directory entries" }, "id": "call_45", "name": "run_command" } });
        let p = read(pre);
        assert_eq!((p["tool_name"].as_str(), p["tool_use_id"].as_str()), (Some("Bash"), Some("call_45")));
        assert_eq!(p["tool_input"], json!({ "command": "ls -a", "description": "List directory entries" }));
        let write = json!({ "conversationId": "a6af", "hookEventName": "PostToolUse", "error": "", "toolCall": { "args": { "Content": "secret", "Path": "/w/app/hello.txt" }, "id": "c2", "name": "write_file" } });
        let w = read(write);
        assert_eq!((w["hook_event_name"].as_str(), w["tool_name"].as_str()), (Some("PostToolUse"), Some("Write")));
        assert_eq!(w["tool_input"], json!({ "file_path": "/w/app/hello.txt" }), "never the content");
        let failed = json!({ "conversationId": "a6af", "hookEventName": "PostToolUse", "error": "exit 1", "toolCall": { "args": {}, "id": "c3", "name": "run_command" } });
        assert_eq!(read(failed)["hook_event_name"], "PostToolUseFailure");
        // Its question: your turn, as Claude Code's `AskUserQuestion` asks it.
        let ask = json!({ "conversationId": "a6af", "hookEventName": "PreToolUse", "toolCall": { "args": { "questions": [{ "is_multi_select": true, "options": ["A", "B"], "question": "Which?" }] }, "id": "c4", "name": "ask_question" } });
        let q = read(ask);
        assert_eq!((q["hook_event_name"].as_str(), q["tool_name"].as_str(), q["tool_use_id"].as_str()), (Some("PermissionRequest"), Some("AskUserQuestion"), Some("c4")));
        assert_eq!(q["tool_input"]["questions"][0], json!({ "question": "Which?", "header": "", "multiSelect": true, "options": [{ "label": "A" }, { "label": "B" }] }));
    }

    #[test]
    fn a_turn_starts_with_its_first_model_call() {
        let call = |n: u64| json!({ "conversationId": "a6af", "hookEventName": "PreInvocation", "invocationNum": n, "initialNumSteps": 1 }).to_string();
        assert_eq!(serde_json::from_str::<Value>(&translate(&call(0)).unwrap()).unwrap()["hook_event_name"], "UserPromptSubmit");
        assert_eq!(translate(&call(1)), None);
        assert_eq!(translate(&json!({ "conversationId": "a6af", "hookEventName": "PostInvocation", "invocationNum": 0 }).to_string()), None);
    }

    #[test]
    fn a_stop_says_how_it_ended() {
        let stop = |reason: &str, error: &str, idle: bool| read(json!({ "conversationId": "a6af", "hookEventName": "Stop", "terminationReason": reason, "error": error, "fullyIdle": idle, "executionNum": 0 }));
        let ok = stop("NO_TOOL_CALL", "", true);
        assert_eq!((ok["hook_event_name"].as_str(), ok.get("background_tasks")), (Some("Stop"), None));
        assert_eq!(stop("NO_TOOL_CALL", "", false)["background_tasks"].as_array().map(Vec::len), Some(1));
        let quota = stop("ERROR", "RESOURCE_EXHAUSTED: quota exceeded", true);
        assert_eq!((quota["hook_event_name"].as_str(), quota["error"].as_str()), (Some("StopFailure"), Some("rate_limit")));
        assert_eq!(stop("ERROR", "something odd", true)["error"], "unknown");
        assert_eq!(stop("error", "HTTP 503 Service Unavailable", true)["error"], "overloaded");
        // Cancelled, or ended with a message: not an API error.
        assert_eq!(stop("CANCELLED", "context canceled", true)["hook_event_name"], "Stop");
        assert_eq!(stop("NO_TOOL_CALL", "tool timed out after 5000ms", true)["hook_event_name"], "Stop");
        // Codes as whole words: a duration is no status.
        assert_eq!(stop("ERROR", "tool timed out after 5000ms", true)["error"], "unknown");
    }

    #[test]
    fn claude_code_s_events_are_not_its() {
        assert!(!is_its(r#"{"session_id":"x","hook_event_name":"Stop"}"#));
        assert!(!is_its("not json"));
    }

    /// A subagent's conversation never becomes the agent's: known from agy's summaries, or
    /// starting while the agent works; a conversation starting while it waits is its next one.
    #[test]
    fn tells_a_subagent_s_conversation_from_the_agent_s() {
        let events = std::env::temp_dir().join(format!("prism-agy-role-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&events);
        let agent = "0a1b-2c3d";
        let none = |_: &str| None;
        let role = |conv: &str, event: &str| role(&events, agent, conv, event, false, none);
        assert_eq!(role("aaaa-1", "SessionStart"), Role::Own, "the first one is the agent's");
        assert_eq!(role("aaaa-1", "UserPromptSubmit"), Role::Own);
        assert_eq!(role("aaaa-1", "PreToolUse"), Role::Own);
        assert_eq!(role("bbbb-2", "SessionStart"), Role::Sub, "started while the agent works");
        assert_eq!(role("bbbb-2", "PreToolUse"), Role::Sub);
        assert_eq!(role("aaaa-1", "PostToolUse"), Role::Own);
        // Its turn over, work left running (the subagent): still working.
        assert_eq!(super::role(&events, agent, "aaaa-1", "Stop", true, none), Role::Own);
        assert_eq!(role("cccc-3", "SessionStart"), Role::Sub, "a subagent started in the background");
        assert_eq!(role("bbbb-2", "Stop"), Role::Sub, "once a subagent's, always");
        assert_eq!(role("aaaa-1", "Stop"), Role::Own);
        assert_eq!(role("dddd-4", "SessionStart"), Role::Own, "waiting for you: /clear, its next conversation");
        // agy's word, whatever the agent does.
        assert_eq!(super::role(&events, agent, "eeee-5", "SessionStart", false, |_| Some("dddd-4".into())), Role::Sub);
        assert_eq!(role("dddd-4", "UserPromptSubmit"), Role::Own);
        forget(&events, agent);
        assert!(!events.join(format!("{agent}.agy-main")).exists());
        let _ = std::fs::remove_dir_all(&events);
    }

    /// agy's summaries name a subagent's parent: its Chat and Resume go back to the root.
    #[test]
    fn finds_a_subagent_s_root_in_agy_s_summaries() {
        let dir = std::env::temp_dir().join(format!("prism-agy-db-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("conversation_summaries.db");
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch("CREATE TABLE conversation_summaries (conversation_id text PRIMARY KEY, parent_conversation_id text NOT NULL DEFAULT '');
            INSERT INTO conversation_summaries VALUES ('main', ''), ('sub', 'main'), ('subsub', 'sub');").unwrap();
        drop(c);
        assert_eq!(parent_in(&db, "sub").as_deref(), Some("main"));
        assert_eq!(parent_in(&db, "main"), None);
        assert_eq!(parent_in(&db, "unknown"), None, "not summed up yet");
        assert_eq!(root_in(&db, "subsub"), "main");
        assert_eq!(root_in(&db, "main"), "main");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn its_plugin_calls_prism_for_prism_s_agents_only() {
        let hooks = hooks_json();
        assert_eq!(hooks["prism"]["PreToolUse"][0]["hooks"][0]["command"], "./hook.sh");
        assert_eq!(hooks["prism"]["Stop"][0]["command"], "./hook.sh", "a non-tool event takes its handlers directly");
        assert!(HOOK_SCRIPT.contains(&format!("[ \"$PRISM_CLI\" = {CLI} ]")) && HOOK_SCRIPT.contains("[ -n \"$PRISM_AGENT\" ]"));
        let dir = std::env::temp_dir().join(format!("prism-agy-plugin-{}", std::process::id()));
        write_plugin(&dir).unwrap();
        write_plugin(&dir).unwrap();
        assert!(dir.join("plugin.json").is_file() && dir.join("hook.sh").is_file());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Its screens, as captured (agy 1.5.20).
    const PERMISSION: &str = "> Run this exact shell command: mkdir -p sub && mv hello.txt sub/\n● Ran (mkdir -p sub && mv hello.txt sub/) (ctrl+o to expand)\nCommand\n────────────\nRequesting permission for:\n   mkdir -p sub && mv hello.txt sub/\nRun this command?\n> 1. Yes, run command\n  2. Yes, and always allow in this conversation for commands that start with 'mkdir'\n  3. Yes, and always allow for commands that start with 'mkdir' (Persist to settings.json)\n  4. No, cancel\n  ↑/↓ Navigate · tab Amend · ctrl+g edit/expand command\nesc to cancel                                Gemini 4 Neon · high\n";
    const IDLE: &str = "> Write an essay\n  ⎿  Interrupted · What should Antigravity CLI do instead?\n──────────\n>\n──────────\n? for shortcuts                                Gemini 4 Neon · high\n\n";
    const WORKING: &str = "● Ran (cat hello.txt) (ctrl+o to expand)\n⢿  Running command...\n──────────\n> Auto mode: edits & safe commands auto-approved (shift+tab to cycle)\n──────────\nesc to cancel                                auto · Gemini 4 Neon · high\n";

    #[test]
    fn writes_what_its_screen_says_to_its_log() {
        use crate::state::SessionStatus;
        let (mut status, mut needs) = (SessionStatus::Running, None);
        let line = apply_screen(PERMISSION, &mut status, &mut needs, None).unwrap();
        assert_eq!((line.event.as_str(), line.tool.as_deref(), line.what.as_deref()), ("PermissionRequest", Some("Bash"), Some("mkdir -p sub && mv hello.txt sub/")));
        assert_eq!((status, needs.as_deref()), (SessionStatus::WaitingTool, Some("Allow Bash: mkdir -p sub && mv hello.txt sub/")));
        // Still asked: nothing more written.
        assert!(apply_screen(PERMISSION, &mut status, &mut needs, None).is_none());
        // Answered in its terminal.
        assert_eq!(apply_screen(WORKING, &mut status, &mut needs, None).unwrap().event, "PermissionReplied");
        assert_eq!((status, needs.as_deref()), (SessionStatus::Running, None));
        assert!(apply_screen(WORKING, &mut status, &mut needs, None).is_none());
        // Its menu still there, its header pushed off: still waiting.
        let cut = PERMISSION.split_once("   mkdir -p sub && mv hello.txt sub/\n").unwrap().1;
        let mut waiting = SessionStatus::WaitingTool;
        assert!(apply_screen(cut, &mut waiting, &mut needs.clone(), None).is_none());
        assert!(apply_screen("Running command...\n", &mut waiting, &mut needs.clone(), None).is_none(), "nothing known: unchanged");
        assert_eq!(waiting, SessionStatus::WaitingTool);
        // In the background: a permission is read, its prompt back is no interruption; once answered,
        // its prompt back at once says so (its log puts it back in the background).
        let mut background = SessionStatus::Background;
        assert!(apply_screen(IDLE, &mut background, &mut needs.clone(), Some(std::time::Instant::now() - IDLE_FOR)).is_none());
        assert_eq!(apply_screen(PERMISSION, &mut background, &mut needs.clone(), None).unwrap().event, "PermissionRequest");
        assert_eq!(apply_screen(IDLE, &mut background, &mut needs.clone(), None).unwrap().event, "PermissionReplied");
        // Its prompt back: only after a while (its `Stop` comes first at a turn's end).
        assert!(apply_screen(IDLE, &mut status, &mut needs, None).is_none());
        assert!(apply_screen(IDLE, &mut status, &mut needs, Some(std::time::Instant::now())).is_none());
        let long_ago = std::time::Instant::now() - IDLE_FOR;
        assert_eq!(apply_screen(IDLE, &mut status, &mut needs, Some(long_ago)).unwrap().event, "Interrupt");
        assert_eq!(status, SessionStatus::NeedsYou);
    }

    /// What Prism keeps of each agent: its menu seen again just after Prism answered it is the one
    /// answered; its prompt back is counted from when it was first seen.
    #[test]
    fn keeps_what_it_saw_of_each_agent() {
        use crate::{state::SessionStatus, status::CliWatch};
        let mut watch = Watch::default();
        let (mut status, mut needs) = (SessionStatus::Running, None);
        watch.answered("a1");
        assert!(watch.apply_one("a1", PERMISSION, &mut status, &mut needs).is_none(), "the menu just answered");
        assert_eq!((status, needs.as_deref()), (SessionStatus::Running, None));
        assert_eq!(watch.apply_one("a2", PERMISSION, &mut status, &mut needs).unwrap().event, "PermissionRequest", "another agent's");
        assert_eq!(needs.as_deref(), Some("Allow Bash: mkdir -p sub && mv hello.txt sub/"));
        let (mut status, mut needs) = (SessionStatus::Running, None);
        assert!(watch.apply_one("a3", IDLE, &mut status, &mut needs).is_none());
        assert!(watch.idle_since.contains_key("a3"), "its prompt back, noted");
        watch.idle_since.insert("a3".into(), Instant::now() - IDLE_FOR);
        assert_eq!(watch.apply_one("a3", IDLE, &mut status, &mut needs).unwrap().event, "Interrupt");
        assert!(!watch.idle_since.contains_key("a3"), "no longer working: forgotten");
    }

    fn status(used_percentage: f64) -> Value {
        json!({
            "product": "antigravity", "agent_state": "idle",
            "model": { "id": "Gemini 4 Neon (High)", "display_name": "Gemini 4 Neon (High)" },
            "context_window": { "context_window_size": 1_048_576, "used_percentage": used_percentage, "total_input_tokens": 13788 },
            "transcript_path": "/secret/transcript.jsonl"
        })
    }

    /// Its status line, many times a second: its script leaves what agy tells it for Prism and
    /// shows the text Prism made of it; Prism's refresh logs its context when it changed.
    #[cfg(unix)]
    #[test]
    fn its_status_line_goes_through_a_file() {
        use std::io::Write as _;
        assert!(is_status(&status(1.0)) && !is_status(&json!({ "hookEventName": "Stop", "conversationId": "c" })));
        let work = std::env::temp_dir().join(format!("prism-agy-status-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        let script = write_status_script(&work).unwrap();
        assert_eq!(write_status_script(&work).unwrap(), script);
        assert_eq!(settings_json(&work, "prism hook").unwrap()["statusLine"]["command"], crate::hook::quote(&script.display().to_string()));
        let events = work.join("events");
        let run = |agent: &str, cli: &str, v: &Value| -> String {
            let pipe = std::process::Stdio::piped;
            let mut child = std::process::Command::new(&script).env("PRISM_CLI", cli).env("PRISM_AGENT", agent).env("PRISM_EVENTS", &events).stdin(pipe()).stdout(pipe()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(v.to_string().as_bytes()).unwrap();
            String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
        };
        let agent = "1baa9fd3-0223";
        assert_eq!(run(agent, CLI, &status(1.3149261474609375)), "", "nothing made of it yet");
        let mut seen = StatusSeen::default();
        read_status(&events, agent, &mut seen);
        read_status(&events, agent, &mut seen);
        assert_eq!(run(agent, CLI, &status(2.0)), "Gemini 4 Neon (High) · 1% context\n");
        read_status(&events, agent, &mut seen);
        assert_eq!(run(agent, CLI, &status(2.0)), "Gemini 4 Neon (High) · 2% context\n");
        read_status(&events, agent, &mut seen);
        let log = std::fs::read_to_string(events.join(format!("{agent}.jsonl"))).unwrap();
        let lines: Vec<crate::hook::Line> = log.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2, "written when it changed only: {log}");
        // Prism restarted: what its log last says is not written again.
        read_status(&events, agent, &mut StatusSeen::default());
        assert_eq!(std::fs::read_to_string(events.join(format!("{agent}.jsonl"))).unwrap(), log, "not again after a restart");
        assert_eq!(lines[0].event, "Context");
        assert_eq!(lines[0].context, Some(crate::context::ContextUse { used: 13788, size: Some(1_048_576), compaction: None }));
        assert_eq!(lines[0].model.as_deref(), Some("Gemini 4 Neon (High)"));
        assert!(!log.contains("secret"));
        // Not one of Prism's Antigravity CLI agents, or an id that is no id: nothing left.
        assert_eq!(run("../x", CLI, &status(3.0)), "");
        assert_eq!(run("2c0ffee0-0001", "claude", &status(3.0)), "");
        assert!(!work.join("x.agy-status").exists() && !events.join("2c0ffee0-0001.agy-status").exists());
        // `prism hook`'s way, where the script does not run: the same file, its text at once.
        let other = "5e1f-0002";
        assert_eq!(hand_over(&events, Some(other), &status(3.0).to_string(), &status(3.0)), "Gemini 4 Neon (High) · 3% context");
        read_status(&events, other, &mut StatusSeen::default());
        assert_eq!(std::fs::read_to_string(events.join(format!("{other}.agy-line"))).unwrap(), "Gemini 4 Neon (High) · 3% context\n");
        forget(&events, agent);
        assert!(!events.join(format!("{agent}.agy-status")).exists() && !events.join(format!("{agent}.agy-line")).exists());
        let _ = std::fs::remove_dir_all(&work);
    }

    #[test]
    fn reads_what_its_screen_says() {
        assert_eq!(screen(PERMISSION), Screen::Permission { what: Some("mkdir -p sub && mv hello.txt sub/".into()) });
        assert_eq!(screen(IDLE), Screen::Idle);
        assert_eq!(screen(WORKING), Screen::Working);
        assert_eq!(screen(""), Screen::Other);
        // A long command: its header off the screen, its menu still there.
        let cut = PERMISSION.split_once("   mkdir -p sub && mv hello.txt sub/\n").unwrap().1;
        assert_eq!(screen(cut), Screen::Permission { what: None });
        // A reply listing « 1. Yes / 2. No » in its history: no menu.
        let listed = format!("● Options:\n  1. Yes, keep it\n  2. No, drop it\n{IDLE}");
        assert_eq!(screen(&listed), Screen::Idle);
        // Its question's menu, « Yes / No » as its choices: no permission.
        let question = "Question\n────────────\nQuestion 2/2: Would you like to continue?\n> 1. (Recommended) Yes\n  2. No\n  3. Write-in...\n  ↑/↓ Navigate · ← Back · enter Submit All · esc Skip\nesc to cancel        auto · Gemini 4 Neon · high";
        assert_eq!(screen(question), Screen::Other);
    }
}
