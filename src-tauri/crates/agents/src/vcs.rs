//! An agent's folder under git, without the agent (its Git bar, on a phone above all): where it
//! stands, its changes committed, its branch pushed, brought up to date with its base. Never a
//! commit or a push on a protected branch; never a hook (a program the branch or the agent may
//! have written, `chain::open_mr` says why).

use std::path::Path;

use anyhow::{bail, Result};
use prism_base::{i18n::tr, tr};
use serde::Serialize;

use prism_core::conventions::Conventions;

use crate::state::Snapshot;

/// Where the folder stands.
#[derive(Debug, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct GitState {
    /// Its branch; absent on a detached HEAD.
    pub branch: Option<String>,
    /// `main`, a release branch: nothing committed nor pushed from here.
    pub protected: bool,
    /// Files changed, staged or not, untracked included.
    pub changes: u32,
    /// What it is brought up to date with (`origin/develop`), and how far from it.
    pub base: String,
    pub ahead: u32,
    pub behind: u32,
    /// Its branch on origin, if pushed; the commits not pushed yet, and those of origin not here.
    pub upstream: Option<String>,
    pub unpushed: u32,
    pub unpulled: u32,
}

/// `git` without hooks, its output trimmed: every git this module and `branches` run.
pub(crate) async fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let mut all = vec!["-c", "core.hooksPath=/dev/null"];
    all.extend_from_slice(args);
    Ok(crate::git::run(dir, &all).await?.trim().to_string())
}

pub fn protected(branch: &str, c: &Conventions) -> bool {
    branch == c.main_branch || (!c.release_prefix.is_empty() && branch.starts_with(&c.release_prefix))
}

/// The branch it is brought up to date with: its worktree's base, otherwise the main branch.
fn base_of(dir: &Path, snap: &Snapshot) -> String {
    let path = dir.display().to_string();
    let base = snap.worktrees.iter().find(|w| w.path == path && !w.is_main).map(|w| w.base.clone()).filter(|b| !b.is_empty());
    let base = base.unwrap_or_else(|| snap.conventions.main_branch.clone());
    if base.starts_with("origin/") { base } else { format!("origin/{base}") }
}

/// The two counts git printed (`rev-list --left-right --count`, `%(ahead-behind:…)`; the first
/// alone of `ahead 2`), 0 where unreadable.
pub(crate) fn counts(text: &str) -> (u32, u32) {
    let mut n = text.split_whitespace().map(|x| x.parse().unwrap_or(0));
    (n.next().unwrap_or(0), n.next().unwrap_or(0))
}

pub async fn state(dir: &Path, snap: &Snapshot) -> Result<GitState> {
    let branch = Some(git(dir, &["branch", "--show-current"]).await?).filter(|b| !b.is_empty());
    let changes = git(dir, &["status", "--porcelain"]).await?.lines().count() as u32;
    let base = base_of(dir, snap);
    let (behind, ahead) = git(dir, &["rev-list", "--left-right", "--count", &format!("{base}...HEAD")]).await.map(|t| counts(&t)).unwrap_or_default();
    let upstream = git(dir, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).await.ok().filter(|u| !u.is_empty());
    let (unpulled, unpushed) = match &upstream {
        Some(_) => git(dir, &["rev-list", "--left-right", "--count", "@{u}...HEAD"]).await.map(|t| counts(&t)).unwrap_or_default(),
        None => (0, ahead),
    };
    let protected = branch.as_deref().is_some_and(|b| protected(b, &snap.conventions));
    Ok(GitState { branch, protected, changes, base, ahead, behind, upstream, unpushed, unpulled })
}

/// A branch something is committed or pushed on: its own, not a protected one.
async fn own_branch(dir: &Path, c: &Conventions, what: &str) -> Result<String> {
    let branch = git(dir, &["branch", "--show-current"]).await?;
    if branch.is_empty() {
        bail!(tr!("the folder is on no branch: nothing is {what} from a detached HEAD", what = what));
    }
    if protected(&branch, c) {
        bail!(tr!("{branch} is a protected branch: nothing is {what} on it from here", branch = branch, what = what));
    }
    Ok(branch)
}

/// Every change committed (`git add -A`), as `message`; the commit's short hash.
pub async fn commit(dir: &Path, message: &str, snap: &Snapshot) -> Result<String> {
    let message = message.trim();
    if message.is_empty() {
        bail!(tr("a commit needs a message"));
    }
    own_branch(dir, &snap.conventions, tr("committed")).await?;
    if git(dir, &["status", "--porcelain"]).await?.is_empty() {
        bail!(tr("nothing to commit"));
    }
    git(dir, &["add", "-A"]).await?;
    git(dir, &["commit", "--no-verify", "-q", "-m", message]).await?;
    git(dir, &["rev-parse", "--short", "HEAD"]).await
}

