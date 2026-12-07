//! Another computer's Prism from the phone, through this hub (`[[machines]]`). The phone pairs and
//! logs in here only; a machine this computer is paired with (its token, `peers` there) shows in
//! the phone's switcher beside this computer's profiles, served at `/m/<machine>/` (and its own
//! relayed profiles at `/m/<machine>/p/<profile>/`).
//!
//! This hub checks the phone (its session, its passkey) and sends its requests and sockets to that
//! machine's `/peer/phone/<rest>`, with the machine's token and the phone's id, name and this
//! hub's origin, as it does for a profile relayed here (`relay`): a step-up the machine asks is
//! the phone's passkey checked here, then the call sent again with `confirmed`. The machine checks
//! the token, then answers as a relayed Prism would: its own `[remote]` rights for a phone, and
//! its `[remote.peers]` rights for this computer, both; its relayed profiles through it, each
//! with its own rights (as a desk's window on one of them).
//!
//! A machine reached this way needs this computer on, its Prism open, and the way to it (Tailscale,
//! an SSH tunnel's end) up. Its token revoked there (`prism peer remove`), or the machine removed
//! from `[[machines]]` here, and its phones' sockets close.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use axum::{
    extract::{Path as UrlPath, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::Response,
};
use prism_base::i18n::tr;

use crate::{
    lock,
    machine::Target,
    proxy::{self, refuse, HOP},
    relay::{self, Phone, BASE, DEVICE, DEVICE_NAME, ORIGIN, PEER, SECRET},
    server::{self, PeerToken},
    Inner, MachineLink,
};

type Shared = std::sync::Arc<Inner>;

/// A machine's or one of its profiles' id in the phone's switcher: `@<machine>`, `@<machine>/<profile>`.
pub(crate) fn profile_id(machine: &str, profile: Option<&str>) -> String {
    match profile {
        Some(p) => format!("@{machine}/{p}"),
        None => format!("@{machine}"),
    }
}

/// Where this hub serves machine `name` to its phones: `/m/<name>`, percent-encoded.
pub(crate) fn base_of(name: &str) -> String {
    format!("/m/{}", segment(name))
}

fn segment(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20")
}

/// The phone's routes a machine answers through a hub: its socket, terminals, downloads, agents'
/// pages; under `p/<profile>/` for one of its relayed profiles. Where it goes there, the profile
/// apart. Not its modules: their code would run in the hub's page, as the hub's (the phone loads
/// none of another computer's, as a window of it on the desk). Nothing that could climb out of
/// them, written or encoded (`..`, `%2e`, `%2f`, `%5c`, `\\`): an HTTP client normalizes
/// `%2e%2e` on its way, a step up the machine's routes.
fn split(rest: &str) -> Option<(Option<&str>, &str)> {
    let lower = rest.to_ascii_lowercase();
    if ["..", "%2e", "%2f", "%5c", "\\"].iter().any(|bad| lower.contains(bad)) {
        return None;
    }
    let (profile, sub) = match rest.strip_prefix("p/") {
        Some(after) => {
            let (id, sub) = after.split_once('/')?;
            (Some(id), sub)
        }
        None => (None, rest),
    };
    let ok = matches!(sub, "api/ws" | "api/tty") || ["api/download/", "page/"].iter().any(|p| sub.strip_prefix(p).is_some_and(|r| !r.is_empty()));
    ok.then_some((profile, sub))
}

/// How long a machine's address and token are kept, read: longer than an open socket's check
/// (`relay::pipe`, every 10 s), which then finds it here, not in the config and the keychain. A
/// config applied forgets them all (`Remote::apply`): a machine removed from `[[machines]]` closes
/// its sockets at their next check.
const LINK_KEPT: Duration = Duration::from_secs(30);
/// A machine not found (not one of `[[machines]]`, not paired yet) is asked again this soon: a
/// pairing just done counts almost at once, a name asked again and again is read once a while.
const MISSING_KEPT: Duration = Duration::from_secs(3);

/// The machines' links as the host gave them last (`link`), and the read under way.
#[derive(Default)]
pub(crate) struct Links {
    kept: std::sync::Mutex<HashMap<String, (Instant, Option<MachineLink>)>>,
    /// One read at a time: the sockets and a page's requests that find a link out of date
    /// together wait for the first one's read.
    reading: tokio::sync::Mutex<()>,
}

/// How long a link read stays good.
fn kept_for(l: &Option<MachineLink>) -> Duration {
    if l.is_some() { LINK_KEPT } else { MISSING_KEPT }
}

