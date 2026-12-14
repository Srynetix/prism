//! `prism mcp`: the MCP server an agent CLI starts (JSON-RPC 2.0, one message per line on standard
//! input and output). What it knows of Prism itself — the help, the reference, the schema, the
//! guide — it carries; what is live — the config, Problems, the blocks, the proposals — it asks the
//! running Prism of the profile, on its socket (`host`). Prism stopped, the live tools say so.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{atomic::AtomicU64, Arc},
    time::{Duration, Instant},
};

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::{oneshot, watch, Mutex},
};

use super::docs;

/// The protocol versions it speaks, newest first.
const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// The reconnection's pace, Prism gone: at once, then from `FIRST` doubled up to `MAX`.
const FIRST: Duration = Duration::from_millis(200);
const MAX: Duration = Duration::from_secs(5);
/// How long a call waits for Prism while it may be coming back (starting, restarting).
const GRACE: Duration = Duration::from_secs(2);
/// Gone longer than this, Prism is stopped rather than restarting: a call says so at once.
const RESTARTING: Duration = Duration::from_secs(10);

/// The calls waiting for their answer, by id; `None` once Prism closed the connection.
type Waiting = Arc<std::sync::Mutex<Option<HashMap<u64, oneshot::Sender<Value>>>>>;

/// The running Prism, reached on its socket: one connection, its answers matched by id.
struct Link {
    write: Mutex<Box<dyn tokio::io::AsyncWrite + Send + Unpin>>,
    pending: Waiting,
    next: AtomicU64,
    hello: Value,
}

impl Link {
    /// Connected and greeted; with what resolves when Prism closes the connection.
    async fn open(at: &Endpoint, client: &str, aside: bool) -> Result<(Self, oneshot::Receiver<()>)> {
        let (read, write) = at.connect().await?;
        let pending: Waiting = Arc::new(std::sync::Mutex::new(Some(HashMap::new())));
        let waiting = pending.clone();
        let (gone, closed) = oneshot::channel();
        tokio::spawn(async move {
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                let tx = v.get("id").and_then(Value::as_u64).and_then(|id| waiting.lock().unwrap().as_mut()?.remove(&id));
                if let Some(tx) = tx {
                    let _ = tx.send(v);
                }
            }
            // Prism went: whoever waits learns it, and no call is taken any more.
            waiting.lock().unwrap().take();
            let _ = gone.send(());
        });
        let mut link = Self { write: Mutex::new(write), pending, next: AtomicU64::new(1), hello: Value::Null };
        let mode = if aside {
            "aside"
        } else if in_assistant() {
            "assistant"
        } else {
            ""
        };
        link.hello = link.call("hello", json!({ "client": client, "agent": std::env::var("PRISM_AGENT").unwrap_or_default(), "key": std::env::var("PRISM_ASSISTANT_KEY").unwrap_or_default(), "mode": mode })).await?;
        Ok((link, closed))
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let rx = {
            let mut pending = self.pending.lock().unwrap();
            let map = pending.as_mut().ok_or(Lost::Before)?;
            let (tx, rx) = oneshot::channel();
            map.insert(id, tx);
            rx
        };
        let line = format!("{}\n", json!({ "id": id, "method": method, "params": params }));
        if self.write.lock().await.write_all(line.as_bytes()).await.is_err() {
            if let Some(map) = self.pending.lock().unwrap().as_mut() {
                map.remove(&id);
            }
            return Err(Lost::Before.into());
        }
        let answer = rx.await.map_err(|_| Lost::During)?;
        if let Some(e) = answer.get("error").and_then(Value::as_str) {
            bail!("{e}");
        }
        Ok(answer.get("result").cloned().unwrap_or(Value::Null))
    }

    fn alive(&self) -> bool {
        self.pending.lock().unwrap().is_some()
    }
}

/// The connection lost under a call: before Prism had it (safe to ask again once back), or while
/// it was being answered (done or not, nobody knows).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lost {
    Before,
    During,
}

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Lost::Before => "Prism closed the connection",
            Lost::During => "Prism closed the connection while answering",
        })
    }
}

impl std::error::Error for Lost {}

type Halves = (Box<dyn tokio::io::AsyncRead + Send + Unpin>, Box<dyn tokio::io::AsyncWrite + Send + Unpin>);

/// Where the running Prism listens: the profile's socket (a named pipe on Windows), and the folder
/// it must be private to (`prism_sys::ipc`).
struct Endpoint {
    at: PathBuf,
    home: PathBuf,
}

impl Endpoint {
    fn profile() -> Self {
        Self { at: prism_core::mcp::endpoint(), home: prism_core::profile::data_base() }
    }

