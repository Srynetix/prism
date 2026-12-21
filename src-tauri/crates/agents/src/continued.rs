//! Claude Code's continuations. A session it moves to a new one (an update restarting it, its
//! background sessions taking it over) ends its transcript with `{"type":"continued-in",
//! "continuedInSessionId": …}`; the new transcript, beside it in the same folder, starts with a
//! copy of the old one's last stretch (since its last compaction) and goes on from there. The
//! agent's conversation is the whole chain, its live part the last file.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// How far from its end a transcript's `continued-in` is looked for: it is its last line.
const TAIL: u64 = 16 * 1024;
/// A chain this long at most (a loop, a forged file: never further).
const LONGEST: usize = 8;
/// A file whose continuation is looked for: written since this long before the new one was made.
const AROUND: Duration = Duration::from_secs(10 * 60);
/// A file made this long ago without a forerunner found has none.
const SETTLED: Duration = Duration::from_secs(2 * 60);

/// Where `transcript` continued: the next file, and when (ISO 8601) — its turns written until
/// then are the old file's, copied.
#[derive(Debug, Clone, PartialEq)]
pub struct Next {
    pub path: PathBuf,
    pub at: String,
}

/// The file `transcript` continued in, beside it; none while it goes on itself.
pub fn next(transcript: &Path) -> Option<Next> {
    let mut f = std::fs::File::open(transcript).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TAIL))).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    // Its last line only: resumed since (`--resume` of the old session), it goes on itself.
    let line = buf.split(|b| *b == b'\n').rev().find(|l| !l.iter().all(u8::is_ascii_whitespace))?;
    let r: serde_json::Value = serde_json::from_slice(line).ok()?;
    if r.get("type").and_then(|t| t.as_str()) != Some("continued-in") {
        return None;
    }
    let id = r.get("continuedInSessionId").and_then(|s| s.as_str()).filter(|s| valid(s))?;
    let path = transcript.with_file_name(format!("{id}.jsonl"));
    (path != transcript && path.is_file()).then(|| Next { path, at: r.get("timestamp").and_then(|t| t.as_str()).unwrap_or_default().to_string() })
}

/// The last file of the chain `transcript` starts.
pub fn latest(transcript: &Path) -> PathBuf {
    let mut at = transcript.to_path_buf();
    for _ in 0..LONGEST {
        match next(&at) {
            Some(n) => at = n.path,
            None => break,
        }
    }
    at
}

/// The file that continued in `transcript`, and when; looked for among those beside it written
/// around the time it was made. Kept once known: a file found never changes, and none is found
/// for a file made a while ago (its forerunner says so as it is made).
pub fn previous(transcript: &Path) -> Option<(PathBuf, String)> {
    type Known = HashMap<PathBuf, Option<(PathBuf, String)>>;
    static FOUND: Mutex<Option<Known>> = Mutex::new(None);
    // Not found lately, when it may still come (its making time unknown): looked for again later.
    static MISSED: Mutex<Option<HashMap<PathBuf, std::time::Instant>>> = Mutex::new(None);
    if let Some(known) = FOUND.lock().unwrap().get_or_insert_with(HashMap::new).get(transcript) {
        return known.clone();
    }
    if MISSED.lock().unwrap().get_or_insert_with(HashMap::new).get(transcript).is_some_and(|t| t.elapsed() < SETTLED) {
        return None;
    }
    // When it was made; a filesystem that does not keep it (overlayfs): every file beside it looked at.
    let made = std::fs::metadata(transcript).ok().and_then(|m| m.created().ok());
    let since = made.and_then(|m| m.checked_sub(AROUND)).unwrap_or(SystemTime::UNIX_EPOCH);
    let found = transcript.parent().and_then(|dir| std::fs::read_dir(dir).ok()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p != transcript && p.extension().is_some_and(|e| e == "jsonl")).filter(|p| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|m| m >= since)).find_map(|p| {
        let n = next(&p)?;
        (n.path == transcript).then_some((p, n.at))
    });
    let settled = made.and_then(|m| m.elapsed().ok()).is_some_and(|age| age > SETTLED);
    if found.is_some() || settled {
        FOUND.lock().unwrap().get_or_insert_with(HashMap::new).insert(transcript.to_path_buf(), found.clone());
    } else {
        MISSED.lock().unwrap().get_or_insert_with(HashMap::new).insert(transcript.to_path_buf(), std::time::Instant::now());
    }
    found
}

