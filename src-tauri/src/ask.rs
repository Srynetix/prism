//! The assistant at hand from any app: its floating window (`ask`), opened by
//! `[agents.assistant] hotkey` (a global shortcut) or `prism ask` (a key bound in the desktop where
//! the shortcut is not possible, Wayland); its dot on the menu bar's icon, whose menu says its last
//! line and « Do not disturb ».
//!
//! The window is made the first time it is asked, then hidden and shown: the same page as the main
//! one (`__PRISM_ASK__`), which mounts its field, its last messages and the card that waits. It
//! gets the snapshot's changes while shown only. It hides when it loses the focus, on Esc, or once
//! the thread opens in the main window (⌘↵).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use prism_core::assistant::Dot;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::app::AppState;

pub const LABEL: &str = "ask";

/// The floating window is shown: the snapshot's changes go to it too.
static SHOWN: AtomicBool = AtomicBool::new(false);

pub fn shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

/// The floating window, made the first time.
fn window(app: &AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    if let Some(w) = app.get_webview_window(LABEL) {
        return Ok(w);
    }
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Prism")
        .initialization_script("window.__PRISM_ASK__ = true;")
        .inner_size(560.0, 400.0)
        .min_inner_size(420.0, 240.0)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .visible(false)
        .center()
        .build()
}

/// Shown over whatever has the focus, centred, its field focused (`ask-open`).
pub fn show(app: &AppHandle) {
    let w = match window(app) {
        Ok(w) => w,
        Err(e) => return tracing::warn!("assistant window: {e}"),
    };
    SHOWN.store(true, Ordering::Relaxed);
    // Its snapshot's changes, the main window hidden or not (`app::broadcast`).
    app.state::<Arc<AppState>>().hub.set_visible(true);
    let shown = w.center().and_then(|()| w.show()).and_then(|()| w.set_focus()).and_then(|()| w.emit_to(LABEL, "ask-open", ()));
    if let Err(e) = shown {
        tracing::warn!("assistant window not shown: {e}");
    }
}

/// Hidden; the snapshot goes on to the main window only if it is shown.
pub fn hide(app: &AppHandle) {
    if !SHOWN.swap(false, Ordering::Relaxed) {
        return;
    }
    if let Some(w) = app.get_webview_window(LABEL) {
        // It stops reading its conversation while hidden (`ask-close`).
        if let Err(e) = w.hide().and_then(|()| w.emit_to(LABEL, "ask-close", ())) {
            tracing::warn!("assistant window not hidden: {e}");
        }
    }
    let main = app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false));
    app.state::<Arc<AppState>>().hub.set_visible(main);
}

/// The shortcut: shown, or hidden if it is in front already.
pub fn toggle(app: &AppHandle) {
    let front = shown() && app.get_webview_window(LABEL).is_some_and(|w| w.is_focused().unwrap_or(false));
    if front { hide(app) } else { show(app) }
}

/// The whole thread, in the main window (⌘↵, the menu's « Open the assistant », a click on the
/// lit dot).
pub fn open_thread(app: &AppHandle) {
    hide(app);
    crate::app::show_main(app);
    let _ = app.emit_to("main", "open-assistant", ());
}

/// What the menu bar shows of the assistant, as last read from the snapshot.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bar {
    /// `[agents.assistant] enabled`.
    pub on: bool,
    pub dot: Dot,
    /// The last line it told.
    pub line: Option<String>,
    /// « Do not disturb » holds.
    pub quiet: bool,
}

static BAR: Mutex<Option<Bar>> = Mutex::new(None);

/// What the menu bar shows of it now (`app::tray_menu`).
pub fn bar() -> Bar {
    BAR.lock().unwrap().clone().unwrap_or_default()
}