    /// This account's only: another account's under our name never hears the agents, nor answers them.
    async fn connect(&self) -> Result<Halves> {
        let stream = match prism_sys::ipc::connect(&self.at, &self.home).await {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Err(e.into()),
            Err(e) => return Err(e).with_context(|| format!("Prism is not running for the profile {} (no {})", prism_core::profile::active(), self.at.display())),
        };
        let (read, write) = tokio::io::split(stream);
        Ok((Box::new(read), Box::new(write)))
    }
}

/// Where the connection to Prism stands.
#[derive(Clone)]
enum State {
    /// Not tried yet.
    Idle,
    Up(Arc<Link>),
    /// Unreachable `since` then, for this reason; tried again in the background.
    Down { since: Instant, why: String },
}

/// The connection to the running Prism, kept: opened at the first need, then opened again
/// whenever Prism closes it (a restart, a new build), at a growing pace while it is away. The
/// MCP server never ends for it: the live tools say Prism is away, the others answer.
struct Conn {
    at: Endpoint,
    aside: bool,
    client: std::sync::Mutex<String>,
    state: watch::Sender<State>,
    started: std::sync::atomic::AtomicBool,
    /// Prism's language, as its last `hello` said.
    language: std::sync::Mutex<String>,
}

impl Conn {
    fn new(at: Endpoint, aside: bool, client: &str) -> Arc<Self> {
        Arc::new(Self { at, aside, client: std::sync::Mutex::new(client.into()), state: watch::Sender::new(State::Idle), started: Default::default(), language: std::sync::Mutex::new("en".into()) })
    }

    /// The background reconnection, started once.
    fn start(self: &Arc<Self>) {
        if !self.started.swap(true, std::sync::atomic::Ordering::SeqCst) {
            tokio::spawn(self.clone().keep());
        }
    }

    async fn keep(self: Arc<Self>) {
        let mut pause = FIRST;
        loop {
            let client = self.client.lock().unwrap().clone();
            match Link::open(&self.at, &client, self.aside).await {
                Ok((link, closed)) => {
                    if let Some(l) = link.hello.get("language").and_then(Value::as_str) {
                        *self.language.lock().unwrap() = if l == "fr" { "fr" } else { "en" }.into();
                    }
                    self.state.send_replace(State::Up(Arc::new(link)));
                    let _ = closed.await;
                    self.state.send_replace(State::Down { since: Instant::now(), why: Lost::Before.to_string() });
                    // Back at once if it was only a restart; not in a loop if it closes as soon as open.
                    pause = FIRST;
                    tokio::time::sleep(FIRST).await;
                }
                Err(e) => {
                    self.state.send_modify(|s| {
                        let since = match s {
                            State::Down { since, .. } => *since,
                            _ => Instant::now(),
                        };
                        *s = State::Down { since, why: format!("{e:#}") };
                    });
                    tokio::time::sleep(pause).await;
                    pause = (pause * 2).min(MAX);
                }
            }
        }
    }

    /// The running Prism: connected, or awaited a moment while it may be coming back.
    async fn link(self: &Arc<Self>) -> Result<Arc<Link>> {
        self.start();
        let mut rx = self.state.subscribe();
        let deadline = tokio::time::Instant::now() + GRACE;
        loop {
            let why = match &*rx.borrow_and_update() {
                State::Up(l) if l.alive() => return Ok(l.clone()),
                State::Down { since, why } if since.elapsed() > RESTARTING => return Err(self.away(why)),
                State::Down { why, .. } => Some(why.clone()),
                _ => None,
            };
            match tokio::time::timeout_at(deadline, rx.changed()).await {
                Ok(Ok(())) => {}
                _ => return Err(self.away(why.as_deref().unwrap_or("not answering yet"))),
            }
        }
    }

    /// Connected now, without waiting.
    fn up(&self) -> bool {
        matches!(&*self.state.borrow(), State::Up(l) if l.alive())
    }

    fn language(&self) -> String {
        self.language.lock().unwrap().clone()
    }

    /// Prism away, as a tool says it: what to do, and why.
    fn away(&self, why: &str) -> anyhow::Error {
        if self.language() == "fr" {
            anyhow!("Prism est indisponible, reconnexion en cours ({why}). Réessayez dans quelques secondes ; l’aide, la référence et le schéma répondent toujours.")
        } else {
            anyhow!("Prism is unavailable, reconnecting ({why}). Try again in a few seconds; the help, the reference and the schema still answer.")
        }
    }

