//! The plan Claude Code proposes in plan mode (its `ExitPlanMode`), read from the transcript (the
//! Chat shows it as a card, commented on), and answered as the keys its menu takes. As Claude Code
//! 2.1.303 does it: the call carries no plan (`{}`), the plan is the file it wrote just before
//! (`~/.claude/plans/<slug>.md`, a `Write` then `Edit`s for each version); approved, the result's
//! `toolUseResult.plan` holds it. Its menu: "Yes, and use auto mode" (or "auto-accept edits"),
//! "Yes, manually approve edits", "Tell Claude what to change": that last one's digit opens a line
//! for your words, Enter sends them (the plan refused, "the user said:\n…"), shift+tab approves the
//! plan with them as its first choice (auto mode: Prism does not use it, approves, then sends them). The line takes one line: a line break
//! pasted is dropped, the words before and after glued.
//!
//! Command Code (1.88) reviews it like a PR instead ("Plan review: …"): a character typed on a
//! line opens a comment there (a paste opens none, it goes into one), Enter pins it; then ctrl+r
//! sends the comments back (it plans again), ctrl+a approves (edits allowed, comments as notes),
//! Esc refuses. `?`, `x` and `!` typed first are quick comments ("why", "cut", "risky").

use anyhow::{bail, Context, Result};
use prism_base::i18n::tr;
use serde::{Deserialize, Serialize};

use crate::question::Step;

/// A plan proposed, and what became of it.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "ProposedPlan"))]
pub struct Proposal {
    /// The tool call's id: what an answer names, so it never goes to another plan.
    pub call: String,
    /// The plan, Markdown; empty when its file was written before what Prism read.
    pub text: String,
    /// Its number among the plans of the conversation read, from 1.
    pub version: u32,
    /// `waiting` (its menu open), `approved`, `changes` (refused with your words), `refused`.
    #[cfg_attr(feature = "ts", ts(type = "'waiting' | 'approved' | 'changes' | 'refused'"))]
    pub verdict: &'static str,
    /// Your words with the answer: what to change, or what came with the approval.
    pub feedback: Option<String>,
    /// Its file, read when its writing came before what Prism read.
    #[serde(skip)]
    pub file: Option<String>,
    /// Written in a Claude Doc (`Claude_Docs__batch`, the plan beside the chat): its link, empty
    /// when its creation's answer gave none. Its text is the Doc as created: changed there (by you
    /// or the agent), the transcript does not say so.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub doc: Option<String>,
}

/// How a plan is answered.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// Approved: the agent goes on with its edits allowed ("auto-accept edits"); where its menu
    /// offers only auto mode to allow them, each edit asking you: auto mode is never this.
    Approve,
    /// Approved in auto mode (its commands run without asking): asked for by name, at the desk.
    ApproveAuto,
    /// Approved, each edit asking you.
    ApproveEach,
    /// Refused with your words: it plans again.
    Changes,
    /// Approved as `Approve`, your words sent to it next.
    ApproveWith,
}

/// A plan file of Claude Code's or Command Code's: what its `Write` and `Edit` calls make a plan of.
pub fn is_plan_file(path: &str) -> bool {
    (path.contains("/.claude/plans/") || path.contains("/.commandcode/plans/")) && path.ends_with(".md")
}

/// The plan written in a Claude Doc (plan mode with the Claude Docs connector: the Doc beside the
/// chat, `ExitPlanMode` then called without its plan): the creation call's Markdown.
pub fn doc_plan<'a>(tool: &str, input: &'a serde_json::Value) -> Option<&'a str> {
    let markdown = input.pointer("/container/create/doc/markdown")?.as_str()?;
    (tool.ends_with("Claude_Docs__batch") && !markdown.trim().is_empty()).then_some(markdown)
}

/// The Doc's link in its creation's answer: the first claude.ai address.
pub fn doc_link(answer: &str) -> Option<String> {
    let at = answer.find("https://claude.ai/")?;
    let link: String = answer[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || "/-_.~?=&%#:".contains(*c)).collect();
    let link = link.trim_end_matches(['.', ':', '?', '#', '&']);
    (link.len() > "https://claude.ai/".len() && link.len() <= 300).then(|| link.to_string())
}

/// Your words in a refused plan's result (`… the user said:\n<words>\n\nNote: …`).
pub fn feedback_of(result: &str) -> Option<String> {
    let (_, words) = result.split_once("the user said:\n")?;
    let words = words.split("\n\nNote: ").next().unwrap_or(words).trim();
    (!words.is_empty()).then(|| words.to_string())
}

/// Words for its menu's line: on one line, a line break a space.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The digits of its menu, read off its screen.
struct Menu {
    /// Approved, its edits allowed ("auto-accept edits"); failing that, each edit asking you.
    approve: char,
    /// Approved, each edit asking you ("manually approve edits").
    each: char,
    /// Approved in auto mode ("use auto mode"), or bypassing its permissions: when offered.
    auto: Option<char>,
    /// Your words: what to change.
    tell: char,
}

