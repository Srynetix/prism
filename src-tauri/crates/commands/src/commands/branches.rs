//! A project's local branches (Projects › Branches, `prism_agents::branches`): listed with their
//! verdict, deleted one by one (its worktree with it), a worktree opened on one, the clone switched
//! to one, and a tidy: origin pruned, then the safe ones deleted, each checked again.

use std::path::PathBuf;

use prism_base::{i18n::tr, tr};
use serde::Serialize;

use super::{Cmd, State};
use crate::agents::branches::{self, BranchMrs, Facts, LocalBranch, Need};
use crate::agents::AtWork;
use crate::app::AppState;
use crate::state::{Repo, Snapshot};

/// A project's clone, as the snapshot has it.
fn clone_in<'a>(snap: &'a Snapshot, repo: &str) -> Result<&'a Repo, String> {
    snap.repos.iter().find(|r| r.name == repo && r.error.is_none()).ok_or_else(|| tr!("{repo}: no clone of it on this computer", repo = repo))
}

/// A project's clone and what the snapshot says of its branches; `busy`, the agents at work.
fn facts_of(snap: &Snapshot, repo: &str, busy: AtWork) -> Result<(PathBuf, Facts), String> {
    let r = clone_in(snap, repo)?;
    Ok((PathBuf::from(&r.path), Facts { base: r.base.clone(), conventions: snap.conventions.clone(), mrs: BranchMrs::of(snap, repo), busy }))
}

/// `facts_of` with the agents at work now, a launch not in the snapshot yet among them.
async fn clone_of(state: &AppState, repo: &str) -> Cmd<(PathBuf, Facts)> {
    let busy = state.agents.at_work("", false).await?;
    Ok(facts_of(&state.hub.subscribe().borrow(), repo, busy)?)
}

/// A project's branches, `only` those named (an action's).
async fn list(state: &AppState, repo: &str, need: Need, only: Option<&[String]>) -> Cmd<(PathBuf, Vec<LocalBranch>)> {
    let (path, facts) = clone_of(state, repo).await?;
    let all = branches::list(&path, &facts, need, only).await?;
    Ok((path, all))
}

/// A branch deleted, its worktree with it when it has one (`remove_worktree`'s checks).
async fn delete_one(state: &AppState, path: &std::path::Path, b: &LocalBranch, force: bool) -> Cmd {
    if let Some(why) = b.locked.as_ref().or(b.keep.as_ref().filter(|_| !force)) {
        return Err(tr!("{branch} is kept: {why}", branch = b.name, why = why).into());
    }
    match &b.worktree {
        // Its worktree goes with it; one whose folder is gone, the branch alone (`branches::delete`).
        Some(w) if std::path::Path::new(w).is_dir() => super::agents::remove_worktree(state, w.clone(), force).await,
        _ => branches::delete(path, b, force).await.map_err(Into::into),
    }
}

/// A project's local branches, most recent first, with where each stands and its verdict.
#[prism_macros::command]
pub async fn project_branches(state: State<'_, AppState>, repo: String) -> Cmd<Vec<LocalBranch>> {
    if crate::demo::active() {
        return Ok(Vec::new());
    }
    Ok(list(&state, &repo, Need::Shown, None).await?.1)
}

/// A project's branch deleted, its worktree with it: nothing to lose, or `force` (never a locked
/// one: protected, the clone's, one an agent works on).
#[prism_macros::command]
pub async fn project_branch_delete(state: State<'_, AppState>, repo: String, branch: String, force: bool) -> Cmd {
    let (path, all) = list(&state, &repo, Need::Action, Some(std::slice::from_ref(&branch))).await?;
    let b = all.iter().find(|b| b.name == branch).ok_or_else(|| tr!("{branch}: no such branch in {repo}", branch = branch, repo = repo))?;
    delete_one(&state, &path, b, force).await?;
    tracing::info!("front: branch {branch} of {repo} deleted{}", if force { " (forced)" } else { "" });
    Ok(())
}