/// Its branch pushed to origin (tracked from then on); `force`: over a branch rewritten here (a
/// rebase), as long as origin has nothing this folder has not seen.
pub async fn push(dir: &Path, force: bool, snap: &Snapshot) -> Result<()> {
    let branch = own_branch(dir, &snap.conventions, tr("pushed")).await?;
    let mut args = vec!["push", "--no-verify", "-u", "origin", branch.as_str()];
    if force {
        args.insert(1, "--force-with-lease");
    }
    match git(dir, &args).await {
        Ok(_) => Ok(()),
        Err(e) if !force && format!("{e:#}").contains("rejected") => bail!("origin's {branch} has commits this folder lacks (after a rebase: Force push)"),
        Err(e) => Err(e),
    }
}

/// Brought up to date with its base: rebased onto it (its own branch), or fast-forwarded (a
/// protected branch: the main checkout). Only with nothing uncommitted; a conflict leaves it as it
/// was, for the agent to resolve.
pub async fn sync(dir: &Path, snap: &Snapshot) -> Result<String> {
    if !git(dir, &["status", "--porcelain"]).await?.is_empty() {
        bail!(tr("uncommitted changes: commit them first"));
    }
    let branch = git(dir, &["branch", "--show-current"]).await?;
    if branch.is_empty() {
        bail!(tr("the folder is on no branch"));
    }
    if protected(&branch, &snap.conventions) {
        git(dir, &["pull", "--ff-only", "-q"]).await?;
        return Ok(tr!("{branch} up to date with origin", branch = branch));
    }
    let base = base_of(dir, snap);
    let remote_branch = base.trim_start_matches("origin/");
    git(dir, &["fetch", "-q", "origin", remote_branch]).await?;
    if let Err(e) = git(dir, &["rebase", "-q", &base]).await {
        let _ = git(dir, &["rebase", "--abort"]).await;
        bail!(tr!("conflicts with {base}, left as it was: ask the agent to rebase ({err})", base = base, err = format!("{e:#}")));
    }
    Ok(tr!("{branch} rebased onto {base}", branch = branch, base = base))
}

/// A branch a folder can be switched to (Worktrees).
#[derive(Debug, Serialize, PartialEq)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct BranchChoice {
    pub name: String,
    /// Only on origin: switching to it makes the local branch, tracking it.
    pub remote: bool,
    /// The folder is on it now.
    pub current: bool,
    /// Another worktree is on it (git switches no two folders to one branch): its path.
    pub elsewhere: Option<String>,
}

/// The branches `dir` can be switched to, origin read again first (a failed fetch lists what is
/// known): the local ones, most recent first, then origin's that have no local branch.
pub async fn branches(dir: &Path) -> Result<Vec<BranchChoice>> {
    if let Err(e) = git(dir, &["fetch", "-q", "--prune", "origin"]).await {
        tracing::debug!("vcs: fetch before listing the branches: {e:#}");
    }
    let here = git(dir, &["rev-parse", "--show-toplevel"]).await?;
    let mut out: Vec<BranchChoice> = crate::branches::refs(dir, None, None)
        .await?
        .into_iter()
        .map(|r| {
            let current = r.worktree == here;
            BranchChoice { elsewhere: Some(r.worktree).filter(|p| !p.is_empty() && !current), name: r.name, remote: false, current }
        })
        .collect();
    let remote: Vec<String> = git(dir, &["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)", "refs/remotes/origin"])
        .await?
        .lines()
        .filter_map(|l| l.strip_prefix("origin/"))
        .filter(|n| *n != "HEAD" && !n.is_empty() && !out.iter().any(|b| b.name == *n))
        .map(String::from)
        .collect();
    out.extend(remote.into_iter().map(|name| BranchChoice { name, remote: true, current: false, elsewhere: None }));
    Ok(out)
}