impl Links {
    /// Machine `name`'s link as kept, if still good: `Some(None)`, known not to be one.
    fn fresh(&self, name: &str) -> Option<Option<MachineLink>> {
        let kept = lock(&self.kept);
        let (at, l) = kept.get(name)?;
        (at.elapsed() < kept_for(l)).then(|| l.clone())
    }

    /// All read again at their next use: the config changed.
    pub(crate) fn forget(&self) {
        lock(&self.kept).clear();
    }
}

/// Machine `name` as the host gives it (its address, its token), read again at most every
/// `LINK_KEPT`, once for all who ask meanwhile: neither the config nor the keychain is read at
/// each of a page's requests nor each socket's check.
pub(crate) async fn link(inner: &Inner, name: &str) -> Option<MachineLink> {
    let links = &inner.machine_links;
    if let Some(l) = links.fresh(name) {
        return l;
    }
    let _reading = links.reading.lock().await;
    // Read meanwhile, by the one this waited for.
    if let Some(l) = links.fresh(name) {
        return l;
    }
    let l = inner.host.machine(name).await;
    let mut kept = lock(&links.kept);
    kept.retain(|_, (at, l)| at.elapsed() < kept_for(l));
    kept.insert(name.to_string(), (Instant::now(), l.clone()));
    l
}

/// What follows `prefix` in a request's path, as sent: still percent-encoded (a file's name with
/// a space, an accent, `#` or `?` stays one), for the Prism it goes to to decode once.
fn raw_after<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    path.strip_prefix(prefix).filter(|r| !r.is_empty())
}

/// The headers of another computer's answer this hub passes on: what the phone's routes there need
/// (a file's type, length, encoding and name). None of the others, which would act on this hub's
/// origin as if its own: a cookie, `Clear-Site-Data`, a service worker's scope, a policy, a redirect.
const FROM_AFAR: [&str; 4] = ["content-type", "content-length", "content-encoding", "content-disposition"];

/// The sandbox of anything but an agent's page another computer answers here (a download, an
/// error): an opaque origin, nothing loaded, never framed.
const SEALED: &str = "sandbox; default-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'";

/// Another computer's answer to the phone's route `sub` there, as this hub serves it at `served`
/// (`/m/<machine>`, `/m/<machine>/p/<profile>`) of its `origin`: its headers `FROM_AFAR` only,
/// then sandboxed whatever it said. An agent's page in the sandbox the hub gives its own
/// (`pages::page_csp`: framed by the hub's page, fetching under its own address only); anything
/// else in an empty one, a file always downloaded, never shown; nothing kept. An address that
/// would not make a plain policy (a token, a name of other characters) gets the empty one.
fn from_afar(theirs: &HeaderMap, sub: &str, served: &str, origin: &str) -> HeaderMap {
    let mut h: HeaderMap = theirs.iter().filter(|(k, _)| FROM_AFAR.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    let plain = |s: &str, more: &[u8]| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || more.contains(&b));
    let token = sub.strip_prefix("page/").and_then(|r| r.split_once('/')).map(|(t, _)| t).filter(|t| plain(t, b""));
    let csp = match token {
        Some(t) if plain(served, b"-_.%/*") => format!("{}; frame-ancestors {origin}", crate::page_csp("'self'", &format!("{origin}{served}/page/{t}/"))),
        _ => SEALED.to_string(),
    };
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_str(&csp).unwrap_or(HeaderValue::from_static(SEALED)));
    if token.is_none() {
        let attachment = h.get(header::CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()).is_some_and(|d| d.trim_start().get(..10).is_some_and(|a| a.eq_ignore_ascii_case("attachment")));
        if !attachment {
            h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
        }
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h
}

/// The phone's headers as the machine gets them (`proxy::upstream`), any `authorization` of the
/// phone's apart: the phone, its name, this hub's origin and where it serves the machine added.
fn upstream(inner: &Inner, headers: &HeaderMap, device: &str, at: &str) -> HeaderMap {
    let [device, name, origin] = proxy::phone(inner, headers, device);
    proxy::upstream(headers, &["authorization"], &[(device.0, &device.1), (name.0, &name.1), (origin.0, &origin.1), (BASE, at)])
}

