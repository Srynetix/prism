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

use std::time::{Duration, Instant};

use axum::{
    body::Body,
    extract::{FromRequestParts, Path as UrlPath, Request, State, WebSocketUpgrade},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use prism_base::i18n::tr;
use serde_json::json;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use crate::{
    lock,
    machine::Target,
    relay::{self, Phone, BASE, DEVICE, DEVICE_NAME, HOP, ORIGIN, PEER, SECRET},
    server::{self, PeerToken},
    Inner, MachineLink,
};

type Shared = std::sync::Arc<Inner>;

fn refuse(status: StatusCode, why: &str) -> Response {
    (status, Json(json!({ "error": why }))).into_response()
}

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
/// pages, modules; under `p/<profile>/` for one of its relayed profiles. Where it goes there, the
/// profile apart. Nothing that could climb out of them, written or encoded (`..`, `%2e`, `%2f`,
/// `%5c`, `\\`): an HTTP client normalizes `%2e%2e` on its way, a step up the machine's routes.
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
    let ok = matches!(sub, "api/ws" | "api/tty") || ["api/download/", "page/", "modules/"].iter().any(|p| sub.strip_prefix(p).is_some_and(|r| !r.is_empty()));
    ok.then_some((profile, sub))
}

/// How long a machine's address and token are kept, read: an open socket checks again after it.
const LINK_KEPT: Duration = Duration::from_secs(10);

/// Machine `name` as the host gives it (its address, its token), read again at most every few
/// seconds: the keychain is not asked at each of a page's requests. None (not one of
/// `[[machines]]`, not paired yet) is not kept: a pairing just done counts at once.
pub(crate) async fn link(inner: &Inner, name: &str) -> Option<MachineLink> {
    if let Some((at, l)) = lock(&inner.machine_links).get(name)
        && at.elapsed() < LINK_KEPT
    {
        return Some(l.clone());
    }
    let l = inner.host.machine(name).await;
    let mut kept = lock(&inner.machine_links);
    match &l {
        Some(l) => kept.insert(name.to_string(), (Instant::now(), l.clone())),
        None => kept.remove(name),
    };
    l
}

/// What follows `prefix` in a request's path, as sent: still percent-encoded (a file's name with
/// a space, an accent, `#` or `?` stays one), for the Prism it goes to to decode once.
fn raw_after<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    path.strip_prefix(prefix).filter(|r| !r.is_empty())
}