/// Its branch brought up to date with its upstream, fast-forward only (nothing rebased nor merged).
pub async fn pull(dir: &Path) -> Result<String> {
    let branch = git(dir, &["branch", "--show-current"]).await?;
    if branch.is_empty() {
        bail!(tr("the folder is on no branch"));
    }
    if git(dir, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).await.is_err() {
        bail!(tr!("{branch} tracks no branch of origin: nothing to pull", branch = branch));
    }
    let before = git(dir, &["rev-parse", "HEAD"]).await?;
    if let Err(e) = git(dir, &["pull", "--ff-only", "--no-rebase", "-q"]).await {
        // Read from the repository, not from git's words (in the user's language): its upstream
        // (fetched by the pull) no longer holds it, or its changes are in the way.
        if git(dir, &["merge-base", "--is-ancestor", "HEAD", "@{u}"]).await.is_err() {
            bail!(tr!("{branch} and its upstream have diverged: nothing pulled (rebase it, or ask an agent)", branch = branch));
        }
        if !git(dir, &["status", "--porcelain", "--untracked-files=no"]).await?.is_empty() {
            bail!(tr("uncommitted changes: commit or stash them first"));
        }
        return Err(e);
    }
    let pulled: u32 = git(dir, &["rev-list", "--count", &format!("{before}..HEAD")]).await?.parse().unwrap_or(0);
    Ok(match pulled {
        0 => tr!("{branch} already up to date", branch = branch),
        1 => tr!("{branch}: 1 commit pulled", branch = branch),
        n => tr!("{branch}: {n} commits pulled", branch = branch, n = n),
    })
}

/// The branch the folder `dir` is on (`None`: detached).
pub async fn current_branch(dir: &Path) -> Result<Option<String>> {
    let branch = git(dir, &["branch", "--show-current"]).await?;
    Ok(Some(branch).filter(|b| !b.is_empty()))
}

/// `branch`, a name `switch` takes: not empty, no option, no space.
pub fn branch_ok(branch: &str) -> Result<()> {
    if branch.is_empty() || branch.starts_with('-') || branch.contains(char::is_whitespace) {
        bail!(tr!("not a branch: {branch}", branch = branch));
    }
    Ok(())
}

/// Whether `branch` exists in the repository at `repo`, read from its files (no git process: asked
/// at each read of a list of agents, every agent whose worktree is gone): a loose ref or a packed one.
pub fn has_branch(repo: &Path, branch: &str) -> bool {
    if branch_ok(branch).is_err() || branch.split('/').any(|part| part.is_empty() || part == "..") {
        return false;
    }
    let Some(git) = common_dir(repo) else { return false };
    // Local, or only on origin: a worktree is made on either (`worktree::create`).
    let names = [format!("refs/heads/{branch}"), format!("refs/remotes/origin/{branch}")];
    names.iter().any(|name| git.join(name).is_file()) || {
        let packed = packed_refs(&git.join("packed-refs"));
        names.iter().any(|name| packed.contains(name))
    }
}

/// The refs a `packed-refs` file names: read again only when its modification time or its size
/// changed (git rewrites it whole), kept by its path meanwhile.
fn packed_refs(path: &Path) -> std::sync::Arc<std::collections::HashSet<String>> {
    type Read = (Option<std::time::SystemTime>, u64, std::sync::Arc<std::collections::HashSet<String>>);
    static READ: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, Read>>> = std::sync::LazyLock::new(Default::default);
    let Ok(meta) = std::fs::metadata(path) else { return Default::default() };
    let (modified, len) = (meta.modified().ok(), meta.len());
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((m, l, refs)) = read.get(path)
        && (*m, *l) == (modified, len)
    {
        return refs.clone();
    }
    // `<hash> <ref>` lines; `# …` its header, `^<hash>` a tag's commit.
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let refs: std::sync::Arc<std::collections::HashSet<String>> = std::sync::Arc::new(text.lines().filter(|l| !l.starts_with(['#', '^'])).filter_map(|l| l.split_once(' ').map(|(_, r)| r.trim().to_string())).collect());
    read.insert(path.to_path_buf(), (modified, len, refs.clone()));
    refs
}

/// The repository a worktree (or a clone) at `dir` belongs to: the folder of its main `.git`.
pub fn repo_root(dir: &Path) -> Option<std::path::PathBuf> {
    let git = common_dir(dir)?.canonicalize().ok()?;
    (git.file_name()? == ".git").then(|| git.parent().map(Path::to_path_buf)).flatten()
}

/// The repository's git folder its branches are in: `.git`, or the main one's of a worktree.
fn common_dir(repo: &Path) -> Option<std::path::PathBuf> {
    let dot = repo.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let link = std::fs::read_to_string(&dot).ok()?;
    let gitdir = repo.join(link.trim().strip_prefix("gitdir:")?.trim());
    let common = std::fs::read_to_string(gitdir.join("commondir")).map(|c| gitdir.join(c.trim())).unwrap_or(gitdir);
    Some(common)
}