/// A worktree opened on a project's branch, next to its clone, without an agent: its path.
#[prism_macros::command]
pub async fn project_branch_worktree(state: State<'_, AppState>, repo: String, branch: String) -> Cmd<String> {
    let (path, all) = list(&state, &repo, Need::Action, Some(std::slice::from_ref(&branch))).await?;
    let b = all.iter().find(|b| b.name == branch).ok_or_else(|| tr!("{branch}: no such branch in {repo}", branch = branch, repo = repo))?;
    if let Some(w) = &b.worktree {
        return Err(tr!("{branch} is already checked out in {path}", branch = branch, path = w).into());
    }
    let made = tokio::task::spawn_blocking(move || branches::add_worktree(&path, &branch)).await??;
    tracing::info!("front: worktree {} opened for a branch of {repo}", made.display());
    Ok(made.display().to_string())
}

/// A project's clone switched to one of its branches: nothing uncommitted, no agent in it.
#[prism_macros::command]
pub async fn project_switch(state: State<'_, AppState>, repo: String, branch: String) -> Cmd<String> {
    let path = PathBuf::from(&clone_in(&state.hub.subscribe().borrow(), &repo)?.path);
    state.agents.folder_switch(&path, &branch).await.map_err(Into::into)
}

/// A tidy's first step: origin read again and pruned, worktrees whose folder is gone forgotten;
/// the branches as they now stand (the safe ones are what `project_tidy` deletes).
#[prism_macros::command]
pub async fn project_tidy_prepare(state: State<'_, AppState>, repo: String) -> Cmd<Vec<LocalBranch>> {
    let path = PathBuf::from(&clone_in(&state.hub.subscribe().borrow(), &repo)?.path);
    branches::refresh(&path).await?;
    Ok(list(&state, &repo, Need::Action, None).await?.1)
}

/// What a tidy did: the branches deleted, those kept and why.
#[derive(Debug, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TidyReport {
    pub deleted: Vec<String>,
    pub kept: Vec<TidyKept>,
}

#[derive(Debug, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TidyKept {
    pub branch: String,
    pub why: String,
}

/// A tidy: the branches picked from its list deleted (their worktrees with them), each checked
/// again and only when safe (done, nothing to lose, not locked). Never forced.
#[prism_macros::command]
pub async fn project_tidy(state: State<'_, AppState>, repo: String, branches: Vec<String>) -> Cmd<TidyReport> {
    let (path, all) = list(&state, &repo, Need::Action, Some(&branches)).await?;
    let (safe, kept) = tidy_plan(&all, branches);
    let mut report = TidyReport { deleted: Vec::new(), kept };
    for b in safe {
        match delete_one(&state, &path, b, false).await {
            Ok(()) => report.deleted.push(b.name.clone()),
            Err(e) => report.kept.push(TidyKept { branch: b.name.clone(), why: e.to_string() }),
        }
    }
    tracing::info!("front: tidy of {repo}: {} deleted, {} kept", report.deleted.len(), report.kept.len());
    Ok(report)
}

