//! What a hub does to send a phone's (or a peer's) requests and sockets on to the Prism behind it,
//! a profile relayed on this computer (`relay`) or another computer's (`machine_hub`): the phone's
//! headers filtered, a request sent on and its answer streamed back with the headers its caller
//! keeps, a socket opened there and joined to the phone's, a refusal said. One HTTP client for
//! them all, and for the dev servers' preview (`preview`).

use std::{future::Future, sync::OnceLock, time::Duration};

use axum::{
    body::Body,
    extract::{ws::WebSocket, FromRequestParts, Request, WebSocketUpgrade},
    http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use tokio_tungstenite::tungstenite::handshake::client::Request as SocketRequest;

use crate::Inner;

/// The headers that belong to one connection, never forwarded.
pub(crate) const HOP: [&str; 9] = ["connection", "keep-alive", "proxy-connection", "proxy-authenticate", "proxy-authorization", "te", "trailer", "transfer-encoding", "upgrade"];
/// Largest request body forwarded.
const MAX_BODY: usize = 8 << 20;
/// Largest message of a socket joined.
const MAX_MESSAGE: usize = 4 << 20;

/// A socket opened to the Prism behind a hub.
pub(crate) type Upstream = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub(crate) fn refuse(status: StatusCode, why: &str) -> Response {
    (status, Json(json!({ "error": why }))).into_response()
}

/// The request asks for a socket.
pub(crate) fn is_websocket(headers: &HeaderMap) -> bool {
    headers.get(header::UPGRADE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

/// The client the hub sends on with: its redirects back as they came, never through a system
/// proxy (a profile on loopback, another computer on the tailnet or at a tunnel's end), a
/// connection given a few seconds (another computer asleep); no limit on the whole, a download
/// streams as long as it takes.
pub(crate) fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().connect_timeout(Duration::from_secs(5)).build().expect("an HTTP client"))
}

/// The phone's headers as the Prism behind the hub gets them: its cookie, the tailnet's identity,
/// the connection's own, anything of ours (`x-prism-`) and `also` left out; `added` put in.
pub(crate) fn upstream(headers: &HeaderMap, also: &[&str], added: &[(&str, &str)]) -> HeaderMap {
    let mut out = HeaderMap::new();
    for (k, v) in headers {
        let name = k.as_str();
        if HOP.contains(&name) || matches!(name, "host" | "cookie" | "origin" | "referer" | "content-length") || also.contains(&name) || name.starts_with("tailscale-") || name.starts_with("sec-websocket-") || name.starts_with("x-prism-") {
            continue;
        }
        out.append(k.clone(), v.clone());
    }
    for (k, v) in added {
        if let (Ok(k), Ok(v)) = (HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(v)) {
            out.insert(k, v);
        }
    }
    out
}

/// What the hub tells the Prism behind it of the phone it let in: its id, its name
/// (percent-encoded), the hub's origin (an agent's page is framed by it only).
pub(crate) fn phone(inner: &Inner, headers: &HeaderMap, device: &str) -> [(&'static str, String); 3] {
    let name: String = url::form_urlencoded::byte_serialize(crate::relay::device_name(inner, headers, device).as_bytes()).collect();
    let origin = inner.live().party.as_ref().map(|p| p.origin.clone()).unwrap_or_default();
    [(crate::relay::DEVICE, device.to_string()), (crate::relay::DEVICE_NAME, name), (crate::relay::ORIGIN, origin)]
}

/// An answer's headers as they came, the connection's own apart.
pub(crate) fn as_sent(headers: &HeaderMap) -> HeaderMap {
    headers.iter().filter(|(k, _)| !HOP.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// An answer's headers as they came, the connection's own and a cookie apart.
pub(crate) fn but_cookies(headers: &HeaderMap) -> HeaderMap {
    headers.iter().filter(|(k, _)| !HOP.contains(&k.as_str()) && *k != header::SET_COOKIE).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// A request sent on to `url` with `headers`, its answer streamed back with the headers `answer`
/// makes of its own; `unreachable`, what the phone is told when nothing answers there.
pub(crate) async fn forward(url: String, headers: HeaderMap, req: Request, unreachable: &str, answer: impl FnOnce(&HeaderMap) -> HeaderMap) -> Response {
    let (parts, body) = req.into_parts();
    let body = match axum::body::to_bytes(body, MAX_BODY).await {
        Ok(b) => b,
        Err(_) => return refuse(StatusCode::PAYLOAD_TOO_LARGE, "too large"),
    };
    match client().request(parts.method, url).headers(headers).body(body).send().await {
        Ok(res) => streamed(res, answer),
        Err(_) => refuse(StatusCode::BAD_GATEWAY, unreachable),
    }
}

/// An answer streamed back, its status kept, its headers those `answer` makes of its own.
pub(crate) fn streamed(res: reqwest::Response, answer: impl FnOnce(&HeaderMap) -> HeaderMap) -> Response {
    let (status, headers) = (res.status(), answer(res.headers()));
    let mut out = Response::new(Body::from_stream(res.bytes_stream()));
    *out.status_mut() = status;
    *out.headers_mut() = headers;
    out
}

/// The phone's socket (`req`, its upgrade) joined to one opened with `request`, `headers` in it
/// (the first of each): `join` runs once both are open. Nothing there answering, `unreachable`
/// is the phone's answer and `what` says where in the log.
pub(crate) async fn bridge<F, Fut>(req: Request, mut request: SocketRequest, headers: HeaderMap, unreachable: &str, what: &str, join: F) -> Response
where
    F: FnOnce(WebSocket, Upstream) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let (mut parts, _) = req.into_parts();
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    for (k, v) in headers {
        if let Some(k) = k {
            request.headers_mut().insert(k, v);
        }
    }
    let theirs = match tokio_tungstenite::connect_async(request).await {
        Ok((s, _)) => s,
        Err(err) => {
            tracing::debug!("remote: {what}: {err}");
            return refuse(StatusCode::BAD_GATEWAY, unreachable);
        }
    };
    upgrade.max_message_size(MAX_MESSAGE).on_upgrade(move |ours| join(ours, theirs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_keeps_its_headers_but_the_connections_and_maybe_its_cookies() {
        let mut h = HeaderMap::new();
        for (k, v) in [("content-type", "text/plain"), ("set-cookie", "a=b"), ("connection", "close"), ("transfer-encoding", "chunked")] {
            h.append(HeaderName::from_static(k), v.parse().unwrap());
        }
        let names = |h: HeaderMap| h.keys().map(|k| k.as_str().to_string()).collect::<Vec<_>>();
        assert_eq!(names(as_sent(&h)), ["content-type", "set-cookie"]);
        assert_eq!(names(but_cookies(&h)), ["content-type"]);
    }
}
