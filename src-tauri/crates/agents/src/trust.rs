//! What a CLI asks on its screen before its session starts, while no hook can say it (none runs
//! until it is answered): Claude Code's trust of the folder, Codex's trust of the folder and its
//! approval of Prism's hooks. Read off the agent's screen (`capture-pane`, as `question.rs`), shown
//! as its gate (`Agent::gate`), answered with its menu's keys — only a screen known for sure, and
//! still on its screen when the keys go. What is not known for sure is shown, never answered: its
//! terminal does.
//!
//! Claude Code 2.1.319, a folder never trusted: « Accessing workspace: <folder> … Quick safety
//! check: Is this a project you created or one you trust? … ❯ No, exit / Yes, I trust this folder
//! … Enter to confirm · Esc to cancel » — no digits, « No, exit » picked first. Earlier versions:
//! « Do you trust the files in this folder? … 1. Yes, proceed / 2. No, exit ».
//!
//! Antigravity CLI 1.5.20, a folder never trusted (it then adds it to `trustedWorkspaces`): «
//! Accessing workspace: <folder> Do you trust the contents of this project? … > Yes, I trust this
//! folder / No, exit · ↑/↓ Navigate · enter Confirm » — « Yes » picked first, `>` its cursor.

use anyhow::{bail, Result};
use prism_base::i18n::tr;

use crate::{provider::Provider, state::{AgentGate, GateKind}};

/// The screen's text, its colours out, a line per row.
fn lines(screen: &str) -> Vec<String> {
    screen.lines().map(crate::suggestion::visible).collect()
}

/// A line of a menu: its marker (`❯`, `›`) cut, `1.` cut, trimmed.
fn label(line: &str) -> &str {
    let l = line.trim().trim_start_matches(['❯', '›', '>']).trim_start();
    match l.split_once(". ") {
        Some((n, rest)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => rest.trim(),
        _ => l,
    }
}

/// The line the menu's cursor is on.
fn picked(line: &str) -> bool {
    let l = line.trim_start();
    l.starts_with('❯') || l.starts_with('›')
}

const CLAUDE_YES: [&str; 2] = ["Yes, I trust this folder", "Yes, proceed"];
/// The same in both versions.
const CLAUDE_NO: [&str; 1] = ["No, exit"];

/// The folder Claude Code names: the lines after « Accessing workspace: » up to a blank one (a
/// long path wraps), or the line after « Do you trust the files in this folder? ».
fn claude_folder(lines: &[String]) -> Option<String> {
    let start = lines.iter().position(|l| l.contains("Accessing workspace:") || l.contains("Do you trust the files in this folder?"))?;
    let path: String = lines[start + 1..].iter().map(|l| l.trim().trim_matches('│').trim()).skip_while(|l| l.is_empty()).take_while(|l| !l.is_empty()).collect();
    (!path.is_empty()).then_some(path)
}

/// What `provider` asks on `screen` before it starts; `None`: nothing of the kind.
pub fn read(provider: Provider, screen: &str) -> Option<AgentGate> {
    let lines = lines(screen);
    let text = lines.join("\n");
    match provider {
        Provider::Claude => {
            let asks = (text.contains("Accessing workspace:") || text.contains("Do you trust the files in this folder?")) && lines.iter().any(|l| CLAUDE_YES.contains(&label(l)));
            asks.then(|| AgentGate { kind: GateKind::Folder, folder: claude_folder(&lines), answerable: claude_keys(&lines, true).is_ok() && claude_keys(&lines, false).is_ok(), parent: None })
        }
        Provider::Codex => {
            // Its words not read for sure yet: shown, answered in its terminal.
            // A menu at the bottom of its screen, its line picked numbered, nothing of its prompt
            // under it: its history uses the same `›` (a past message « › 2. review the hook »).
            let numbered = |l: &str| l.trim_start().trim_start_matches(['❯', '›']).trim_start().split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            let at = lines.iter().rposition(|l| picked(l) && numbered(l))?;
            let below = &lines[at + 1..];
            if below.iter().any(|l| l.contains("? for shortcuts") || l.contains("context left")) || below.iter().filter(|l| !l.trim().is_empty() && !numbered(l)).count() > 3 {
                return None;
            }
            // Its words: the lines just above its menu, and the menu.
            let low = lines[at.saturating_sub(12)..].join("\n").to_lowercase();
            let kind = if low.contains("hook") && (low.contains("approve") || low.contains("trust") || low.contains("review")) {
                GateKind::Hooks
            } else if low.contains("trust") && (low.contains("folder") || low.contains("directory")) {
                GateKind::Folder
            } else if low.contains("update available") {
                GateKind::Other
            } else {
                return None;
            };
            Some(AgentGate { kind, folder: None, answerable: false, parent: None })
        }
        Provider::Antigravity => {
            let asks = text.contains(AGY_ASKS) && lines.iter().any(|l| CLAUDE_YES.contains(&label(l)));
            asks.then(|| AgentGate { kind: GateKind::Folder, folder: agy_folder(&lines), answerable: agy_keys(&lines, true).is_ok() && agy_keys(&lines, false).is_ok(), parent: None })
        }
        Provider::CommandCode | Provider::OpenCode => None,
    }
}

/// Antigravity CLI's question.
const AGY_ASKS: &str = "Do you trust the contents of this project?";

/// The folder Antigravity CLI names: the lines after « Accessing workspace: » up to its question
/// or a blank one (a long path wraps).
fn agy_folder(lines: &[String]) -> Option<String> {
    let start = lines.iter().position(|l| l.contains("Accessing workspace:"))?;
    let path: String = lines[start + 1..].iter().map(|l| l.trim()).skip_while(|l| l.is_empty()).take_while(|l| !l.is_empty() && !l.contains(AGY_ASKS)).collect();
    (!path.is_empty()).then_some(path)
}

/// Antigravity CLI's menu: its cursor `>`, the arrows from it to the line wanted, then Enter.
fn agy_keys(lines: &[String], yes: bool) -> Result<Vec<&'static str>> {
    let unknown = || anyhow::anyhow!(tr("its question is not one Prism knows: answer it in its terminal"));
    let ask = lines.iter().rposition(|l| l.contains(AGY_ASKS)).ok_or_else(unknown)?;
    let options: Vec<&String> = lines[ask..].iter().filter(|l| CLAUDE_YES.contains(&label(l)) || CLAUDE_NO.contains(&label(l))).collect();
    if options.len() != 2 {
        return Err(unknown());
    }
    let want = options.iter().position(|l| if yes { CLAUDE_YES.contains(&label(l)) } else { CLAUDE_NO.contains(&label(l)) }).ok_or_else(unknown)?;
    let at = options.iter().position(|l| l.trim_start().starts_with('>')).ok_or_else(unknown)?;
    let arrow = if want > at { "Down" } else { "Up" };
    let mut keys = vec![arrow; want.abs_diff(at)];
    keys.push("Enter");
    Ok(keys)
}