/// The phone's headers as the machine gets them: its cookie, the tailnet's identity and anything
/// of ours left out; the phone, its name, this hub's origin and where it serves the machine added.
fn upstream(inner: &Inner, headers: &HeaderMap, device: &str, at: &str) -> HeaderMap {
    let mut out = HeaderMap::new();
    for (k, v) in headers {
        let name = k.as_str();
        if HOP.contains(&name) || matches!(name, "host" | "cookie" | "origin" | "referer" | "content-length" | "authorization") || name.starts_with("tailscale-") || name.starts_with("sec-websocket-") || name.starts_with("x-prism-") {
            continue;
        }
        out.append(k.clone(), v.clone());
    }
    let name: String = url::form_urlencoded::byte_serialize(relay::device_name(inner, headers, device).as_bytes()).collect();
    let origin = inner.live().party.as_ref().map(|p| p.origin.clone()).unwrap_or_default();
    for (k, v) in [(DEVICE, device), (DEVICE_NAME, name.as_str()), (ORIGIN, origin.as_str()), (BASE, at)] {
        if let Ok(v) = HeaderValue::from_str(v) {
            out.insert(k, v);
        }
    }
    out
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
    let websocket = headers.get(header::UPGRADE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    if !websocket {
        let Ok(url) = target.http(&path) else { return refuse(StatusCode::BAD_GATEWAY, tr("this machine's address is not https, nor http to this computer")) };
        if let Ok(v) = HeaderValue::from_str(&format!("Bearer {}", target.token.trim())) {
            up.insert(header::AUTHORIZATION, v);
        }
        return forward(url, up, req).await;
    }
    let (mut parts, _) = req.into_parts();
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let Ok(mut request) = target.request(&path) else { return refuse(StatusCode::BAD_GATEWAY, tr("this machine's address is not https, nor http to this computer")) };
    for (k, v) in up {
        if let Some(k) = k {
            request.headers_mut().insert(k, v);
        }
    }
    let theirs = match tokio_tungstenite::connect_async(request).await {
        Ok((s, _)) => s,
        Err(err) => {
            tracing::debug!("remote: to the machine {name}: {err}");
            return refuse(StatusCode::BAD_GATEWAY, tr("this machine is out of reach"));
        }
    };
    let id = profile_id(&name, profile);
    let main = sub == "api/ws";
    // Its addresses under the machine's root here: a relayed profile's already start with its `/p/<id>`.
    let machine = Some((name.clone(), at));
    upgrade.max_message_size(4 << 20).on_upgrade(move |ours| relay::pipe(inner, ours, theirs, Phone { id, device, token, main, machine }))
}

/// Largest request body sent on.
const MAX_BODY: usize = 8 << 20;

/// A request sent on to `url` as it is, its answer streamed back.
async fn forward(url: String, headers: HeaderMap, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let body = match axum::body::to_bytes(body, MAX_BODY).await {
        Ok(b) => b,
        Err(_) => return refuse(StatusCode::PAYLOAD_TOO_LARGE, "too large"),
    };
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = CLIENT.get_or_init(|| reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(5)).build().expect("an HTTP client"));
    let res = match client.request(parts.method, url).headers(headers).body(body).send().await {
        Ok(r) => r,
        Err(_) => return refuse(StatusCode::BAD_GATEWAY, tr("this machine is out of reach")),
    };
    let status = res.status();
    let mut h = HeaderMap::new();
    for (k, v) in res.headers() {
        if !HOP.contains(&k.as_str()) && k != header::SET_COOKIE {
            h.append(k.clone(), v.clone());
        }
    }
    let mut out = Response::new(Body::from_stream(res.bytes_stream()));
    *out.status_mut() = status;
    *out.headers_mut() = h;
    out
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
    let websocket = req.headers().get(header::UPGRADE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    if !websocket {
        return relay::forward(&e, path, up, req).await;
    }
    let (mut parts, _) = req.into_parts();
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let Ok(mut request) = format!("ws://127.0.0.1:{port}{path}").into_client_request() else { return refuse(StatusCode::BAD_REQUEST, "bad address") };
    for (k, v) in up {
        if let Some(k) = k {
            request.headers_mut().insert(k, v);
        }
    }
    let upstream = match tokio_tungstenite::connect_async(request).await {
        Ok((s, _)) => s,
        Err(err) => {
            tracing::debug!("remote: a phone of {name} to a relayed profile: {err}");
            return refuse(StatusCode::BAD_GATEWAY, tr("this profile’s Prism does not answer"));
        }
    };
    let main = sub == "api/ws";
    upgrade.max_message_size(4 << 20).on_upgrade(move |ours| relay::pipe_peer(inner, ours, upstream, name, token, main))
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
        for no in ["peer/ws", "api/profiles", "api/download/", "relay/summary", "p/perso", "page/../peer/ws", "api/login/begin", "page/%2e%2e/%2E%2E/peer/summary", "page/.%2e/peer/summary", "p/%2e%2e/api/ws", "page/a%2fb", "page/a%2F..", "page/a%5cb", "page/a\\b"] {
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
        work.apply(&RemoteConfig { enabled: true, tunnel: RemoteTunnel::Other, port, url: url.clone(), keep_awake: false, preview: false, ..Default::default() }).await;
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
        assert_eq!(file.bytes().await.unwrap().as_ref(), b"far");

        // An agent's page, a file's name percent-encoded as sent.
        let page = call(&mut ws, 6, "agent_page_open", json!({ "args": { "id": "a1" } })).await;
        let at = page["ok"]["url"].as_str().unwrap().to_string();
        assert!(at.starts_with("/m/far/page/"), "{page}");
        let body = http.get(format!("http://127.0.0.1:{port}{at}my%20r%C3%A9sum%C3%A9%23.html")).header("cookie", &cookie).send().await.unwrap().text().await.unwrap();
        assert_eq!(body, "far:/a1/my%20r%C3%A9sum%C3%A9%23.html");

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

        // Removed from `[[machines]]` here: a socket open to it closes, nothing new reaches it.
        let token = crate::peers::add(&far_base, "desk").unwrap();
        *links.lock().unwrap() = Some(crate::MachineLink { url: format!("http://127.0.0.1:{far_port}"), token });
        work.inner.machine_links.lock().unwrap().clear();
        let (mut ws, _) = open("/m/far/api/ws").await.unwrap();
        next(&mut ws, "hello").await;
        *links.lock().unwrap() = None;
        let closed = tokio::time::timeout(std::time::Duration::from_secs(25), async {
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
        assert_eq!((old[0]["reachable"].as_bool(), old[0]["outdated"].as_bool()), (Some(false), Some(true)));
        let new = crate::relay::machine_profiles(&at(true));
        assert_eq!((new[0]["reachable"].as_bool(), new[0]["outdated"].as_bool()), (Some(true), Some(false)));
    }
}