/// The folder switched to `branch`, a local one or origin's (then made local, tracking it). Only
/// with nothing uncommitted: changes carried to another branch are a surprise.
pub async fn switch(dir: &Path, branch: &str) -> Result<String> {
    let branch = branch.trim();
    branch_ok(branch)?;
    if !git(dir, &["status", "--porcelain"]).await?.is_empty() {
        bail!(tr("uncommitted changes: commit or stash them first"));
    }
    git(dir, &["switch", "-q", branch]).await?;
    Ok(tr!("on {branch}", branch = branch))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn sh(dir: &Path, args: &[&str]) {
        crate::git::run(dir, args).await.unwrap();
    }

    /// A clone of a fresh origin, on `feature` from `main`.
    async fn repo(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("prism-vcs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (origin, work) = (root.join("origin.git"), root.join("work"));
        std::fs::create_dir_all(&origin).unwrap();
        sh(&origin, &["init", "-q", "--bare", "-b", "main"]).await;
        sh(&root, &["clone", "-q", origin.to_str().unwrap(), "work"]).await;
        for (k, v) in [("user.email", "t@example.com"), ("user.name", "T")] {
            sh(&work, &["config", k, v]).await;
        }
        std::fs::write(work.join("a.txt"), "one\n").unwrap();
        sh(&work, &["checkout", "-q", "-b", "main"]).await;
        sh(&work, &["add", "-A"]).await;
        sh(&work, &["commit", "-q", "-m", "first"]).await;
        sh(&work, &["push", "-q", "origin", "main"]).await;
        sh(&work, &["checkout", "-q", "-b", "feature"]).await;
        (root, work)
    }

    /// A packed branch is read from `packed-refs`, read again once the file changed; a loose one
    /// from its own file.
    #[test]
    fn packed_branches_are_read_again_when_their_file_changes() {
        let root = std::env::temp_dir().join(format!("prism-vcs-packed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".git/refs/heads")).unwrap();
        let (packed, hash) = (root.join(".git/packed-refs"), "0123456789abcdef0123456789abcdef01234567");
        std::fs::write(&packed, format!("# pack-refs with: peeled fully-peeled sorted\n{hash} refs/heads/feat/x\n^{hash}\n{hash} refs/remotes/origin/only-there\n")).unwrap();
        assert!(has_branch(&root, "feat/x") && has_branch(&root, "only-there") && !has_branch(&root, "other"));
        std::fs::write(&packed, format!("{hash} refs/heads/other\n")).unwrap();
        assert!(!has_branch(&root, "feat/x") && has_branch(&root, "other"), "read again");
        std::fs::write(root.join(".git/refs/heads/loose"), format!("{hash}\n")).unwrap();
        assert!(has_branch(&root, "loose") && !has_branch(&root, "../loose"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn commits_pushes_and_rebases_its_own_branch_only() {
        let (root, work) = repo("flow").await;
        let mut snap = Snapshot::default();
        snap.conventions.main_branch = "main".into();
        // A hook the branch put there never runs.
        std::fs::write(work.join(".git/hooks/pre-commit"), "#!/bin/sh\ntouch hooked\nexit 1\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(work.join(".git/hooks/pre-commit"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

        assert!(commit(&work, " ", &snap).await.is_err(), "a message");
        assert!(commit(&work, "nothing", &snap).await.unwrap_err().to_string().contains("nothing to commit"));
        std::fs::write(work.join("b.txt"), "two\n").unwrap();
        let s = state(&work, &snap).await.unwrap();
        assert_eq!((s.branch.as_deref(), s.changes, s.protected, s.upstream.is_none()), (Some("feature"), 1, false, true));
        commit(&work, "Add b", &snap).await.unwrap();
        assert!(!work.join("hooked").exists());
        push(&work, false, &snap).await.unwrap();
        let s = state(&work, &snap).await.unwrap();
        assert_eq!((s.changes, s.ahead, s.unpushed, s.upstream.as_deref()), (0, 1, 0, Some("origin/feature")));

        // main moves on: the branch is behind, then rebased onto it; its push needs the force.
        sh(&work, &["checkout", "-q", "main"]).await;
        assert!(commit(&work, "on main", &snap).await.unwrap_err().to_string().contains("protected"));
        std::fs::write(work.join("c.txt"), "three\n").unwrap();
        sh(&work, &["add", "-A"]).await;
        sh(&work, &["commit", "-q", "--no-verify", "-m", "on main"]).await;
        assert!(push(&work, false, &snap).await.unwrap_err().to_string().contains("protected"));
        sh(&work, &["push", "-q", "origin", "main"]).await;
        sh(&work, &["checkout", "-q", "feature"]).await;
        sh(&work, &["fetch", "-q"]).await;
        assert_eq!(state(&work, &snap).await.unwrap().behind, 1);
        std::fs::write(work.join("d.txt"), "dirty\n").unwrap();
        assert!(sync(&work, &snap).await.unwrap_err().to_string().contains("uncommitted"));
        std::fs::remove_file(work.join("d.txt")).unwrap();
        sync(&work, &snap).await.unwrap();
        let s = state(&work, &snap).await.unwrap();
        assert_eq!((s.behind, s.ahead), (0, 1));
        assert!(push(&work, false, &snap).await.unwrap_err().to_string().contains("Force push"));
        push(&work, true, &snap).await.unwrap();

        // A conflict leaves it as it was.
        sh(&work, &["checkout", "-q", "main"]).await;
        std::fs::write(work.join("b.txt"), "main's\n").unwrap();
        sh(&work, &["add", "-A"]).await;
        sh(&work, &["commit", "-q", "--no-verify", "-m", "b on main"]).await;
        sh(&work, &["push", "-q", "origin", "main"]).await;
        sh(&work, &["checkout", "-q", "feature"]).await;
        let head = crate::git::run(&work, &["rev-parse", "HEAD"]).await.unwrap();
        assert!(sync(&work, &snap).await.unwrap_err().to_string().contains("conflicts"));
        assert_eq!(crate::git::run(&work, &["rev-parse", "HEAD"]).await.unwrap(), head);
        assert_eq!(state(&work, &snap).await.unwrap().changes, 0);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn lists_branches_pulls_and_switches() {
        let (root, work) = repo("switch").await;
        // origin gets a branch this clone has not, and main moves on there (from a second clone).
        let other = root.join("other");
        sh(&root, &["clone", "-q", root.join("origin.git").to_str().unwrap(), "other"]).await;
        for (k, v) in [("user.email", "t@example.com"), ("user.name", "T")] {
            sh(&other, &["config", k, v]).await;
        }
        sh(&other, &["checkout", "-q", "-b", "fix"]).await;
        sh(&other, &["push", "-q", "origin", "fix"]).await;
        sh(&other, &["checkout", "-q", "main"]).await;
        std::fs::write(other.join("e.txt"), "e\n").unwrap();
        sh(&other, &["add", "-A"]).await;
        sh(&other, &["commit", "-q", "-m", "e"]).await;
        sh(&other, &["push", "-q", "origin", "main"]).await;

        let list = branches(&work).await.unwrap();
        let get = |n: &str| list.iter().find(|b| b.name == n).unwrap_or_else(|| panic!("{n} in {list:?}"));
        assert!(get("feature").current && !get("feature").remote);
        assert!(!get("main").current && !get("main").remote);
        assert!(get("fix").remote);

        // feature tracks nothing: no pull; a change keeps it where it is.
        assert!(pull(&work).await.unwrap_err().to_string().contains("tracks no branch"));
        std::fs::write(work.join("d.txt"), "dirty\n").unwrap();
        assert!(switch(&work, "main").await.unwrap_err().to_string().contains("uncommitted"));
        std::fs::remove_file(work.join("d.txt")).unwrap();
        assert!(switch(&work, "--orphan").await.is_err());

        switch(&work, "main").await.unwrap();
        assert_eq!(pull(&work).await.unwrap(), "main: 1 commit pulled");
        assert!(work.join("e.txt").exists());
        assert_eq!(pull(&work).await.unwrap(), "main already up to date");
        // A change in the way of origin's: said so, in a French git too (read from the repository).
        std::fs::write(other.join("e.txt"), "e2\n").unwrap();
        sh(&other, &["commit", "-q", "-am", "e2"]).await;
        sh(&other, &["push", "-q", "origin", "main"]).await;
        std::fs::write(work.join("e.txt"), "mine\n").unwrap();
        assert!(pull(&work).await.unwrap_err().to_string().contains("uncommitted"));
        sh(&work, &["checkout", "-q", "--", "e.txt"]).await;
        // Both moved on: diverged, nothing pulled.
        std::fs::write(work.join("f.txt"), "f\n").unwrap();
        sh(&work, &["add", "-A"]).await;
        sh(&work, &["-c", "user.email=t@example.com", "-c", "user.name=T", "commit", "-q", "-m", "f"]).await;
        assert!(pull(&work).await.unwrap_err().to_string().contains("diverged"));
        sh(&work, &["reset", "-q", "--hard", "origin/main"]).await;
        // origin's branch becomes a local one, tracking it.
        switch(&work, "fix").await.unwrap();
        assert_eq!(crate::git::run(&work, &["rev-parse", "--abbrev-ref", "@{u}"]).await.unwrap().trim(), "origin/fix");
        let _ = std::fs::remove_dir_all(root);
    }
}