/// Claude Code's menu: the arrows from the line picked to the one wanted, then Enter.
fn claude_keys(lines: &[String], yes: bool) -> Result<Vec<&'static str>> {
    let options: Vec<&String> = lines.iter().filter(|l| CLAUDE_YES.contains(&label(l)) || CLAUDE_NO.contains(&label(l))).collect();
    let want = options.iter().position(|l| if yes { CLAUDE_YES.contains(&label(l)) } else { CLAUDE_NO.contains(&label(l)) });
    let at = options.iter().position(|l| picked(l));
    let (Some(want), Some(at)) = (want, at) else { bail!(tr("its question is not one Prism knows: answer it in its terminal")) };
    if options.len() != 2 {
        bail!(tr("its question is not one Prism knows: answer it in its terminal"));
    }
    let arrow = if want > at { "Down" } else { "Up" };
    let mut keys = vec![arrow; want.abs_diff(at)];
    keys.push("Enter");
    Ok(keys)
}

/// The keys answering the gate on `screen` (`yes`: trust, approve), only if it is one Prism knows
/// for sure and still the one shown as `kind`.
pub fn keys(provider: Provider, screen: &str, kind: GateKind, yes: bool) -> Result<Vec<&'static str>> {
    let Some(gate) = read(provider, screen) else { bail!(tr("its question is no longer on its screen")) };
    if gate.kind != kind || !gate.answerable {
        bail!(tr("its question is not one Prism knows: answer it in its terminal"));
    }
    match provider {
        Provider::Claude => claude_keys(&lines(screen), yes),
        Provider::Antigravity => agy_keys(&lines(screen), yes),
        _ => bail!(tr("its question is not one Prism knows: answer it in its terminal")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Claude Code 2.1.319's, as captured (a long path wrapped).
    const CLAUDE: &str = "────────────────────────────────────────\n Accessing workspace:\n\n /private/tmp/claude-502/-Users-denis/\n scratchpad/trust-probe/claude\n\n Quick safety check: Is this a project you created or one you trust? (Like your own code, a\n well-known open source project, or work from your team).\n\n Claude Code'll be able to read, edit, and execute files here.\n\n Security guide\n\n ❯ No, exit\n   Yes, I trust this folder\n\n Enter to confirm · Esc to cancel\n";

    #[test]
    fn reads_claude_codes_trust_of_its_folder() {
        let g = read(Provider::Claude, CLAUDE).unwrap();
        assert_eq!((g.kind, g.answerable), (GateKind::Folder, true));
        assert_eq!(g.folder.as_deref(), Some("/private/tmp/claude-502/-Users-denis/scratchpad/trust-probe/claude"));
        assert_eq!(read(Provider::Claude, "❯ Try \"fix the tests\"\n  ? for shortcuts"), None);
    }

    #[test]
    fn answers_it_with_the_arrows_from_the_line_picked() {
        assert_eq!(keys(Provider::Claude, CLAUDE, GateKind::Folder, true).unwrap(), ["Down", "Enter"]);
        assert_eq!(keys(Provider::Claude, CLAUDE, GateKind::Folder, false).unwrap(), ["Enter"]);
        let moved = CLAUDE.replace(" ❯ No, exit\n   Yes, I trust", "   No, exit\n ❯ Yes, I trust");
        assert_eq!(keys(Provider::Claude, &moved, GateKind::Folder, true).unwrap(), ["Enter"]);
        assert_eq!(keys(Provider::Claude, &moved, GateKind::Folder, false).unwrap(), ["Up", "Enter"]);
        let older = "Do you trust the files in this folder?\n\n/Users/me/app\n\n❯ 1. Yes, proceed\n  2. No, exit\n";
        assert_eq!(keys(Provider::Claude, older, GateKind::Folder, true).unwrap(), ["Enter"]);
        assert_eq!(read(Provider::Claude, older).unwrap().folder.as_deref(), Some("/Users/me/app"));
    }

    #[test]
    fn sends_nothing_once_it_is_gone_or_unknown() {
        assert!(keys(Provider::Claude, "❯ \n  ? for shortcuts", GateKind::Folder, true).is_err());
        // Its cursor not found: not answered blind.
        assert!(keys(Provider::Claude, &CLAUDE.replace('❯', " "), GateKind::Folder, true).is_err());
        assert!(!read(Provider::Claude, &CLAUDE.replace('❯', " ")).unwrap().answerable);
    }

    /// Antigravity CLI 1.5.20's, as captured.
    const AGY: &str = "Accessing workspace:\n/private/tmp/scratchpad/agyws2\nDo you trust the contents of this project?\nAntigravity CLI requires permission to read, edit, and execute files here.\n\n> Yes, I trust this folder\n  No, exit\n  ↑/↓ Navigate · enter Confirm\n                                              auto · Gemini 4 Neon · high\n";

    #[test]
    fn reads_and_answers_antigravity_s_trust_of_its_folder() {
        let g = read(Provider::Antigravity, AGY).unwrap();
        assert_eq!((g.kind, g.answerable), (GateKind::Folder, true));
        assert_eq!(g.folder.as_deref(), Some("/private/tmp/scratchpad/agyws2"));
        assert_eq!(keys(Provider::Antigravity, AGY, GateKind::Folder, true).unwrap(), ["Enter"]);
        assert_eq!(keys(Provider::Antigravity, AGY, GateKind::Folder, false).unwrap(), ["Down", "Enter"]);
        // Its prompt, `>` too: no question.
        assert_eq!(read(Provider::Antigravity, "> Auto mode: edits & safe commands auto-approved\n? for shortcuts"), None);
        assert!(!read(Provider::Antigravity, &AGY.replace("> Yes", "  Yes")).unwrap().answerable, "its cursor not found");
    }

    #[test]
    fn codex_is_shown_never_answered() {
        let update = "  Update available · 0.166.0 → 0.167.0\n\n› 1. Update now (runs `brew upgrade --cask codex`)\n  2. Skip\n  3. Skip until next version\n\n  enter continue · esc skip\n";
        let g = read(Provider::Codex, update).unwrap();
        assert_eq!((g.kind, g.answerable), (GateKind::Other, false));
        let folder = "Do you trust the contents of this directory?\n› 1. Yes, continue\n  2. No, quit\n";
        assert_eq!(read(Provider::Codex, folder).unwrap().kind, GateKind::Folder);
        let hooks = "Review and approve the hooks this session will run\n› 1. Approve\n  2. Not now\n";
        assert_eq!(read(Provider::Codex, hooks).unwrap().kind, GateKind::Hooks);
        assert!(keys(Provider::Codex, folder, GateKind::Folder, true).is_err());
        assert_eq!(read(Provider::Codex, "› Ask Codex to do anything\n  ? for shortcuts"), None);
        // A past message of its history, its prompt under it: no gate.
        let history = "› 2. review the hook script and trust it\n\n• Done: the hook now runs.\n\n› Ask Codex to do anything\n\n  ? for shortcuts · 92% context left\n";
        assert_eq!(read(Provider::Codex, history), None);
        let scrolled = format!("› 1. review the hook and approve it\n{}", "• some reply line\n".repeat(6));
        assert_eq!(read(Provider::Codex, &scrolled), None);
    }
}
