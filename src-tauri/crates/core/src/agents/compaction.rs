//! When Claude Code compacts a conversation on its own, so that it is never a surprise: by size
//! (near the end of its auto-compact window, 400k by default on a 1M model) and, left idle, before
//! its prompt cache expires. Worked out by `prism hook`, which Claude Code starts with its own
//! environment, from the settings files it reads itself (managed, project, user). Claude Code
//! tells its resolved window to no hook: these are its documented rules
//! (code.claude.com/docs/en/model-config, « Context window and auto-compaction »).

use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::context::{native_1m, LastReply, WINDOW, WINDOW_1M};

/// The window Anthropic tunes for the current 1M models (`auto`), and the version that brought it.
const AUTO: u64 = 400_000;
const AUTO_SINCE: (u64, u64, u64) = (2, 1, 334);
/// What Claude Code keeps free at the end of its window: it compacts at 367k of 400k, 967k of 1M.
const RESERVE: u64 = 33_000;
/// The smallest window it takes, from a setting as from a variable.
const SMALLEST: u64 = 100_000;
/// Left idle: from this size, and this long after the last reply (the prompt cache lives an hour;
/// 53 to 55 min over 187 compactions, measured).
const IDLE_FROM: u64 = 200_000;
const IDLE_MINUTES: i64 = 54;

/// What sets the auto-compact window.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum CompactionBy {
    /// Claude Code's own choice for the model.
    Auto,
    /// A settings file (`/autocompact` writes there).
    Settings,
    /// `CLAUDE_CODE_AUTO_COMPACT_WINDOW`.
    Env,
}

/// When Claude Code compacts the conversation on its own.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Compaction {
    /// About how many tokens it compacts at; absent: auto-compaction is off.
    pub at: Option<u64>,
    /// The auto-compact window this comes from.
    pub window: u64,
    pub by: CompactionBy,
    /// The size from which it compacts a conversation left idle; absent: it does not.
    pub idle_from: Option<u64>,
    /// When it does, if nothing happens until then: that size is reached.
    pub idle_at: Option<DateTime<Utc>>,
}

/// The compaction of the conversation whose last reply is `last`, for the session of this process
/// (a hook's): its environment, the settings files of its account and of its project.
pub fn of_session(last: &LastReply, cwd: Option<&Path>) -> Option<Compaction> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let home = var("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| dirs::home_dir().map(|h| h.join(".claude")));
    let project = var("CLAUDE_PROJECT_DIR").map(PathBuf::from).or_else(|| cwd.map(Path::to_path_buf));
    let files: Vec<Value> = settings_files(home.as_deref(), project.as_deref()).iter().filter_map(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok()).collect();
    resolve(last, &files, &var)
}

/// Claude Code's settings files, the one that wins first.
fn settings_files(home: Option<&Path>, project: Option<&Path>) -> Vec<PathBuf> {
    let managed = if cfg!(target_os = "macos") {
        "/Library/Application Support/ClaudeCode/managed-settings.json"
    } else if cfg!(windows) {
        r"C:\Program Files\ClaudeCode\managed-settings.json"
    } else {
        "/etc/claude-code/managed-settings.json"
    };
    let project = project.map(|p| p.join(".claude"));
    let in_home = |f: &str| home.map(|h| h.join(f));
    let in_project = |f: &str| project.as_ref().map(|p| p.join(f));
    [in_home("remote-settings.json"), Some(managed.into()), in_project("settings.local.json"), in_project("settings.json"), in_home("settings.json")].into_iter().flatten().collect()
}