fn menu(screen: &str) -> Option<Menu> {
    let lines: Vec<&str> = screen.lines().collect();
    let from = lines.iter().rposition(|l| l.contains("Would you like to proceed"))?;
    let (mut edits, mut each, mut auto, mut tell) = (None, None, None, None);
    for l in &lines[from + 1..] {
        let l = l.trim_start().trim_start_matches('❯').trim_start();
        let Some((digit, label)) = l.split_once(". ") else { continue };
        let Some(d) = digit.chars().next().filter(|c| digit.len() == 1 && c.is_ascii_digit()) else { continue };
        let label = label.to_lowercase();
        if !label.starts_with("yes") {
            // "Tell Claude what to change", or your words typed in it already.
            tell = Some(d);
        } else if label.contains("auto mode") || label.contains("bypass") {
            auto.get_or_insert(d);
        } else if label.contains("manually") {
            each.get_or_insert(d);
        } else {
            edits.get_or_insert(d);
        }
    }
    let each = each?;
    Some(Menu { approve: edits.unwrap_or(each), each, auto, tell: tell? })
}

/// The keys that answer the plan whose menu `screen` shows; `text`: your words, needed to refuse
/// it or to approve with them.
pub fn keys(screen: &str, how: How, text: Option<&str>) -> Result<Vec<Step>> {
    if screen.contains("Plan review:") && screen.contains("ctrl+a") {
        return review_keys(how, text);
    }
    const DIGITS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let menu = menu(screen).context(tr("its plan's menu is not on its screen"))?;
    let digit = |d: char| DIGITS[(d as u8 - b'1') as usize];
    let words = text.map(one_line).filter(|t| !t.is_empty());
    Ok(match (how, words) {
        (How::Approve, _) => vec![Step::Key(digit(menu.approve))],
        (How::ApproveEach, _) => vec![Step::Key(digit(menu.each))],
        (How::ApproveAuto, _) => vec![Step::Key(digit(menu.auto.context(tr("its menu offers no auto mode"))?))],
        (How::Changes, Some(w)) => vec![Step::Key(digit(menu.tell)), Step::Paste(w), Step::Key("Enter")],
        // Not shift+tab on the words' line: it approves as the menu's first choice, auto mode.
        (How::ApproveWith, Some(w)) => vec![Step::Key(digit(menu.approve)), Step::Paste(w), Step::Key("Enter")],
        (How::Changes | How::ApproveWith, None) => bail!(tr("no words to send with it")),
    })
}

