//! A claude.ai page (an artifact, a Claude Doc, a design) live in a window of Prism's own: the
//! « Live » of a published card in the Chat. claude.ai refuses to be framed (`frame-ancestors`),
//! but a top-level webview is no frame. On macOS its website data store is its own
//! (`data_store_identifier`), kept between launches, so its sign-in stays; elsewhere the app's
//! own, kept too. The SSO's pages and popups open in it. One window for every profile: the
//! command is the app's (`DESK`), answered here from a profile's window too.

use prism_commands::commands::Cmd;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

const LABEL: &str = "claude-ai";
/// Its own website data store, the same at each launch: its cookies (the sign-in) persist.
const STORE: [u8; 16] = *b"prism-claude-ai1";

/// Opens `url` (a claude.ai page) in Prism's claude.ai window, made the first time.
#[tauri::command]
pub fn claude_open(app: AppHandle, url: String) -> Cmd {
    let parsed = tauri::Url::parse(&url).map_err(|e| e.to_string())?;
    if parsed.scheme() != "https" || parsed.host_str() != Some("claude.ai") {
        return Err("only a claude.ai page".to_string().into());
    }
    if let Some(w) = app.get_webview_window(LABEL) {
        w.navigate(parsed).map_err(|e| e.to_string())?;
        w.show().and_then(|()| w.set_focus()).map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut b = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::External(parsed))
        .title("claude.ai")
        .inner_size(1280.0, 900.0)
        .min_inner_size(640.0, 480.0)
        // The SSO's popups (an identity provider's window) open as the page asks.
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Allow);
    #[cfg(target_os = "macos")]
    {
        b = b.data_store_identifier(STORE);
    }
    b.build().map_err(|e| e.to_string())?;
    Ok(())
}