/// `files`: the settings, the one that wins first. `var`: the process's environment, under the
/// variables the settings set (`env`).
fn resolve(last: &LastReply, files: &[Value], var: &dyn Fn(&str) -> Option<String>) -> Option<Compaction> {
    // Claude Code's models only: behind a gateway, another name has a window it alone knows.
    let asked = last.requested.as_deref().or(last.model.as_deref())?;
    let model = canonical(last.model.as_deref().unwrap_or(asked));
    if !model.starts_with("claude-") {
        return None;
    }
    let text = |v: &Value| v.as_str().map(String::from).or_else(|| (v.is_number() || v.is_boolean()).then(|| v.to_string()));
    let env = |k: &str| files.iter().find_map(|f| f.get("env")?.get(k).and_then(text)).or_else(|| var(k));
    let on = |k: &str| env(k).is_some_and(|v| matches!(v.trim().to_lowercase().as_str(), "1" | "true" | "yes" | "on"));
    let setting = |k: &str| files.iter().find_map(|f| f.get(k)?.as_bool());

    let size = if on("CLAUDE_CODE_DISABLE_1M_CONTEXT") { WINDOW } else { last.context.size.unwrap_or(WINDOW) };
    let percent = env("CLAUDE_AUTOCOMPACT_PCT_OVERRIDE").and_then(|v| v.trim().parse::<u64>().ok()).filter(|p| (1..=100).contains(p));
    let auto = || {
        let tuned = size == WINDOW_1M && tuned(&model) && percent.is_none() && last.version.as_deref().and_then(version).is_none_or(|v| v >= AUTO_SINCE);
        // Past it already (resumed so, or a heavy base): Claude Code raised it for the conversation.
        if tuned && last.context.used < AUTO { AUTO } else { size }
    };
    let (window, by) = match env("CLAUDE_CODE_AUTO_COMPACT_WINDOW").as_deref().and_then(tokens) {
        Some(w) => (w, CompactionBy::Env),
        None => match files.iter().find_map(|f| window_in(f, &model)) {
            Some(Some(w)) => (w, CompactionBy::Settings),
            _ => (auto(), CompactionBy::Auto),
        },
    };
    let window = window.max(SMALLEST).min(size);

    let off = on("DISABLE_AUTO_COMPACT") || on("DISABLE_COMPACT") || setting("autoCompactEnabled") == Some(false);
    let full = window.saturating_sub(RESERVE);
    let at = (!off).then(|| percent.map_or(full, |p| full.min(window * p / 100)));
    // Only what is cached an hour is compacted before it expires.
    let idle = !off && setting("idleCompaction") != Some(false) && last.hour_cache != Some(false);
    let idle_from = idle.then(|| env("CLAUDE_CODE_IDLE_COMPACT_MIN_TOKENS").and_then(|v| v.trim().parse::<u64>().ok()).filter(|n| *n > 0).map_or(IDLE_FROM, |n| n.max(SMALLEST)));
    let idle_at = idle_from.filter(|from| last.context.used >= *from).and(last.at).map(|at| at + Duration::minutes(IDLE_MINUTES));
    Some(Compaction { at, window, by, idle_from, idle_at })
}

/// The window a settings file gives the model: its own first, then the one of every model. Inner
/// none: `auto`, which hides the files below.
fn window_in(file: &Value, model: &str) -> Option<Option<u64>> {
    let own = file.get("modelSettings").and_then(Value::as_object).and_then(|m| m.iter().find(|(name, _)| canonical(name) == model)).and_then(|(_, s)| s.get("autoCompactWindow"));
    [own, file.get("autoCompactWindow")].into_iter().flatten().find_map(|v| match v {
        Value::String(s) if s == "auto" => Some(None),
        Value::Number(n) => n.as_u64().map(Some),
        _ => None,
    })
}