    /// The connection lost while Prism was answering: done or not, the agent checks; what waited
    /// for the user (a proposal) went with that Prism.
    fn lost(&self) -> anyhow::Error {
        if self.language() == "fr" {
            anyhow!("Prism s’est arrêté avant de répondre (redémarrage ?), reconnexion en cours. Cet appel a pu être fait ou non : vérifiez avant de le refaire. Une proposition en attente de l’utilisateur est perdue avec lui : proposez-la de nouveau si elle vaut encore.")
        } else {
            anyhow!("Prism stopped before answering (restarting?), reconnecting. This call may or may not have been done: check before making it again. A proposal waiting for the user is gone with it: propose it again if it still holds.")
        }
    }

    async fn live(self: &Arc<Self>, method: &str, params: Value) -> Result<Value> {
        let link = self.link().await?;
        if link.hello.get("enabled") == Some(&Value::Bool(false)) {
            bail!(
                "{}",
                if self.aside {
                    "[agents.aside] enabled is off in this Prism"
                } else if in_assistant() {
                    "[agents.assistant] enabled is off in this Prism"
                } else {
                    "[mcp] enabled is off in this Prism: prism mcp answers nothing"
                }
            );
        }
        let mut answer = link.call(method, params.clone()).await;
        // Never sent: asked again, once, of the Prism back meanwhile.
        if answer.as_ref().err().and_then(|e| e.downcast_ref::<Lost>()) == Some(&Lost::Before) {
            answer = self.link().await?.call(method, params).await;
        }
        answer.map_err(|e| match e.downcast_ref::<Lost>() {
            Some(Lost::During) => self.lost(),
            Some(Lost::Before) => self.away(&e.to_string()),
            None => e,
        })
    }
}

/// The server's state across requests.
struct Server {
    /// `prism mcp aside`: the « in passing » tools only (`suggest_task`, `dismiss_task`, `done_task`).
    aside: bool,
    conn: Arc<Conn>,
    out: Mutex<tokio::io::Stdout>,
}

impl Server {
    fn new(at: Endpoint, aside: bool, client: &str) -> Self {
        Self { aside, conn: Conn::new(at, aside, client), out: Mutex::new(tokio::io::stdout()) }
    }

    async fn live(&self, method: &str, params: Value) -> Result<Value> {
        self.conn.live(method, params).await
    }

    /// Prism's language: as it last said, without waiting for it (the docs answer Prism away).
    fn language(&self) -> String {
        self.conn.start();
        self.conn.language()
    }

    async fn send(&self, msg: Value) {
        let mut out = self.out.lock().await;
        let _ = out.write_all(format!("{msg}\n").as_bytes()).await;
        let _ = out.flush().await;
    }
}

/// Serves MCP on standard input and output until the CLI closes it; `aside`: the « in passing »
/// tools only. Prism stopped or restarting does not end it (`Conn`).
pub async fn run(aside: bool) -> Result<()> {
    let server = Arc::new(Server::new(Endpoint::profile(), aside, "agent"));
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            server.send(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "parse error" } })).await;
            continue;
        };
        let server = server.clone();
        tokio::spawn(async move {
            let id = msg.get("id").cloned();
            let method = msg.get("method").and_then(Value::as_str).unwrap_or_default().to_string();
            let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
            // A notification (no id): nothing answered.
            let Some(id) = id else { return };
            let reply = match server.request(&method, params).await {
                Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                Err(RpcError(code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
            };
            server.send(reply).await;
        });
    }
    Ok(())
}

struct RpcError(i64, String);