/// Command Code's review: your words a comment on its first line, sent back or with the approval.
fn review_keys(how: How, text: Option<&str>) -> Result<Vec<Step>> {
    let comment = |words: String| {
        let mut chars = words.chars();
        // Its first character typed opens the comment, never as a quick one.
        let first = match chars.next() {
            Some(c @ ('?' | 'x' | '!')) => format!("— {c}"),
            c => c.map(String::from).unwrap_or_default(),
        };
        let mut steps = vec![Step::Type(first)];
        let rest: String = chars.collect();
        if !rest.is_empty() {
            steps.push(Step::Paste(rest));
        }
        steps.push(Step::Key("Enter"));
        steps
    };
    let words = text.map(one_line).filter(|t| !t.is_empty());
    Ok(match (how, words) {
        (How::Approve, _) => vec![Step::Key("C-a")],
        (How::Changes, Some(w)) => [comment(w), vec![Step::Key("C-r")]].concat(),
        (How::ApproveWith, Some(w)) => [comment(w), vec![Step::Key("C-a")]].concat(),
        (How::ApproveAuto, _) => bail!(tr("its menu offers no auto mode")),
        (How::ApproveEach, _) => bail!(tr("its review offers no approval asking each edit")),
        (How::Changes | How::ApproveWith, None) => bail!(tr("no words to send with it")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Step::{Key, Paste};

    /// Claude Code 2.1.303's screen, its plan above.
    const SCREEN: &str = " Here is Claude's plan:\n Fix bug in calc.py\n 1. Fix the operator in calc.py:2.\n 2. Add a quick test.\n────\n Claude has written up a plan and is ready to execute. Would you like to proceed?\n ❯ 1. Yes, and use auto mode\n   2. Yes, manually approve edits\n   3. Tell Claude what to change\n      shift+tab to approve with this feedback\n ctrl+g to edit in Vim · ~/.claude/plans/plan-a-fix.md\n";

    #[test]
    fn answers_as_its_menu_takes_it() {
        assert_eq!(keys(SCREEN, How::Approve, None).unwrap(), vec![Key("2")], "never auto mode unasked: each edit asking, the plan's own numbered steps not the menu");
        assert_eq!(keys(SCREEN, How::ApproveAuto, None).unwrap(), vec![Key("1")]);
        assert_eq!(keys(SCREEN, How::ApproveEach, Some("ignored")).unwrap(), vec![Key("2")]);
        assert_eq!(keys(SCREEN, How::Changes, Some("Put the test\nin tests/.")).unwrap(), vec![Key("3"), Paste("Put the test in tests/.".into()), Key("Enter")]);
        assert_eq!(keys(SCREEN, How::ApproveWith, Some("Keep it minimal.")).unwrap(), vec![Key("2"), Paste("Keep it minimal.".into()), Key("Enter")]);
        assert!(keys(SCREEN, How::Changes, Some("  ")).is_err(), "nothing to say");
        assert!(keys(" ❯ 1. Yes\n", How::Approve, None).is_err(), "no menu of a plan");
        let older = " Would you like to proceed?\n ❯ 1. Yes, and auto-accept edits\n   2. Yes, manually approve edits\n   3. Tell Claude what to change\n";
        assert_eq!(keys(older, How::Approve, None).unwrap(), vec![Key("1")], "its edits allowed where offered");
        assert!(keys(older, How::ApproveAuto, None).is_err(), "no auto mode offered");
    }

    /// Command Code 1.88.2's review, as tried: a comment typed then pinned, ctrl+r or ctrl+a.
    #[test]
    fn answers_command_codes_review() {
        let screen = "Plan review: Create hello.txt · ~/.commandcode/plans/hello-txt.md · v1\n   1   # Plan: Create hello.txt\n REVIEW\nApprove ctrl+a   executes the plan\nCancel esc\ntype + enter to comment · quick: ? why  x cut  ! risky · ctrl+g $EDITOR";
        assert_eq!(keys(screen, How::Approve, None).unwrap(), vec![Key("C-a")]);
        assert_eq!(keys(screen, How::Changes, Some("Write bye.\nSkip step 2.")).unwrap(), vec![Step::Type("W".into()), Paste("rite bye. Skip step 2.".into()), Key("Enter"), Key("C-r")]);
        assert_eq!(keys(screen, How::ApproveWith, Some("x too")).unwrap(), vec![Step::Type("— x".into()), Paste(" too".into()), Key("Enter"), Key("C-a")], "never a quick comment");
        assert!(keys(screen, How::ApproveEach, None).is_err() && keys(screen, How::ApproveAuto, None).is_err());
    }

    /// An older menu: four choices, the context cleared first.
    #[test]
    fn reads_another_menu() {
        let screen = "Would you like to proceed?\n ❯ 1. Yes, clear context and auto-accept edits\n   2. Yes, and auto-accept edits\n   3. Yes, manually approve edits\n   4. No, keep planning\n";
        assert_eq!(keys(screen, How::Approve, None).unwrap(), vec![Key("1")]);
        assert_eq!(keys(screen, How::ApproveEach, None).unwrap(), vec![Key("3")]);
        assert_eq!(keys(screen, How::Changes, Some("x")).unwrap()[0], Key("4"));
    }

    #[test]
    fn reads_your_words_in_its_result() {
        let r = "The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). To tell you how to proceed, the user said:\nStep 2: put the test in tests/.\n\nNote: The user's next message may contain a correction or preference.";
        assert_eq!(feedback_of(r).as_deref(), Some("Step 2: put the test in tests/."));
        assert_eq!(feedback_of("The user doesn't want to proceed with this tool use."), None);
        assert!(is_plan_file("/Users/x/.claude/plans/plan-a-fix.md") && !is_plan_file("/Users/x/plans/a.md"));
    }

    #[test]
    fn reads_a_plan_written_in_a_claude_doc() {
        let input = serde_json::json!({ "batch": [], "container": { "kind": "project", "create": { "name": "Fix add", "doc": { "markdown": "# Fix add" } } } });
        assert_eq!(doc_plan("mcp__claude_ai_Claude_Docs__batch", &input), Some("# Fix add"));
        assert_eq!(doc_plan("mcp__other__batch", &input), None, "another server's");
        assert_eq!(doc_plan("mcp__claude_ai_Claude_Docs__batch", &serde_json::json!({ "batch": [] })), None, "a Doc's edit");
        assert_eq!(doc_link("Created: https://claude.ai/artifact/0a1b-2c3d.\nOpen it.").as_deref(), Some("https://claude.ai/artifact/0a1b-2c3d"));
        assert_eq!(doc_link("{\"url\":\"https://claude.ai/artifact/9f\"}").as_deref(), Some("https://claude.ai/artifact/9f"));
        assert_eq!(doc_link("https://evil.example/https:/claude.ai"), None);
    }
}