/// The model's name without its window (`[1m]`) nor its date (`-20251101`), as settings name it.
fn canonical(model: &str) -> String {
    let model = model.strip_suffix("[1m]").unwrap_or(model);
    match model.rsplit_once('-') {
        Some((name, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => name.into(),
        _ => model.into(),
    }
}

/// Whether `auto` is tuned for the model: every 1M one but the 4.6, and Haiku from 5.5.
fn tuned(model: &str) -> bool {
    native_1m(model) && !matches!(model, "claude-opus-4-6" | "claude-sonnet-4-6" | "claude-haiku-5")
}

/// A count of tokens, `200000`, `200k` or `1M`.
fn tokens(v: &str) -> Option<u64> {
    let v = v.trim().to_lowercase();
    let (n, unit) = match v.strip_suffix('k') {
        Some(n) => (n, 1000.0),
        None => v.strip_suffix('m').map_or((v.as_str(), 1.0), |n| (n, 1_000_000.0)),
    };
    n.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0).map(|n| (n * unit) as u64)
}

fn version(v: &str) -> Option<(u64, u64, u64)> {
    let mut parts = v.split(['.', '-']).map(|p| p.parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::agents::context::ContextUse;

    fn last(model: &str, used: u64, size: u64) -> LastReply {
        LastReply {
            context: ContextUse { used, size: Some(size), compaction: None },
            requested: Some(model.into()),
            model: Some(model.into()),
            version: Some("2.1.358".into()),
            at: "2027-01-01T10:00:00Z".parse().ok(),
            hour_cache: Some(true),
        }
    }

    fn of(last: &LastReply, files: &[Value], vars: &[(&str, &str)]) -> Compaction {
        resolve(last, files, &|k| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())).unwrap()
    }

    #[test]
    fn compacts_where_claude_code_does_by_default() {
        let c = of(&last("claude-opus-5-6", 90_000, 1_000_000), &[], &[]);
        assert_eq!((c.at, c.window, c.by, c.idle_from, c.idle_at), (Some(367_000), 400_000, CompactionBy::Auto, Some(200_000), None));
        let at = |l: &LastReply| of(l, &[], &[]).at;
        assert_eq!(at(&last("claude-haiku-4-5-20251001", 90_000, 200_000)), Some(167_000));
        assert_eq!(at(&last("claude-opus-4-6", 90_000, 1_000_000)), Some(967_000), "not one of the models tuned");
        assert_eq!(at(&last("claude-opus-5-6", 450_000, 1_000_000)), Some(967_000), "resumed past it: raised for the conversation");
        assert_eq!(at(&LastReply { version: Some("2.1.333".into()), ..last("claude-opus-5-6", 90_000, 1_000_000) }), Some(967_000), "before auto was tuned");
        assert_eq!(resolve(&last("my-gateway-model", 90_000, 200_000), &[], &|_| None), None);
    }

    #[test]
    fn follows_the_settings_the_closest_first() {
        let l = last("claude-opus-5-6", 90_000, 1_000_000);
        let user = json!({ "autoCompactWindow": 300_000, "modelSettings": { "claude-opus-5-6": { "autoCompactWindow": 500_000 } } });
        let c = of(&l, std::slice::from_ref(&user), &[]);
        assert_eq!((c.at, c.by), (Some(467_000), CompactionBy::Settings), "the model's own before every model's");
        assert_eq!(of(&last("claude-sonnet-5", 9, 1_000_000), std::slice::from_ref(&user), &[]).window, 300_000);
        assert_eq!(of(&l, &[json!({ "autoCompactWindow": 250_000 }), user.clone()], &[]).window, 250_000, "the project's before the user's");
        let auto = json!({ "modelSettings": { "claude-opus-5-6": { "autoCompactWindow": "auto" } } });
        assert_eq!(of(&l, &[auto, user.clone()], &[]).by, CompactionBy::Auto);
        let c = of(&l, &[user], &[("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "200k")]);
        assert_eq!((c.window, c.by), (200_000, CompactionBy::Env));
        assert_eq!(of(&l, &[json!({ "env": { "CLAUDE_CODE_AUTO_COMPACT_WINDOW": "5M" } })], &[]).window, 1_000_000, "no more than the model's");
        assert_eq!(of(&l, &[], &[("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "200")]).window, 100_000, "no less than the smallest");
        assert_eq!(of(&l, &[], &[("CLAUDE_CODE_DISABLE_1M_CONTEXT", "1")]).at, Some(167_000));
        assert_eq!(of(&l, &[], &[("CLAUDE_AUTOCOMPACT_PCT_OVERRIDE", "50")]).at, Some(500_000), "a percentage opens the whole window");
    }

    #[test]
    fn says_when_it_is_off() {
        let l = last("claude-opus-5-6", 250_000, 1_000_000);
        for c in [of(&l, &[json!({ "autoCompactEnabled": false })], &[]), of(&l, &[], &[("DISABLE_AUTO_COMPACT", "1")]), of(&l, &[json!({ "env": { "DISABLE_COMPACT": 1 } })], &[])] {
            assert_eq!((c.at, c.idle_from, c.idle_at), (None, None, None));
        }
    }

    #[test]
    fn compacts_an_idle_conversation_before_its_cache_expires() {
        let l = last("claude-opus-5-6", 250_000, 1_000_000);
        assert_eq!(of(&l, &[], &[]).idle_at, "2027-01-01T10:54:00Z".parse().ok());
        assert_eq!(of(&l, &[], &[("CLAUDE_CODE_IDLE_COMPACT_MIN_TOKENS", "300000")]).idle_at, None);
        let off = of(&l, &[json!({ "idleCompaction": false })], &[]);
        assert_eq!((off.at, off.idle_from, off.idle_at), (Some(367_000), None, None));
        assert_eq!(of(&LastReply { hour_cache: Some(false), ..l }, &[], &[]).idle_from, None, "cached five minutes: never");
    }
}