impl Server {
    async fn request(&self, method: &str, params: Value) -> std::result::Result<Value, RpcError> {
        match method {
            "initialize" => {
                if let Some(name) = params.pointer("/clientInfo/name").and_then(Value::as_str) {
                    *self.conn.client.lock().unwrap() = name.to_string();
                }
                let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(VERSIONS[0]);
                let version = VERSIONS.iter().find(|v| **v == asked).copied().unwrap_or(VERSIONS[0]);
                if self.aside {
                    return Ok(json!({
                        "protocolVersion": version,
                        "capabilities": { "tools": {} },
                        "serverInfo": { "name": "prism", "title": "Prism", "version": prism_core::packs::PRISM },
                        "instructions": ASIDE_INSTRUCTIONS,
                    }));
                }
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {}, "resources": {} },
                    "serverInfo": { "name": "prism", "title": "Prism", "version": prism_core::packs::PRISM },
                    "instructions": format!(
                        "{}{}{}",
                        if in_assistant() { format!("{}\n\n", super::assistant::INSTRUCTIONS) } else { String::new() },
                        prism_core::mcp::skill_body(),
                        if in_agent() { format!("\n\n{ASIDE_INSTRUCTIONS}") } else { String::new() }
                    ),
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": if self.aside { aside_tools() } else { listed() } })),
            "resources/list" => Ok(json!({ "resources": if self.aside { json!([]) } else { resources() } })),
            "resources/templates/list" => Ok(json!({ "resourceTemplates": [{ "uriTemplate": "prism://help/{page}", "name": "help", "description": "A page of Prism's help (prism://help/05-mrs), in Prism's language", "mimeType": "text/markdown" }] })),
            "resources/read" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or_default().to_string();
                match self.read(&uri).await {
                    Ok((mime, text)) => Ok(json!({ "contents": [{ "uri": uri, "mimeType": mime, "text": text }] })),
                    Err(e) => Err(RpcError(-32002, format!("{e:#}"))),
                }
            }
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                Ok(match self.call(&name, args).await {
                    Ok(v) => json!({ "content": [{ "type": "text", "text": text_of(&v) }] }),
                    Err(e) => json!({ "content": [{ "type": "text", "text": format!("{e:#}") }], "isError": true }),
                })
            }
            other => Err(RpcError(-32601, format!("no method {other}"))),
        }
    }

    async fn read(&self, uri: &str) -> Result<(&'static str, String)> {
        let md = "text/markdown";
        let toml = "application/toml";
        Ok(match uri {
            "prism://config/example" => (toml, docs::EXAMPLE.to_string()),
            "prism://config/pack-example" => (toml, docs::PACK_EXAMPLE.to_string()),
            "prism://config/schema" => ("application/json", serde_json::to_string_pretty(super::schema())?),
            "prism://config/current" => (toml, string(self.live("config_current", json!({})).await?)),
            "prism://config/merged" => (toml, string(self.live("config_merged", json!({})).await?)),
            "prism://blocks" => ("application/json", serde_json::to_string_pretty(&self.live("blocks", json!({})).await?)?),
            "prism://packs" => ("application/json", serde_json::to_string_pretty(&self.live("packs", json!({})).await?)?),
            "prism://skill" => (md, prism_core::mcp::SKILL.to_string()),
            "prism://guide/modules" => (md, docs::guide_modules()),
            "prism://guide/sdk" => ("text/x-rust", docs::SDK.to_string()),
            "prism://guide/web-sdk" => ("text/typescript", docs::WEB_SDK.to_string()),
            other => {
                if let Some(page) = other.strip_prefix("prism://help/") {
                    let (lang, page) = match page.split_once('/') {
                        Some((l, p)) if l.len() == 2 => (l.to_string(), p),
                        _ => (self.language(), page),
                    };
                    (md, docs::help(&lang, page).with_context(|| format!("no help page {page}: {}", docs::help_pages().join(", ")))?.to_string())
                } else if let Some(file) = other.strip_prefix("prism://guide/example-block/") {
                    let (_, text) = docs::EXAMPLE_BLOCK.iter().find(|(p, _)| p.ends_with(&format!("/{file}"))).with_context(|| format!("no file {file} in the example module"))?;
                    ("text/plain", text.to_string())
                } else {
                    bail!("no resource {other}")
                }
            }
        })
    }

    async fn call(&self, name: &str, args: Value) -> Result<Value> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_string);
        if self.aside && !matches!(name, "suggest_task" | "dismiss_task" | "done_task") {
            bail!("no tool {name}");
        }
        // « In passing » is for the agents Prism launches: not listed, not answered elsewhere.
        if !self.aside && !in_agent() && matches!(name, "suggest_task" | "dismiss_task" | "done_task") {
            bail!("no tool {name}");
        }
        if name.starts_with("assistant_") && (self.aside || !in_assistant()) {
            bail!("no tool {name}");
        }
        match name {
            "suggest_task" | "dismiss_task" | "done_task" => self.live(name, args).await,
            n if n.starts_with("assistant_") => self.live(n, args).await,
            "prism_search_docs" => {
                let query = s("query").context("query")?;
                let found = docs::search(&query, &self.language(), super::schema(), 8);
                Ok(if found.is_empty() { json!("nothing found: other words, or read prism://config/example") } else { serde_json::to_value(found)? })
            }
            "prism_explain_key" => {
                let path = s("path").context("path")?;
                match self.live("explain_key", json!({ "path": path })).await {
                    Ok(v) => Ok(v),
                    // Prism stopped: what the schema alone tells.
                    Err(e) if !self.conn.up() => {
                        let schema = super::schema();
                        let entry = prism_core::schema::key(schema, &path).with_context(|| format!("no key {path} in the schema"))?;
                        let table = path.split(['.', '[']).next().unwrap_or(&path);
                        Ok(json!({ "key": path, "schema": prism_core::schema::summary(schema, entry), "settings_page": prism_core::schema::settings_page(table, path.split('.').nth(1)), "current": format!("unknown: {e:#}") }))
                    }
                    Err(e) => Err(e),
                }
            }
            "prism_validate" => self.live("validate", json!({ "toml": s("toml").context("toml")?, "whole": args.get("whole").and_then(Value::as_bool).unwrap_or(false) })).await,
            "prism_problems" => self.live("problems", json!({})).await,
            "prism_layout" => self.live("layout", json!({})).await,
            "prism_propose_config" => self.live("propose_config", json!({ "toml": s("toml").context("toml")?, "why": s("why").unwrap_or_default(), "whole": args.get("whole").and_then(Value::as_bool).unwrap_or(false) })).await,
            "prism_propose_layout" => self.live("propose_layout", json!({ "views": s("views").context("views")?, "why": s("why").unwrap_or_default() })).await,
            "prism_wait_proposal" => self.live("wait_proposal", json!({ "id": args.get("id").and_then(Value::as_u64).context("id")? })).await,
            "prism_run_custom_block" => self.live("run_custom_block", args).await,
            "prism_create_custom_block" => self.live("create_custom_block", args).await,
            other => bail!("no tool {other}"),
        }
    }
}

