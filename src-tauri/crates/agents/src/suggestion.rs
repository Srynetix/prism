//! The next prompt Claude Code suggests after a turn: dimmed text in its empty input
//! (`❯ run it`), read off the agent's screen. Not in its transcript nor its hooks: the screen is
//! the only place it is. Sent as any prompt would be, it is the same as accepting it there.

/// The suggestion on `screen` (a capture with its colours, `capture-pane -e`): the text after
/// the last `❯` when it is all dimmed (typed text is not); `None` without one. Claude Code's
/// first-run placeholder (`Try "…"`) is not a suggestion.
pub fn read(screen: &str) -> Option<String> {
    let line = screen.lines().rev().find(|l| visible(l).trim_start().starts_with('❯'))?;
    let after = &line[line.find('❯')? + '❯'.len_utf8()..];
    let mut dim = false;
    let mut text = String::new();
    let mut chars = after.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // CSI: ESC [ params final; only SGR (`m`) changes the dimming.
            if chars.next_if_eq(&'[').is_none() {
                chars.next();
                continue;
            }
            let mut params = String::new();
            let mut fin = 'm';
            for p in chars.by_ref() {
                if ('@'..='~').contains(&p) {
                    fin = p;
                    break;
                }
                params.push(p);
            }
            if fin == 'm' {
                sgr(&params, &mut dim);
            }
        } else if !c.is_whitespace() && !dim {
            return None;
        } else {
            text.push(c);
        }
    }
    let text = text.trim();
    (!text.is_empty() && !text.starts_with("Try \"")).then(|| text.chars().take(500).collect())
}

/// Applies an SGR's parameters to the dimming: 2 on, 22 or a reset off; colours skipped whole.
fn sgr(params: &str, dim: &mut bool) {
    let mut it = params.split(';');
    while let Some(p) = it.next() {
        match p {
            "" | "0" | "22" => *dim = false,
            "2" => *dim = true,
            "38" | "48" | "58" => match it.next() {
                Some("5") => {
                    it.next();
                }
                Some("2") => {
                    it.nth(2);
                }
                _ => {}
            },
            _ => {}
        }
    }
}

/// A line without its escape sequences.
pub(crate) fn visible(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.next() == Some('[') {
                for p in chars.by_ref() {
                    if ('@'..='~').contains(&p) {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// How many suggestions an agent keeps, the one on its screen included.
const KEPT: usize = 6;

/// The suggestions each agent's screen showed, newest first, while Prism runs: an earlier one can
/// still be sent (Claude Code shows one at a time, and drops it at the next turn).
#[derive(Default)]
pub(crate) struct History(std::collections::HashMap<String, Vec<String>>);

impl History {
    /// `text` seen on the agent's screen: first, once.
    pub fn note(&mut self, id: &str, text: &str) {
        let list = self.0.entry(id.to_string()).or_default();
        if list.first().is_some_and(|t| t == text) {
            return;
        }
        list.retain(|t| t != text);
        list.insert(0, text.to_string());
        list.truncate(KEPT);
    }
    /// The earlier ones, newest first: all but the one on its screen now.
    pub fn earlier(&self, id: &str, now: Option<&str>) -> Vec<String> {
        self.0.get(id).map(|l| l.iter().filter(|t| Some(t.as_str()) != now).cloned().collect()).unwrap_or_default()
    }
    pub fn has(&self, id: &str, text: &str) -> bool {
        self.0.get(id).is_some_and(|l| l.iter().any(|t| t == text))
    }
    /// Sent or dismissed: no longer offered.
    pub fn forget(&mut self, id: &str, text: &str) {
        if let Some(l) = self.0.get_mut(id) {
            l.retain(|t| t != text);
        }
    }
    /// Only the agents still there.
    pub fn keep(&mut self, ids: &std::collections::HashSet<&str>) {
        self.0.retain(|id, _| ids.contains(id.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "\x1b[38;2;136;136;136m────────────\x1b[39m";

    #[test]
    fn reads_the_dimmed_suggestion_of_claude_code_2_1() {
        // As captured from Claude Code 2.1.302 after a turn.
        let screen = format!("\x1b[38;2;153;153;153m\x1b[48;2;55;55;55m❯ \x1b[38;2;255;255;255mCreate a file\x1b[39m\n⏺ Done.\n{RULE}\n\x1b[39m❯ \x1b[2mrun it\x1b[0m\n{RULE}\n  -- INSERT --");
        assert_eq!(read(&screen).as_deref(), Some("run it"));
    }

    #[test]
    fn nothing_typed_nor_placeholder_nor_menu() {
        assert_eq!(read(&format!("{RULE}\n\x1b[39m❯ \n{RULE}")), None, "empty input");
        assert_eq!(read("\x1b[39m❯ \x1b[2mrun\x1b[0m it"), None, "partly typed");
        assert_eq!(read("\x1b[39m❯ run it"), None, "typed");
        assert_eq!(read("❯ \x1b[2mTry \"how does main.rs work?\"\x1b[0m"), None, "first-run placeholder");
        assert_eq!(read(" ❯ 1. \x1b[38;5;153mYes\x1b[0m\n   2. No"), None, "a menu's choice");
        assert_eq!(read("no prompt here"), None);
    }

    #[test]
    fn colours_do_not_read_as_dim() {
        // 38;2;2;2;2: a colour whose components are 2, not the dim attribute.
        assert_eq!(read("❯ \x1b[38;2;2;2;2mrun it\x1b[0m"), None);
        assert_eq!(read("❯ \x1b[2;38;5;244mrun it\x1b[22m "), Some("run it".into()));
    }

    #[test]
    fn keeps_the_earlier_suggestions_newest_first() {
        let mut h = History::default();
        h.note("a", "run the tests");
        h.note("a", "run the tests");
        h.note("a", "commit it");
        assert_eq!(h.earlier("a", Some("commit it")), ["run the tests"]);
        // Seen again: first again, not twice.
        h.note("a", "run the tests");
        assert_eq!(h.earlier("a", None), ["run the tests", "commit it"]);
        for i in 0..10 {
            h.note("a", &format!("p{i}"));
        }
        assert_eq!(h.earlier("a", None).len(), KEPT);
        assert!(!h.has("a", "commit it"));
        h.forget("a", "p9");
        assert_eq!(h.earlier("a", None)[0], "p8");
        assert!(h.earlier("b", None).is_empty());
        h.keep(&["b"].into_iter().collect());
        assert!(!h.has("a", "p8"));
    }
}