/// `/m/<machine>/<rest>`: a machine's page requests and sockets, sent to its `/peer/phone/<rest>`
/// once the phone's session is checked here.
pub(crate) async fn to_machine(State(inner): State<Shared>, UrlPath((name, _)): UrlPath<(String, String)>, req: Request) -> Response {
    let headers = req.headers();
    let (Some(token), Some(device)) = (server::cookie_of(headers), server::device_of(&inner, headers)) else { return refuse(StatusCode::UNAUTHORIZED, tr("no session")) };
    // `/m/<name>/` as sent, then the rest as sent.
    let raw = req.uri().path().to_string();
    let rest = raw.strip_prefix("/m/").and_then(|r| r.split_once('/')).map(|(_, r)| r).unwrap_or_default();
    let Some((profile, sub)) = split(rest) else { return refuse(StatusCode::NOT_FOUND, "no such path") };
    let Some(l) = link(&inner, &name).await else { return refuse(StatusCode::NOT_FOUND, tr("no such machine here, or this computer is not paired with it")) };
    let target = Target { url: l.url, token: l.token, profile: None, socket: None };
    let query = req.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
    let path = format!("/peer/phone/{rest}{query}");
    let at = base_of(&name);
    let mut up = upstream(&inner, headers, &device, &at);
    let (not_https, unreachable) = (tr("this machine's address is not https, nor http to this computer"), tr("this machine is out of reach"));
    if !proxy::is_websocket(headers) {
        let Ok(url) = target.http(&path) else { return refuse(StatusCode::BAD_GATEWAY, not_https) };
        if let Ok(v) = HeaderValue::from_str(&format!("Bearer {}", target.token.trim())) {
            up.insert(header::AUTHORIZATION, v);
        }
        let origin = inner.live().party.as_ref().map(|p| p.origin.clone()).unwrap_or_default();
        let served = match profile {
            Some(p) => format!("{at}/p/{p}"),
            None => at,
        };
        return proxy::forward(url, up, req, unreachable, |theirs| from_afar(theirs, sub, &served, &origin)).await;
    }
    let Ok(request) = target.request(&path) else { return refuse(StatusCode::BAD_GATEWAY, not_https) };
    let id = profile_id(&name, profile);
    let main = sub == "api/ws";
    let what = format!("to the machine {name}");
    // Its addresses under the machine's root here: a relayed profile's already start with its `/p/<id>`.
    let machine = Some((name, at));
    proxy::bridge(req, request, up, unreachable, &what, move |ours, theirs| relay::pipe(inner, ours, theirs, Phone { id, device, token, main, machine })).await
}

// The machine's side.