fn string(v: Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())
}

/// A tool's answer as text: a string as it is, anything else as indented JSON.
fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        v => serde_json::to_string_pretty(v).unwrap_or_default(),
    }
}

/// Every tool of the whole server: Prism's, the « in passing » ones in an agent of Prism's, the
/// assistant's in its conversations.
fn listed() -> Value {
    let mut all = tools();
    if let Value::Array(t) = &mut all {
        if in_agent()
            && let Value::Array(a) = aside_tools()
        {
            t.extend(a);
        }
        if in_assistant()
            && let Value::Array(a) = super::assistant::tools()
        {
            t.extend(a);
        }
    }
    all
}

/// A conversation of Prism's assistant (`PRISM_ASSISTANT`, set by Prism as it launches one): its
/// tools listed (the running Prism checks the agent is one).
fn in_assistant() -> bool {
    in_agent() && std::env::var("PRISM_ASSISTANT").is_ok_and(|v| v == "1")
}

/// Launched by Prism: an agent of its own (`PRISM_AGENT`), which may flag tasks in passing.
fn in_agent() -> bool {
    std::env::var("PRISM_AGENT").is_ok_and(|a| !a.is_empty())
}

/// What the « in passing » tools are for, as the server's instructions.
const ASIDE_INSTRUCTIONS: &str = "Prism shows the user what you flag with suggest_task: a task worth doing that is OUT of what you were asked (dead code, a stale doc, a missing test, a TODO you confirmed, the same bug elsewhere, a flaw seen in passing). The user launches it in another agent, chains it after you, sends it back to you in this session, makes it a ticket or dismisses it; you are told at your next tool call. Do not do such a task yourself, and do not mention it in your final summary instead: call suggest_task, then carry on with your own task. One exception: a task the user sends back to you comes as a prompt naming its task_id; do that one when the prompt says, then call done_task.";

/// `suggest_task` and `dismiss_task`, as Claude Desktop's `spawn_task` and `dismiss_task`; and
/// `done_task`, for one sent back to the agent's session.
fn aside_tools() -> Value {
    let obj = |props: Value, required: &[&str]| json!({ "type": "object", "properties": props, "required": required });
    json!([
        {
            "name": "suggest_task",
            "title": "Flag a task in passing",
            "description": "Flag a task you noticed that is out of the scope of what you were asked: Prism shows it to the user, who can launch it in another agent, run it after you, make it a ticket, or dismiss it. Returns at once with a task_id: carry on with your own task. Use it for real, concrete work: dead code, a stale doc, a missing test, a confirmed TODO, the same bug elsewhere, a security flaw seen in passing. Do NOT use it for vague remarks, for trivial fixes you can make right now within your task, for unsure hunches, nor for what your task already covers. Use this tool rather than a sentence of your final summary for such a task. The prompt must stand on its own: another agent, without your context, does it from that prompt alone (paths, what is wrong, what done means). If an answer says already: launched, ticket or dismissed, it was dealt with: do not propose it again.",
            "inputSchema": obj(json!({
                "title": { "type": "string", "description": "Imperative, under 60 characters (\"Remove the unused VAT helper\")" },
                "tldr": { "type": "string", "description": "One or two sentences for the user: what and why" },
                "prompt": { "type": "string", "description": "A self-contained prompt for the agent that will do it: files, what is wrong, what done means" },
                "files": { "type": "array", "items": { "type": "string" }, "description": "The paths concerned, relative to the repository" },
                "kind": { "type": "string", "description": "The kind of work, if one of Prism's kinds fits (Development, Review…)" },
                "needs_current_branch": { "type": "boolean", "description": "True if it depends on your changes not merged yet: it then starts from your branch" }
            }), &["title", "tldr", "prompt"]),
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false }
        },
        {
            "name": "dismiss_task",
            "title": "Withdraw a task flagged in passing",
            "description": "Withdraw a task you flagged with suggest_task that is no longer worth doing: you did it after all within your task, or you were wrong.",
            "inputSchema": obj(json!({ "task_id": { "type": "integer" }, "why": { "type": "string", "description": "A few words for the user" } }), &["task_id"]),
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false }
        },
        {
            "name": "done_task",
            "title": "Mark a task in passing done",
            "description": "Mark done a task in passing the user sent back to you in this session (its prompt names its task_id), once you have done it: Prism shows it done to the user.",
            "inputSchema": obj(json!({ "task_id": { "type": "integer" }, "summary": { "type": "string", "description": "One line on what you did" } }), &["task_id"]),
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false }
        }
    ])
}

