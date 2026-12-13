//! What the assistant tells the user on its own (`assistant_tell`): one line each, at a level —
//! `info` enters the thread, `notice` is worth a look (the phone is woken at « important »). Prism
//! keeps the last ones, and when the user last read them, in `told.json` in the assistant's
//! folder, by profile: the phone's Home and its Assistant tab show them, and a push says the line.

use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::Config;

/// The lines kept, the latest last.
pub const KEPT: usize = 50;
/// A line's length at most, in characters: one line, not a message.
pub const LINE_MOST: usize = 280;

/// How much a line asks of the user.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "ToldLevel"))]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// It enters the thread, nothing else.
    #[default]
    Info,
    /// Worth a look: the phone is woken at `[remote] assistant_push = "important"`.
    Notice,
}

/// A line the assistant said on its own.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "ToldLine"))]
pub struct Line {
    pub at: DateTime<Utc>,
    pub text: String,
    pub level: Level,
    /// Where it comes from, in a few words (« MR !142 · shop »).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub source: Option<String>,
    /// The session (an agent's id) that said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub agent: Option<String>,
}

/// `told.json`: its lines, the latest last, and up to when the user read them.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct Told {
    pub lines: Vec<Line>,
    /// Read up to then (the Assistant tab or panel opened); absent: never.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub seen: Option<DateTime<Utc>>,
}

impl Told {
    /// A line added, the oldest let go past `KEPT`. The text on one line, cut to `LINE_MOST`.
    pub fn add(&mut self, mut line: Line) -> &Line {
        line.text = one_line(&line.text);
        line.source = line.source.map(|s| one_line(&s)).filter(|s| !s.is_empty());
        self.lines.push(line);
        if self.lines.len() > KEPT {
            self.lines.drain(..self.lines.len() - KEPT);
        }
        self.lines.last().unwrap()
    }

    /// The lines said after the user last read them.
    pub fn unread(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(|l| self.seen.is_none_or(|s| l.at > s))
    }

    /// Read up to `now`; whether that changed anything.
    pub fn read(&mut self, now: DateTime<Utc>) -> bool {
        if self.unread().next().is_none() {
            return false;
        }
        self.seen = Some(now);
        true
    }
}

/// The text on one line, its spaces squeezed, cut to `LINE_MOST` characters.
fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > LINE_MOST { format!("{}…", line.chars().take(LINE_MOST - 1).collect::<String>()) } else { line }
}

pub fn path(cfg: &Config) -> PathBuf {
    super::dir(cfg).join("told.json")
}

pub fn load(cfg: &Config) -> Told {
    load_from(&path(cfg))
}

/// Read as written; missing or unreadable, nothing told.
pub fn load_from(file: &Path) -> Told {
    std::fs::read_to_string(file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(cfg: &Config, told: &Told) -> Result<()> {
    save_to(&path(cfg), told)
}

pub fn save_to(file: &Path, told: &Told) -> Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(told)?)?;
    std::fs::rename(&tmp, file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(min: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 12, 9, min, 0).unwrap()
    }
    fn line(min: u32, text: &str) -> Line {
        Line { at: at(min), text: text.into(), level: Level::Info, source: None, agent: None }
    }

    #[test]
    fn a_line_is_one_line_and_the_last_ones_are_kept() {
        let mut told = Told::default();
        let l = told.add(Line { source: Some("  MR !142 ·\nshop ".into()), ..line(0, "Your MR\n\n  is   merged.") });
        assert_eq!(l.text, "Your MR is merged.");
        assert_eq!(l.source.as_deref(), Some("MR !142 · shop"));
        let long = "x".repeat(LINE_MOST + 20);
        assert_eq!(told.add(line(1, &long)).text.chars().count(), LINE_MOST);
        assert_eq!(told.add(Line { source: Some(" ".into()), ..line(2, "a") }).source, None);
        for i in 0..KEPT + 5 {
            told.add(line(3, &format!("n{i}")));
        }
        assert_eq!(told.lines.len(), KEPT);
        assert_eq!(told.lines.last().unwrap().text, format!("n{}", KEPT + 4));
    }

    #[test]
    fn read_up_to_a_time_what_came_after_is_unread() {
        let mut told = Told::default();
        assert!(!told.read(at(0)), "nothing to read");
        told.add(line(1, "a"));
        told.add(line(2, "b"));
        assert_eq!(told.unread().count(), 2);
        assert!(told.read(at(2)));
        assert_eq!(told.unread().count(), 0);
        assert!(!told.read(at(3)), "nothing new: nothing changes");
        told.add(line(4, "c"));
        assert_eq!(told.unread().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["c"]);
    }

    #[test]
    fn kept_as_written_and_nothing_when_unreadable() {
        let dir = std::env::temp_dir().join(format!("prism-told-{}", std::process::id()));
        let file = dir.join("told.json");
        let mut told = Told::default();
        told.add(Line { level: Level::Notice, ..line(1, "a") });
        told.read(at(0));
        save_to(&file, &told).unwrap();
        assert_eq!(load_from(&file), told);
        std::fs::write(&file, "{ not json").unwrap();
        assert_eq!(load_from(&file), Told::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