/// The chain ending at `transcript`, oldest first: each file with when the one before continued
/// in it (none for the first).
pub fn chain(transcript: &Path) -> Vec<(PathBuf, Option<String>)> {
    let mut out = vec![(transcript.to_path_buf(), None)];
    while out.len() < LONGEST {
        let Some((before, at)) = previous(&out[0].0) else { break };
        if out.iter().any(|(p, _)| *p == before) {
            break;
        }
        out[0].1 = Some(at);
        out.insert(0, (before, None));
    }
    out
}

/// The session the chain ending at `transcript` started as: the agent's own when Prism launched it.
pub fn first_session(transcript: &Path) -> Option<String> {
    chain(transcript).first().and_then(|(p, _)| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).filter(|s| valid(s))
}

/// A session's name: nothing but a UUID.
fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prism-continued-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn continued(from: &Path, to: &str, at: &str) {
        let mut s = std::fs::read_to_string(from).unwrap_or_default();
        s.push_str(&format!("{{\"type\":\"continued-in\",\"timestamp\":\"{at}\",\"sessionId\":\"x\",\"continuedInSessionId\":\"{to}\"}}\n"));
        std::fs::write(from, s).unwrap();
    }

    #[test]
    fn follows_a_session_continued_and_back() {
        let d = dir("chain");
        let (a, b, c) = (d.join("aa-1.jsonl"), d.join("bb-2.jsonl"), d.join("cc-3.jsonl"));
        std::fs::write(&a, "{\"type\":\"user\"}\n").unwrap();
        std::fs::write(&b, "{\"type\":\"user\"}\n").unwrap();
        std::fs::write(&c, "{\"type\":\"user\"}\n").unwrap();
        std::fs::write(d.join("other.jsonl"), "{\"type\":\"user\"}\n").unwrap();
        continued(&a, "bb-2", "2026-12-18T20:03:28Z");
        assert_eq!(latest(&a), b);
        continued(&b, "cc-3", "2026-12-20T08:00:00Z");
        assert_eq!(latest(&a), c);
        assert_eq!(next(&a), Some(Next { path: b.clone(), at: "2026-12-18T20:03:28Z".into() }));
        assert_eq!(chain(&c), vec![(a.clone(), None), (b.clone(), Some("2026-12-18T20:03:28Z".into())), (c.clone(), Some("2026-12-20T08:00:00Z".into()))]);
        assert_eq!(first_session(&c).as_deref(), Some("aa-1"));
        assert_eq!(chain(&d.join("other.jsonl")).len(), 1, "on its own");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_continuation_elsewhere_or_forged_is_not_followed() {
        let d = dir("forged");
        let a = d.join("aa-1.jsonl");
        std::fs::write(&a, "").unwrap();
        continued(&a, "../../etc/passwd", "t");
        assert_eq!(latest(&a), a, "not a session's name");
        continued(&a, "dd-4", "t");
        assert_eq!(latest(&a), a, "no such file beside it");
        // Continued, then resumed: it goes on itself.
        std::fs::write(d.join("ee-5.jsonl"), "").unwrap();
        continued(&a, "ee-5", "t");
        assert_eq!(latest(&a), d.join("ee-5.jsonl"));
        let mut s = std::fs::read_to_string(&a).unwrap();
        s.push_str("{\"type\":\"user\"}\n");
        std::fs::write(&a, s).unwrap();
        assert_eq!(latest(&a), a, "resumed since");
        std::fs::remove_dir_all(&d).ok();
    }
}