fn tools() -> Value {
    let obj = |props: Value, required: &[&str]| json!({ "type": "object", "properties": props, "required": required });
    let read_only = json!({ "readOnlyHint": true, "openWorldHint": false });
    let proposes = json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false });
    json!([
        { "name": "prism_search_docs", "title": "Search Prism's docs", "description": "Search Prism's help pages, its commented config reference (config.example.toml) and the config schema. Returns the best passages with where they are.", "inputSchema": obj(json!({ "query": { "type": "string", "description": "Words about what to do or show (any language)" } }), &["query"]), "annotations": read_only },
        { "name": "prism_explain_key", "title": "Explain a setting", "description": "A config key (forge.bare_mr_repo, repos[].forge, agents.claude.model): its type, default, current value, whether it comes from config.toml or a pack, what reads it and its Settings page.", "inputSchema": obj(json!({ "path": { "type": "string", "description": "Dotted path; [] for every entry of a list, [name] for one" } }), &["path"]), "annotations": read_only },
        { "name": "prism_validate", "title": "Check a config change", "description": "Check a TOML fragment (merged into config.toml: tables key by key, [[x]] entries by their id or name, otherwise added) or a whole file, without writing anything: syntax, packs, types against the schema, references (repositories, pages, custom blocks).", "inputSchema": obj(json!({ "toml": { "type": "string" }, "whole": { "type": "boolean", "description": "toml is the whole config.toml, not a fragment" } }), &["toml"]), "annotations": read_only },
        { "name": "prism_problems", "title": "Prism's problems", "description": "Prism's current warnings and errors: the config's, its sources', the tables nothing reads, what waits for a restart.", "inputSchema": obj(json!({}), &[]), "annotations": read_only },
        { "name": "prism_layout", "title": "Prism's pages", "description": "The pages ([[views]]) and their blocks, as TOML.", "inputSchema": obj(json!({}), &[]), "annotations": read_only },
        { "name": "prism_propose_config", "title": "Propose a config change", "description": "Propose a change of config.toml: Prism shows the user the diff and they apply it, refuse it (the reason comes back) or edit it. Waits for that answer (status applied, refused, applied_modified; or waiting: then call prism_wait_proposal). Never write config.toml yourself. An invalid change is not shown: its errors come back.", "inputSchema": obj(json!({ "toml": { "type": "string", "description": "A fragment merged into config.toml, or the whole file with whole" }, "why": { "type": "string", "description": "One sentence for the user: what it does and why" }, "whole": { "type": "boolean" } }), &["toml", "why"]), "annotations": proposes },
        { "name": "prism_propose_layout", "title": "Propose pages", "description": "Propose the pages: [[views]] entries that replace the current ones whole (see prism_layout). Waits for the user's answer, as prism_propose_config.", "inputSchema": obj(json!({ "views": { "type": "string", "description": "TOML with [[views]] entries only" }, "why": { "type": "string" } }), &["views", "why"]), "annotations": proposes },
        { "name": "prism_wait_proposal", "title": "Wait for a proposal's answer", "description": "Keep waiting for the user's answer to a proposal whose call returned status waiting.", "inputSchema": obj(json!({ "id": { "type": "integer" } }), &["id"]), "annotations": read_only },
        { "name": "prism_run_custom_block", "title": "Test a custom block", "description": "Run a custom block once, untrusted, in a sandbox (no home folder, no token, a temporary folder, outbound network, 20 s, 256 MB): its JSON output and whether it follows the contract of its kind. Nothing is shown nor kept. Give spec (the [[custom_blocks]] entry, as TOML or an object) or the id of one in the config.", "inputSchema": obj(json!({ "spec": { "description": "The entry: id, label, command or script, args, every_seconds, env, actions…" }, "id": { "type": "string" } }), &[]), "annotations": { "readOnlyHint": true, "openWorldHint": true } },
        { "name": "prism_create_custom_block", "title": "Propose a custom block", "description": "Propose a new custom block (or a change of one): the user reads its script and trusts it in Prism as they add it. Test it first with prism_run_custom_block and pass that result as test. Waits for the answer, as prism_propose_config. Place it on a page with prism_propose_layout (custom:<id>).", "inputSchema": obj(json!({ "spec": { "description": "The [[custom_blocks]] entry, as TOML or an object" }, "why": { "type": "string" }, "test": { "description": "What prism_run_custom_block gave" } }), &["spec", "why"]), "annotations": proposes },
    ])
}