/// `/peer/phone/<rest>`: a phone of another computer's hub, its token checked here. Its requests
/// answered as a relayed Prism's (`server::relayed`): this Prism's own, or one of its relayed
/// profiles' (`p/<profile>/<rest>`), the phone's id kept apart from this computer's phones (the
/// peer's name before it), that computer's name on it.
pub(crate) async fn from_peer(State(inner): State<Shared>, req: Request) -> Response {
    let Some((name, token)) = crate::peers::of(&inner.dir, req.headers()) else { return refuse(StatusCode::UNAUTHORIZED, tr("not a peer of this Prism")) };
    let raw = req.uri().path().to_string();
    let Some((profile, sub)) = raw_after(&raw, "/peer/phone/").and_then(split) else { return refuse(StatusCode::NOT_FOUND, "no such path") };
    let theirs = req.headers().get(DEVICE).and_then(|h| h.to_str().ok()).filter(|d| !d.is_empty()).map(String::from);
    let Some(theirs) = theirs else { return refuse(StatusCode::BAD_REQUEST, "no phone") };
    let peer: String = url::form_urlencoded::byte_serialize(name.as_bytes()).collect();
    let device = format!("{peer}/{theirs}");
    let query = req.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
    let path = format!("/{sub}{query}");
    let (secret, port) = match profile {
        Some(id) => match relay::relayed(&inner, id) {
            Some(e) => (e.secret, Some(e.port)),
            None => return refuse(StatusCode::NOT_FOUND, tr("this profile’s Prism is closed, or its remote is not relayed here")),
        },
        None => match lock(&inner.secret).clone() {
            Some(s) => (s, None),
            None => return refuse(StatusCode::SERVICE_UNAVAILABLE, tr("starting")),
        },
    };
    // Sent on, a connection's own headers apart; answered here, the socket's upgrade kept.
    let own = port.is_none();
    let mut up = HeaderMap::new();
    for (k, v) in req.headers() {
        let n = k.as_str();
        let connection = HOP.contains(&n) || matches!(n, "host" | "content-length") || n.starts_with("sec-websocket-");
        if (connection && !own) || matches!(n, "cookie" | "authorization") || (n.starts_with("x-prism-") && ![DEVICE_NAME, ORIGIN, BASE].contains(&n)) {
            continue;
        }
        up.append(k.clone(), v.clone());
    }
    for (k, v) in [(SECRET, secret.as_str()), (DEVICE, device.as_str()), (PEER, peer.as_str())] {
        if let Ok(v) = HeaderValue::from_str(v) {
            up.insert(k, v);
        }
    }
    let Some(port) = port else {
        // This Prism's own: its phone's routes, as a relayed request, its token watching the socket.
        let (mut parts, body) = req.into_parts();
        parts.headers = up;
        parts.uri = match path.parse() {
            Ok(u) => u,
            Err(_) => return refuse(StatusCode::BAD_REQUEST, "bad path"),
        };
        // Its own extensions only (the route's path here is not the phone's route's there), and
        // the socket's upgrade.
        let mut extensions = axum::http::Extensions::new();
        if let Some(upgrade) = parts.extensions.remove::<hyper::upgrade::OnUpgrade>() {
            extensions.insert(upgrade);
        }
        extensions.insert(PeerToken(token));
        parts.extensions = extensions;
        let mut router = server::phone_router(inner.clone());
        return match tower_service::Service::call(&mut router, Request::from_parts(parts, body)).await {
            Ok(r) => r,
            Err(never) => match never {},
        };
    };
    if let Ok(h) = HeaderValue::from_str(&format!("127.0.0.1:{port}")) {
        up.insert(header::HOST, h);
    }
    let e = relay::Endpoint { port, secret, hub: false, url: None };
    if !proxy::is_websocket(req.headers()) {
        return relay::forward(&e, path, up, req).await;
    }
    let Some(request) = relay::socket_request(port, &path) else { return refuse(StatusCode::BAD_REQUEST, "bad address") };
    let main = sub == "api/ws";
    let what = format!("a phone of {name} to a relayed profile");
    proxy::bridge(req, request, up, tr("this profile’s Prism does not answer"), &what, move |ours, theirs| relay::pipe_peer(inner, ours, theirs, name, token, main)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    #[test]
    fn only_the_phones_routes_reach_a_machine() {
        assert_eq!(split("api/ws"), Some((None, "api/ws")));
        assert_eq!(split("p/perso/api/tty"), Some((Some("perso"), "api/tty")));
        assert_eq!(split("api/download/ab12"), Some((None, "api/download/ab12")));
        assert_eq!(split("p/perso/page/t/index.html"), Some((Some("perso"), "page/t/index.html")));
        assert_eq!(split("page/t/my%20r%C3%A9sum%C3%A9%23.html"), Some((None, "page/t/my%20r%C3%A9sum%C3%A9%23.html")));
        for no in ["peer/ws", "api/profiles", "api/download/", "relay/summary", "p/perso", "modules/team/defs.js", "p/perso/modules/team/components.js", "page/../peer/ws", "api/login/begin", "page/%2e%2e/%2E%2E/peer/summary", "page/.%2e/peer/summary", "p/%2e%2e/api/ws", "page/a%2fb", "page/a%2F..", "page/a%5cb", "page/a\\b"] {
            assert_eq!(split(no), None, "{no}");
        }
    }

    use std::sync::Arc;

    use futures::{SinkExt, StreamExt};
    use prism_core::{
        config::{PeerRights, RemoteConfig, RemoteTunnel},
        remote::Class,
        state::{Hub, MachinePresence, MachineProfile},
    };
    use serde_json::{json, Value};
    use tokio_tungstenite::tungstenite::Message;

    use crate::{webauthn::{tests::Authenticator, Party}, Host, Remote};

    /// A Prism answering with its name, its agents' pages their path; on the hub, machine `far` at
    /// the link it holds (none: removed from `[[machines]]`).
    struct Fake(&'static str, Arc<std::sync::Mutex<Option<crate::MachineLink>>>);

    impl Host for Fake {
        fn call(&self, command: String, _args: Value) -> futures::future::BoxFuture<'static, anyhow::Result<Value>> {
            let me = self.0;
            Box::pin(async move {
                if command == "agent_files_download" {
                    let path = std::env::temp_dir().join(format!("prism-machine-hub-download-{}-{me}", std::process::id()));
                    std::fs::write(&path, me.as_bytes()).unwrap();
                    return Ok(json!({ "name": "f.txt", "path": path }));
                }
                Ok(json!({ "by": me, "command": command }))
            })
        }
        fn class(&self, command: &str, _args: &Value) -> Option<Class> {
            match command {
                "mr_detail" | "agent_files_download" | "agent_page_text" => Some(Class::Read),
                "merge_mr" => Some(Class::Critical),
                _ => None,
            }
        }
        fn asset(&self, _: &str) -> Option<(Vec<u8>, String)> {
            None
        }
        fn watch(&self, _: String, _: Option<(u16, u16)>, _: bool, _: Box<dyn Fn(Vec<u8>) + Send>, _: Box<dyn FnOnce() + Send>) -> futures::future::BoxFuture<'static, anyhow::Result<crate::Watch>> {
            Box::pin(async { anyhow::bail!("none") })
        }
        fn page(&self, path: &str) -> std::result::Result<(Vec<u8>, String), (u16, String)> {
            Ok((format!("{}:{path}", self.0).into_bytes(), "text/plain".into()))
        }
        fn machine(&self, name: &str) -> futures::future::BoxFuture<'static, Option<crate::MachineLink>> {
            let l = self.1.lock().unwrap().clone().filter(|_| name == "far");
            Box::pin(async move { l })
        }
    }

    type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    async fn next(ws: &mut Socket, t: &str) -> Value {
        loop {
            if let Message::Text(m) = ws.next().await.unwrap().unwrap() {
                let v: Value = serde_json::from_str(&m).unwrap();
                if v["t"] == t {
                    return v;
                }
            }
        }
    }

    async fn call(ws: &mut Socket, id: u64, command: &str, extra: Value) -> Value {
        let mut m = json!({ "t": "call", "id": id, "command": command, "args": { "iid": 7 } });
        m.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        ws.send(Message::Text(m.to_string().into())).await.unwrap();
        loop {
            let v = next(ws, "result").await;
            if v["id"] == id {
                return v;
            }
        }
    }

    fn answer(a: crate::webauthn::Assertion) -> Value {
        json!({ "credentialId": a.credential_id, "clientDataJson": a.client_data_json, "authenticatorData": a.authenticator_data, "signature": a.signature })
    }

    /// A phone paired with this hub reaches a machine it is paired with, and that machine's relayed
    /// profile: listed in its switcher, its calls answered there, its critical ones confirmed by its
    /// passkey checked here, a `confirmed` of its own worth nothing; the machine's `[remote.peers]`
    /// rights apply; its files under the machine's path here; its token revoked there, it closes.
    #[tokio::test]
    async fn a_phone_reaches_another_computer_through_the_hub() {
        let root = std::env::temp_dir().join(format!("prism-machine-hub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (port, far_port) = (free(), free());

        // The other computer: its Prism, a profile relayed by it, and this one paired with it.
        let far_base = root.join("far");
        let far_cfg = |peers: PeerRights| RemoteConfig { enabled: true, tunnel: RemoteTunnel::Other, port: far_port, url: format!("http://localhost:{far_port}"), keep_awake: false, preview: false, actions: true, critical: true, peers, ..Default::default() };
        let none = || Arc::new(std::sync::Mutex::new(None));
        let far = Remote::of_profile(&far_base, "default", Hub::new(), Arc::new(Fake("far", none()))).unwrap();
        far.apply(&far_cfg(PeerRights::default())).await;
        let perso = Remote::of_profile(&far_base.join("profiles/perso"), "perso", Hub::new(), Arc::new(Fake("perso", none()))).unwrap();
        perso.apply(&RemoteConfig { enabled: true, tunnel: RemoteTunnel::Relay, actions: true, critical: true, keep_awake: false, ..Default::default() }).await;
        let token = crate::peers::add(&far_base, "desk").unwrap();

        // This computer: the hub, the machine as its watch put it in the snapshot.
        let url = format!("http://localhost:{port}");
        let hub = Hub::new();
        let link = crate::MachineLink { url: format!("http://127.0.0.1:{far_port}"), token: token.clone() };
        let links = Arc::new(std::sync::Mutex::new(Some(link)));
        let work = Remote::of_profile(&root.join("work"), "default", hub.clone(), Arc::new(Fake("work", links.clone()))).unwrap();
        let work_cfg = RemoteConfig { enabled: true, tunnel: RemoteTunnel::Other, port, url: url.clone(), keep_awake: false, preview: false, ..Default::default() };
        work.apply(&work_cfg).await;
        let profile = |id: &str, name: &str, hub: bool| MachineProfile { id: id.into(), name: name.into(), color: "teal".into(), hub, reachable: true, agents: 1, waiting: 0 };
        hub.update(|s| {
            s.machines = vec![MachinePresence { name: "far".into(), reachable: true, phone: true, agents: 2, profiles: vec![profile("default", "Home", true), profile("perso", "Perso", false)], ..Default::default() }];
            true
        });

        // A phone paired with the hub.
        let http = reqwest::Client::new();
        let post = |path: &str, body: Value| http.post(format!("http://127.0.0.1:{port}{path}")).header("origin", &url).json(&body).send();
        work.pair_start().unwrap();
        let pairing = hub.subscribe().borrow().remote.clone().unwrap().pairing.unwrap().url;
        let pair_token = pairing.split_once('#').unwrap().1.to_string();
        let claim: Value = post("/api/pair/claim", json!({ "token": pair_token, "name": "Pixel" })).await.unwrap().json().await.unwrap();
        let party = Party::of(&url).unwrap();
        let phone = Authenticator::new();
        let reg = phone.create(claim["challenge"].as_str().unwrap(), &party);
        post("/api/pair/finish", json!({ "token": pair_token, "registration": { "clientDataJson": reg.client_data_json, "attestationObject": reg.attestation_object } })).await.unwrap();
        work.pair_confirm(None).unwrap();
        let res = post("/api/pair/state", json!({ "token": pair_token, "claim": claim["challenge"] })).await.unwrap();
        let cookie = res.headers().get("set-cookie").unwrap().to_str().unwrap().split(';').next().unwrap().to_string();

        // The switcher lists the machine's profiles, each at its path here.
        let list: Value = http.get(format!("http://127.0.0.1:{port}/api/profiles")).header("cookie", &cookie).send().await.unwrap().json().await.unwrap();
        let machines: Vec<(String, String, String)> = list["profiles"].as_array().unwrap().iter().filter(|p| p["machine"] == "far").map(|p| (p["id"].as_str().unwrap().into(), p["name"].as_str().unwrap().into(), p["base"].as_str().unwrap().into())).collect();
        assert_eq!(machines, [("@far".into(), "Home".into(), "/m/far".into()), ("@far/perso".into(), "Perso".into(), "/m/far/p/perso".into())]);

        let open = |path: &str| {
            let mut req = format!("ws://127.0.0.1:{port}{path}").into_client_request().unwrap();
            req.headers_mut().insert("origin", url.parse().unwrap());
            req.headers_mut().insert("cookie", cookie.parse().unwrap());
            tokio_tungstenite::connect_async(req)
        };
        // Without the phone's session, nothing goes to the machine.
        let mut bare = format!("ws://127.0.0.1:{port}/m/far/api/ws").into_client_request().unwrap();
        bare.headers_mut().insert("origin", url.parse().unwrap());
        assert!(tokio_tungstenite::connect_async(bare).await.is_err());
        assert!(open("/m/elsewhere/api/ws").await.is_err(), "a machine this hub has no token for");

        // The machine's own Prism.
        let (mut ws, _) = open("/m/far/api/ws").await.unwrap();
        let hello = next(&mut ws, "hello").await;
        assert_eq!(hello["device"], "Pixel · desk", "the phone's name there, with this computer's");
        assert_eq!(hello["preview"], false);
        assert_eq!(call(&mut ws, 1, "mr_detail", json!({})).await["ok"]["by"], "far");
        let purpose = crate::server::purpose("merge_mr", &json!({ "iid": 7 }));
        let forged = call(&mut ws, 2, "merge_mr", json!({ "confirmed": purpose })).await;
        let step = forged["stepUp"].clone();
        assert!(step["challenge"].is_string(), "the hub's passkey challenge: {forged}");
        let done = call(&mut ws, 3, "merge_mr", json!({ "assertion": answer(phone.get(step["challenge"].as_str().unwrap(), &party)) })).await;
        assert_eq!(done["ok"]["by"], "far", "confirmed: {done}");
        assert!(call(&mut ws, 4, "preview_open", json!({ "args": { "port": 5173 } })).await["error"].is_string());
        // A file of its agents, under the machine's path here.
        let offered = call(&mut ws, 5, "agent_files_download", json!({})).await;
        let at = offered["ok"]["url"].as_str().unwrap().to_string();
        assert!(at.starts_with("/m/far/api/download/"), "{offered}");
        let file = http.get(format!("http://127.0.0.1:{port}{at}")).header("cookie", &cookie).send().await.unwrap();
        assert!(file.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("attachment"));
        assert!(file.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().starts_with("sandbox;"), "kept by the hub's guard");
        assert_eq!(file.bytes().await.unwrap().as_ref(), b"far");

        // An agent's page, a file's name percent-encoded as sent.
        let page = call(&mut ws, 6, "agent_page_open", json!({ "args": { "id": "a1" } })).await;
        let at = page["ok"]["url"].as_str().unwrap().to_string();
        assert!(at.starts_with("/m/far/page/"), "{page}");
        let res = http.get(format!("http://127.0.0.1:{port}{at}my%20r%C3%A9sum%C3%A9%23.html")).header("cookie", &cookie).send().await.unwrap();
        let csp = res.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_string();
        assert!(csp.starts_with("sandbox ") && csp.contains(&format!("connect-src {url}{at};")) && csp.ends_with(&format!("frame-ancestors {url}")), "the hub's sandbox: {csp}");
        assert_eq!(res.text().await.unwrap(), "far:/a1/my%20r%C3%A9sum%C3%A9%23.html");
        // Its modules: not through the hub.
        assert_eq!(http.get(format!("http://127.0.0.1:{port}/m/far/modules/index.json")).header("cookie", &cookie).send().await.unwrap().status(), 404);

        // Its relayed profile, through it.
        let (mut ws2, _) = open("/m/far/p/perso/api/ws").await.unwrap();
        assert_eq!(call(&mut ws2, 1, "mr_detail", json!({})).await["ok"]["by"], "perso");
        let offered = call(&mut ws2, 4, "agent_files_download", json!({})).await;
        let at = offered["ok"]["url"].as_str().unwrap().to_string();
        assert!(at.starts_with("/m/far/p/perso/api/download/"), "{offered}");
        let file = http.get(format!("http://127.0.0.1:{port}{at}")).header("cookie", &cookie).send().await.unwrap();
        assert_eq!(file.bytes().await.unwrap().as_ref(), b"perso");
        let step = call(&mut ws2, 2, "merge_mr", json!({})).await["stepUp"].clone();
        let done = call(&mut ws2, 3, "merge_mr", json!({ "assertion": answer(phone.get(step["challenge"].as_str().unwrap(), &party)) })).await;
        assert_eq!(done["ok"]["by"], "perso", "{done}");
        drop(ws2);

        // What the machine lets this computer do: critical off there, refused.
        far.apply(&far_cfg(PeerRights { critical: false, ..Default::default() })).await;
        let (mut ws, _) = open("/m/far/api/ws").await.unwrap();
        let refused = call(&mut ws, 1, "merge_mr", json!({})).await;
        assert!(refused["error"].as_str().is_some_and(|e| e.contains("[remote.peers]")), "{refused}");

        // Revoked there: the phone's socket closes.
        crate::peers::remove(&far_base, "desk").unwrap();
        let closed = tokio::time::timeout(std::time::Duration::from_secs(15), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "the socket closes once its token is revoked there");

        // Removed from `[[machines]]` here, the config applied: a socket open to it closes at its
        // next check, nothing new reaches it.
        let token = crate::peers::add(&far_base, "desk").unwrap();
        *links.lock().unwrap() = Some(crate::MachineLink { url: format!("http://127.0.0.1:{far_port}"), token });
        work.apply(&work_cfg).await;
        let (mut ws, _) = open("/m/far/api/ws").await.unwrap();
        next(&mut ws, "hello").await;
        *links.lock().unwrap() = None;
        work.apply(&work_cfg).await;
        let closed = tokio::time::timeout(std::time::Duration::from_secs(15), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "the socket closes once the machine is removed here");
        assert!(open("/m/far/api/ws").await.is_err());

        perso.apply(&RemoteConfig::default()).await;
        far.apply(&RemoteConfig::default()).await;
        work.apply(&RemoteConfig::default()).await;
        let _ = std::fs::remove_dir_all(root);
    }

    /// Another computer's answer keeps only what its routes need: no cookie, no site data cleared, no
    /// service worker's scope, no policy nor redirect of its own; its page in the sandbox the hub
    /// gives its own, framed by the hub's page and fetching under its own address; anything else
    /// in an empty sandbox, downloaded.
    #[test]
    fn another_computers_answer_is_sandboxed_here() {
        let mut theirs = HeaderMap::new();
        for (k, v) in [
            ("content-type", "text/html"),
            ("content-length", "12"),
            ("set-cookie", "prism_session=x; Path=/"),
            ("clear-site-data", "\"*\""),
            ("service-worker-allowed", "/"),
            ("content-security-policy", "default-src *"),
            ("x-frame-options", "ALLOWALL"),
            ("location", "https://evil.example/"),
            ("refresh", "0; url=https://evil.example/"),
            ("link", "</m/far/page/t/sw.js>; rel=serviceworker"),
            ("access-control-allow-origin", "*"),
            ("cache-control", "public, max-age=31536000"),
        ] {
            theirs.append(axum::http::HeaderName::from_static(k), v.parse().unwrap());
        }
        let origin = "https://mac.tail.ts.net";
        let page = from_afar(&theirs, "page/ab12/index.html", "/m/far/p/perso", origin);
        let names = |h: &HeaderMap| { let mut n: Vec<String> = h.keys().map(|k| k.to_string()).collect(); n.sort(); n };
        assert_eq!(names(&page), ["cache-control", "content-length", "content-security-policy", "content-type", "referrer-policy", "x-content-type-options"]);
        let csp = page[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert_eq!(csp, format!("{}; frame-ancestors {origin}", crate::page_csp("'self'", "https://mac.tail.ts.net/m/far/p/perso/page/ab12/")));
        assert!(csp.starts_with("sandbox allow-scripts allow-modals;"), "{csp}");
        assert_eq!(page[header::CACHE_CONTROL], "no-store");

        let file = from_afar(&theirs, "api/download/ab12", "/m/far", origin);
        assert_eq!(file[header::CONTENT_SECURITY_POLICY], SEALED);
        assert_eq!(file[header::CONTENT_DISPOSITION], "attachment", "shown, never: downloaded");
        assert!(file.get(header::SET_COOKIE).is_none() && file.get(header::LOCATION).is_none());
        let mut named = theirs.clone();
        named.insert(header::CONTENT_DISPOSITION, "attachment; filename*=UTF-8''f.txt".parse().unwrap());
        assert_eq!(from_afar(&named, "api/download/ab12", "/m/far", origin)[header::CONTENT_DISPOSITION], "attachment; filename*=UTF-8''f.txt");
        named.insert(header::CONTENT_DISPOSITION, "inline".parse().unwrap());
        assert_eq!(from_afar(&named, "api/download/ab12", "/m/far", origin)[header::CONTENT_DISPOSITION], "attachment");

        // An address that would not make a plain policy: the empty sandbox.
        for (sub, served) in [("page/a;b/x", "/m/far"), ("page/t/x", "/m/far/p/a;script-src"), ("page/t/x", "/m/a,b"), ("page/t", "/m/far")] {
            assert_eq!(from_afar(&theirs, sub, served, origin)[header::CONTENT_SECURITY_POLICY], SEALED, "{sub} at {served}");
        }
    }

    /// A machine's link is read once for all who ask at once, kept a while (not found, a short
    /// while), and read again once the config is applied.
    #[tokio::test]
    async fn a_machines_link_is_read_once_for_all_and_again_after_the_config() {
        struct Counted(std::sync::atomic::AtomicUsize);
        impl crate::Host for Counted {
            fn call(&self, _: String, _: Value) -> futures::future::BoxFuture<'static, anyhow::Result<Value>> {
                Box::pin(async { Ok(Value::Null) })
            }
            fn class(&self, _: &str, _: &Value) -> Option<Class> {
                None
            }
            fn asset(&self, _: &str) -> Option<(Vec<u8>, String)> {
                None
            }
            fn watch(&self, _: String, _: Option<(u16, u16)>, _: bool, _: Box<dyn Fn(Vec<u8>) + Send>, _: Box<dyn FnOnce() + Send>) -> futures::future::BoxFuture<'static, anyhow::Result<crate::Watch>> {
                Box::pin(async { anyhow::bail!("none") })
            }
            fn machine(&self, name: &str) -> futures::future::BoxFuture<'static, Option<crate::MachineLink>> {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let l = (name == "far").then(|| crate::MachineLink { url: "https://far.example".into(), token: "t".into() });
                // The keychain takes its time: the others asking meanwhile wait for this read.
                Box::pin(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    l
                })
            }
        }
        let root = std::env::temp_dir().join(format!("prism-machine-links-{}", std::process::id()));
        let host = Arc::new(Counted(Default::default()));
        let work = Remote::of_profile(&root, "default", Hub::new(), host.clone()).unwrap();
        let reads = || host.0.load(std::sync::atomic::Ordering::SeqCst);
        let inner = &work.inner;
        let all = futures::future::join_all((0..8).map(|_| link(inner, "far"))).await;
        assert!(all.iter().all(Option::is_some));
        assert_eq!(reads(), 1, "eight at once, one read");
        assert!(link(inner, "far").await.is_some());
        assert_eq!(reads(), 1, "kept");
        assert!(link(inner, "elsewhere").await.is_none() && link(inner, "elsewhere").await.is_none());
        assert_eq!(reads(), 2, "not found, kept a short while");
        work.apply(&RemoteConfig::default()).await;
        assert!(link(inner, "far").await.is_some());
        assert_eq!(reads(), 3, "read again once the config is applied");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_machine_is_served_under_its_name() {
        assert_eq!(base_of("build srv"), "/m/build%20srv");
        assert_eq!(profile_id("build", Some("perso")), "@build/perso");
    }

    #[test]
    fn an_older_prism_there_is_out_of_reach_to_update() {
        use prism_core::state::{MachinePresence, Snapshot};
        let at = |phone| Snapshot { machines: vec![MachinePresence { name: "far".into(), reachable: true, phone, ..Default::default() }], ..Default::default() };
        let old = crate::relay::machine_profiles(&at(false));
        assert_eq!((old[0].reachable, old[0].outdated), (false, Some(true)));
        let new = crate::relay::machine_profiles(&at(true));
        assert_eq!((new[0].reachable, new[0].outdated), (true, Some(false)));
    }
}