/// Follows the snapshot: the shortcut taken again when `hotkey` changes, the menu bar's dot and
/// menu when what they show does. Whether the window is shown or not.
pub fn watch(app: AppHandle, hub: prism_core::state::Hub) {
    tauri::async_runtime::spawn(async move {
        let mut rx = hub.subscribe();
        let mut hotkey: Option<String> = None;
        loop {
            let (key, now) = {
                let s = rx.borrow_and_update();
                let a = &s.agents_settings.assistant;
                let on = a.enabled && s.agents_settings.enabled;
                let key = if on { a.hotkey.trim().to_string() } else { String::new() };
                let quiet = s.assistant.quiet.is_some();
                (key, Bar { on, dot: if on { s.assistant.dot } else { Dot::Off }, line: s.assistant.last_line().map(String::from), quiet })
            };
            if hotkey.as_deref() != Some(key.as_str()) {
                take_shortcut(&app, hotkey.as_deref(), &key);
                hotkey = Some(key);
            }
            let changed = {
                let mut bar = BAR.lock().unwrap();
                let before = bar.replace(now.clone());
                before.as_ref() != Some(&now)
            };
            if changed {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || crate::app::show_bar(&handle, &now));
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    });
}

/// `[agents.assistant] hotkey` taken in place of the former one; one the system refuses (Wayland,
/// another app's) said once in a toast: `prism ask` opens the window too.
fn take_shortcut(app: &AppHandle, before: Option<&str>, key: &str) {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let handle = app.clone();
    let (before, key, named) = (before.map(String::from), key.to_string(), key.to_string());
    // The system's shortcuts are the main thread's (macOS).
    let taken = app.run_on_main_thread(move || {
        let gs = handle.global_shortcut();
        if let Some(b) = before.filter(|b| !b.is_empty())
            && let Err(e) = gs.unregister(b.as_str())
        {
            tracing::warn!("assistant shortcut {b} not let go: {e}");
        }
        if key.is_empty() {
            return;
        }
        if let Err(e) = gs.register(key.as_str()) {
            tracing::warn!("assistant shortcut {key}: {e}");
            let text = prism_base::tr!("The assistant's shortcut {key} could not be taken ({error}): `prism ask` opens its window too, bound to a key of your desktop.", key = key, error = e);
            if let Err(e) = handle.emit_to("main", "notice", serde_json::json!({ "text": text, "ms": 10_000 })) {
                tracing::warn!("assistant shortcut: notice not shown: {e}");
            }
        }
    });
    if let Err(e) = taken {
        tracing::warn!("assistant shortcut {named}: not taken: {e}");
    }
}

/// The window's own commands: hidden (Esc, sent), the thread opened in the main window (⌘↵).
#[tauri::command]
pub fn ask_hide(app: AppHandle) {
    hide(&app);
}

#[tauri::command]
pub fn ask_thread(app: AppHandle) {
    open_thread(&app);
}

/// The menu bar's « Do not disturb »: for an hour, or lifted.
pub fn quiet(app: &AppHandle, on: bool) {
    let state = app.state::<Arc<AppState>>().inner().clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = prism_commands::commands::assistant::quiet(&state, if on { "hour" } else { "off" }).await {
            tracing::warn!("assistant quiet: {e:#}");
        }
    });
}

/// The menu bar icon with its dot drawn at its top right: full (a line to see), pulsing (a card:
/// `big` or not, in turn), a ring (at work); a gap around it, so it reads apart from the glyph.
/// `color`: the dot's (macOS tints a template icon whole: black there).
pub fn with_dot(rgba: &[u8], w: u32, h: u32, dot: Dot, big: bool, color: [u8; 3]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    if dot == Dot::Off {
        return out;
    }
    let size = w.min(h) as f32;
    let r = size * 0.2;
    let (cx, cy) = (w as f32 - r - 1.0, r + 1.0);
    let gap = size * 0.08;
    let ring = (size * 0.07).max(1.5);
    let inner = match dot {
        Dot::Card if !big => r * 0.62,
        _ => r,
    };
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            if d > r + gap + 0.5 {
                continue;
            }
            let cover = |edge: f32| (edge - d + 0.5).clamp(0.0, 1.0);
            let alpha = match dot {
                Dot::Working => cover(r).min(1.0 - cover(r - ring)),
                _ => cover(inner),
            };
            let i = ((y * w + x) * 4) as usize;
            // The gap: the glyph cleared around the dot.
            let keep = 1.0 - cover(r + gap);
            let under = out[i + 3] as f32 / 255.0 * keep;
            let a = alpha + under * (1.0 - alpha);
            for c in 0..3 {
                let mixed = if a > 0.0 { (color[c] as f32 * alpha + out[i + c] as f32 * under * (1.0 - alpha)) / a } else { 0.0 };
                out[i + c] = mixed.round() as u8;
            }
            out[i + 3] = (a * 255.0).round() as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(px: &[u8], w: u32, x: u32, y: u32) -> u8 {
        px[((y * w + x) * 4 + 3) as usize]
    }

    #[test]
    fn the_dot_is_drawn_at_the_top_right_and_only_when_lit() {
        let (w, h) = (44, 44);
        let glyph = vec![255u8; (w * h * 4) as usize];
        assert_eq!(with_dot(&glyph, w, h, Dot::Off, true, [0, 0, 0]), glyph, "nothing to say: the icon as it is");
        let (cx, cy) = (44 - 10, 10);
        let full = with_dot(&glyph, w, h, Dot::Notice, true, [0, 0, 0]);
        assert_eq!(alpha(&full, w, cx, cy), 255);
        assert_eq!(&full[((cy * w + cx) * 4) as usize..][..3], &[0, 0, 0], "in its color");
        assert_eq!(alpha(&full, w, 2, 40), 255, "the glyph elsewhere untouched");
        // The gap around it: cleared.
        assert!(alpha(&full, w, cx - 9 - 2, cy) < 255, "a gap between the dot and the glyph");
        let ring = with_dot(&glyph, w, h, Dot::Working, true, [0, 0, 0]);
        assert_eq!(alpha(&ring, w, cx, cy), 0, "a ring: its middle empty");
        let small = with_dot(&glyph, w, h, Dot::Card, false, [0, 0, 0]);
        assert!(alpha(&small, w, cx + 7, cy) < alpha(&with_dot(&glyph, w, h, Dot::Card, true, [0, 0, 0]), w, cx + 7, cy), "a card pulses: smaller in turn");
    }
}