fn resources() -> Value {
    let r = |uri: &str, name: &str, description: &str, mime: &str| json!({ "uri": uri, "name": name, "description": description, "mimeType": mime });
    let mut list = vec![
        r("prism://skill", "skill", "What Prism is, its words, which tool to call when", "text/markdown"),
        r("prism://config/example", "config.example.toml", "The commented reference of every setting", "application/toml"),
        r("prism://config/pack-example", "packs/example.toml", "A team pack, commented", "application/toml"),
        r("prism://config/schema", "schema", "JSON schema of every table, with what reads it and its Settings page", "application/json"),
        r("prism://config/current", "config.toml", "The user's config.toml (secrets hidden; Prism running)", "application/toml"),
        r("prism://config/merged", "merged config", "config.toml over its packs, as Prism reads it (Prism running)", "application/toml"),
        r("prism://blocks", "blocks", "The blocks known, their state and the pages placing them (Prism running)", "application/json"),
        r("prism://packs", "packs", "The packs installed, their source and the tables they set (Prism running)", "application/json"),
        r("prism://guide/modules", "guide: modules", "Writing a module: a team's blocks loaded at run time", "text/markdown"),
        r("prism://guide/sdk", "prism-module sdk", "What a module's back end (Rust, WebAssembly) may use of Prism", "text/x-rust"),
        r("prism://guide/web-sdk", "@prism/sdk", "What a module's window side may use of Prism", "text/typescript"),
    ];
    for (path, _) in docs::EXAMPLE_BLOCK {
        let file = path.rsplit('/').next().unwrap_or(path);
        let uri = format!("prism://guide/example-block/{file}");
        list.push(r(&uri, &format!("example block: {path}"), "The example module hello, a whole module as a model", "text/plain"));
    }
    for page in docs::help_pages() {
        list.push(r(&format!("prism://help/{page}"), &format!("help: {page}"), "A page of Prism's help", "text/markdown"));
    }
    Value::Array(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Prism that is not there.
    fn nowhere() -> Endpoint {
        let dir = std::env::temp_dir().join(format!("prism-mcp-none-{}", std::process::id()));
        Endpoint { at: dir.join("mcp.sock"), home: dir }
    }

    fn server() -> Server {
        Server::new(nowhere(), false, "test")
    }

    #[tokio::test]
    async fn initialize_lists_and_reads_without_prism() {
        let s = server();
        let init = s.request("initialize", json!({ "protocolVersion": "2025-03-26", "clientInfo": { "name": "claude-code" } })).await.ok().unwrap();
        assert_eq!(init["protocolVersion"], "2025-03-26");
        assert!(init["instructions"].as_str().unwrap().starts_with("# Prism"));
        let tools = s.request("tools/list", json!({})).await.ok().unwrap();
        assert!(tools["tools"].as_array().unwrap().iter().any(|t| t["name"] == "prism_propose_config"));
        let example = s.request("resources/read", json!({ "uri": "prism://config/example" })).await.ok().unwrap();
        assert!(example["contents"][0]["text"].as_str().unwrap().contains("[agents]"));
        let mrs = s.request("resources/read", json!({ "uri": "prism://help/fr/05-mrs" })).await.ok().unwrap();
        assert!(!mrs["contents"][0]["text"].as_str().unwrap().is_empty());
        let block = s.request("resources/read", json!({ "uri": "prism://guide/example-block/hello.rs" })).await.ok().unwrap();
        assert!(block["contents"][0]["text"].as_str().unwrap().contains("impl Block"));
        assert!(s.request("nope", json!({})).await.is_err());
    }

    #[tokio::test]
    async fn the_aside_mode_offers_its_own_tools_only() {
        let s = Server::new(nowhere(), true, "test");
        let init = s.request("initialize", json!({ "protocolVersion": "2025-06-18" })).await.ok().unwrap();
        assert!(init["instructions"].as_str().unwrap().contains("suggest_task"));
        let tools = s.request("tools/list", json!({})).await.ok().unwrap();
        let names: Vec<&str> = tools["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(names, ["suggest_task", "dismiss_task", "done_task"]);
        let refused = s.request("tools/call", json!({ "name": "prism_problems" })).await.ok().unwrap();
        assert_eq!(refused["isError"], true);
    }

    /// A stand-in for the running Prism on a socket of its own: `hello`, `problems` answered,
    /// `wait_proposal` never. Dropped, it is gone, its connections closed.
    #[cfg(unix)]
    struct FakePrism {
        _tasks: tokio::task::JoinSet<()>,
    }

    #[cfg(unix)]
    impl FakePrism {
        fn start(at: &Endpoint) -> Self {
            let mut listener = prism_sys::ipc::listen(&at.at, &at.home, prism_sys::ipc::Taken::Replace).expect("listen");
            let mut tasks = tokio::task::JoinSet::new();
            let conns = Arc::new(std::sync::Mutex::new(tokio::task::JoinSet::new()));
            let held = conns.clone();
            tasks.spawn(async move {
                // Its connections end with it.
                let _held = held;
                while let Ok(stream) = listener.accept().await {
                    conns.lock().unwrap().spawn(async move {
                        let (read, mut write) = tokio::io::split(stream);
                        let mut lines = BufReader::new(read).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            let req: Value = serde_json::from_str(&line).unwrap();
                            let result = match req["method"].as_str() {
                                Some("hello") => json!({ "enabled": true, "language": "en" }),
                                Some("problems") => json!("no problem"),
                                _ => continue,
                            };
                            let _ = write.write_all(format!("{}\n", json!({ "id": req["id"], "result": result })).as_bytes()).await;
                        }
                    });
                }
            });
            Self { _tasks: tasks }
        }
    }

    #[cfg(unix)]
    fn private_endpoint(name: &str) -> Endpoint {
        use std::os::unix::fs::DirBuilderExt;
        let dir = std::env::temp_dir().join(format!("prism-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Endpoint { at: dir.join("mcp.sock"), home: dir }
    }

    #[cfg(unix)]
    async fn problems(s: &Server) -> (bool, String) {
        let v = s.request("tools/call", json!({ "name": "prism_problems" })).await.ok().unwrap();
        (v["isError"] == true, v["content"][0]["text"].as_str().unwrap().to_string())
    }

    /// Started before Prism, then through a restart of it: the same server answers again, alone.
    #[cfg(unix)]
    #[tokio::test]
    async fn it_outlives_prism_and_reconnects() {
        let at = private_endpoint("restart");
        let path = at.at.clone();
        let s = Server::new(at, false, "test");
        // Prism not started yet: the live tools say so, the docs answer.
        let (err, text) = problems(&s).await;
        assert!(err && text.contains("Prism is unavailable, reconnecting"), "{text}");
        let found = s.request("tools/call", json!({ "name": "prism_search_docs", "arguments": { "query": "pages" } })).await.ok().unwrap();
        assert!(found.get("isError").is_none(), "{found}");

        let endpoint = Endpoint { at: path.clone(), home: path.parent().unwrap().to_path_buf() };
        let prism = FakePrism::start(&endpoint);
        assert_eq!(problems(&s).await, (false, "no problem".into()), "found within the grace");
        drop(prism);
        // Gone: an error the agent can act on, the server still up.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let (err, text) = problems(&s).await;
        assert!(err && text.contains("reconnecting"), "{text}");

        let _back = FakePrism::start(&endpoint);
        let mut answered = false;
        for _ in 0..50 {
            if problems(&s).await == (false, "no problem".into()) {
                answered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(answered, "reconnected without a restart of prism mcp");
    }

    /// A call Prism was answering when it went fails at once, saying what to check: it is not
    /// asked again of the next Prism (its proposal went with the former one).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_call_cut_by_a_restart_fails_cleanly() {
        let at = private_endpoint("cut");
        let endpoint = Endpoint { at: at.at.clone(), home: at.home.clone() };
        let s = Arc::new(Server::new(at, false, "test"));
        let prism = FakePrism::start(&endpoint);
        assert!(!problems(&s).await.0);
        let waiting = s.clone();
        let call = tokio::spawn(async move { waiting.request("tools/call", json!({ "name": "prism_wait_proposal", "arguments": { "id": 1 } })).await.ok().unwrap() });
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(prism);
        let v = tokio::time::timeout(Duration::from_secs(5), call).await.expect("not left hanging").unwrap();
        assert_eq!(v["isError"], true);
        let text = v["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("stopped before answering") && text.contains("propose it again"), "{text}");
    }
}