/// What a tidy does of the branches `picked`, `all` as they stand now (read again): those safe to
/// delete, and those kept, and why.
fn tidy_plan(all: &[LocalBranch], picked: Vec<String>) -> (Vec<&LocalBranch>, Vec<TidyKept>) {
    let (mut safe, mut kept) = (Vec::new(), Vec::new());
    for name in picked {
        match all.iter().find(|b| b.name == name) {
            Some(b) if b.safe => safe.push(b),
            Some(b) => kept.push(TidyKept { branch: name, why: b.locked.clone().or(b.keep.clone()).unwrap_or_else(|| tr("not done yet").into()) }),
            None => kept.push(TidyKept { branch: name, why: tr("no such branch any more").into() }),
        }
    }
    (safe, kept)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use chrono::{Duration, Utc};

    use super::*;
    use crate::state::{MergeRequest, MrState};

    fn sh(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn snapshot(path: &str) -> Snapshot {
        let mut snap = Snapshot::default();
        snap.repos.push(Repo { name: "app".into(), path: path.into(), project: None, branch: Some("main".into()), base: "main".into(), behind: 0, ahead: 0, dirty: false, is_main: true, error: None, forge: None });
        snap
    }

    /// A branch with an MR open has nothing delivered, whatever an older one merged; otherwise its
    /// latest merge, with that MR's head.
    #[test]
    fn an_open_mr_clears_its_branch_merge() {
        let mut snap = snapshot("/dev/app");
        let mr = |iid, branch: &str, state, hours: Option<i64>, head: &str| MergeRequest { iid, repo: Some("app".into()), source_branch: branch.into(), state, merged_at: hours.map(|h| Utc::now() - Duration::hours(h)), head_sha: Some(head.into()), ..Default::default() };
        snap.merge_requests = vec![mr(1, "feat", MrState::Merged, Some(5), "aaa"), mr(2, "feat", MrState::Opened, None, "bbb"), mr(3, "done", MrState::Merged, Some(9), "ccc"), mr(4, "done", MrState::Merged, Some(1), "ddd")];
        let (path, facts) = facts_of(&snap, "app", AtWork::default()).unwrap();
        assert_eq!(path, PathBuf::from("/dev/app"));
        assert_eq!(facts.mrs["feat"], BranchMrs { open: true, merged_at: None, merged_head: None });
        assert!(facts.mrs["feat"].merged().is_none());
        assert_eq!((facts.mrs["done"].open, facts.mrs["done"].merged_head.as_deref()), (false, Some("ddd")), "the latest merge");
        assert!(facts_of(&snap, "lib", AtWork::default()).is_err(), "no clone of it");
    }

    /// `a` and `b` merged into main, `wip` in a worktree an agent works in: the agent's branch is
    /// locked. A tidy reads its branches again and deletes `a` only: `b` has a commit since the
    /// list was shown, `wip` is locked, `gone` is no more.
    #[tokio::test]
    async fn a_tidy_checks_each_branch_again() {
        let root = std::env::temp_dir().join(format!("prism-tidy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (origin, repo) = (root.join("origin.git"), root.join("app"));
        std::fs::create_dir_all(&root).unwrap();
        sh(&root, &["init", "-q", "--bare", "-b", "main", origin.to_str().unwrap()]);
        sh(&root, &["clone", "-q", origin.to_str().unwrap(), repo.to_str().unwrap()]);
        let commit = |m: &str| sh(&repo, &["commit", "-q", "--allow-empty", "-m", m]);
        sh(&repo, &["checkout", "-q", "-b", "main"]);
        commit("init");
        for b in ["a", "b"] {
            sh(&repo, &["checkout", "-q", "-b", b, "main"]);
            commit(b);
            sh(&repo, &["checkout", "-q", "main"]);
            sh(&repo, &["merge", "-q", "--no-ff", "-m", "merge", b]);
        }
        sh(&repo, &["push", "-q", "-u", "origin", "main"]);
        let wt = root.join("app.worktrees/wip");
        sh(&repo, &["worktree", "add", "-q", "-b", "wip", wt.to_str().unwrap(), "main"]);
        // The agent works in a folder of the worktree.
        let busy = AtWork(vec![("Fixer".into(), vec![std::fs::canonicalize(&wt).unwrap().join("src")])]);
        let (_, facts) = facts_of(&snapshot(repo.to_str().unwrap()), "app", busy).unwrap();
        let shown = branches::list(&repo, &facts, Need::Shown, None).await.unwrap();
        let get = |n: &str| shown.iter().find(|x| x.name == n).unwrap_or_else(|| panic!("{n}: {shown:?}")).clone();
        assert!(get("a").safe && get("b").safe, "{shown:?}");
        assert_eq!(get("wip").locked.as_deref(), Some("the agent “Fixer” works on it"));
        assert!(!get("wip").safe);

        sh(&repo, &["checkout", "-q", "b"]);
        commit("since the list");
        sh(&repo, &["checkout", "-q", "main"]);
        let picked: Vec<String> = ["a", "b", "wip", "gone"].map(String::from).to_vec();
        let all = branches::list(&repo, &facts, Need::Action, Some(&picked)).await.unwrap();
        let (safe, kept) = tidy_plan(&all, picked);
        assert_eq!(safe.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["a"], "only a safe branch reaches the deletion");
        let kept: Vec<(&str, &str)> = kept.iter().map(|k| (k.branch.as_str(), k.why.as_str())).collect();
        assert_eq!(kept, [("b", "1 unpushed commit"), ("wip", "the agent “Fixer” works on it"), ("gone", "no such branch any more")]);
        for x in safe {
            branches::delete(&repo, x, false).await.unwrap();
        }
        let left = branches::list(&repo, &facts, Need::Action, None).await.unwrap();
        assert!(!left.iter().any(|x| x.name == "a") && left.iter().any(|x| x.name == "b"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
