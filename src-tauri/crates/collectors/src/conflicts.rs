//! The open MRs that conflict with their target, found in their repository's local clone
//! (`git merge-tree`, which touches neither the working tree nor a branch): the forge checks again
//! only when asked, and GitLab says nothing of an MR to rebase until its rebase fails (the merge
//! queue's). Every 2 minutes, the MRs' branches fetched first; each pair of commits checked once.
//! What it finds goes to `Snapshot::local_conflicts`, and from there to each MR's `conflict_files`.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};

use crate::{
    config::RepoConfig,
    git::{run as git, run_code},
    state::{Hub, LocalConflict, MergeRequest, MrState},
};

const POLL: Duration = Duration::from_secs(120);
/// Before the forge's first read, no MR yet: looked again shortly.
const FIRST: Duration = Duration::from_secs(15);

pub async fn run(repos: Vec<RepoConfig>, hub: Hub) {
    // (source commit, target commit) → the files in conflict (empty: none).
    let mut checked: HashMap<(String, String), Vec<String>> = HashMap::new();
    // Per repository, the branches origin no longer has (deleted, a fork's): left out of its fetch.
    let mut missing: HashMap<String, HashSet<String>> = HashMap::new();
    let (mut seen_mrs, mut first) = (false, true);
    loop {
        if !first {
            hub.pause(if seen_mrs { POLL } else { FIRST }).await;
        }
        first = false;
        let mrs: Vec<MergeRequest> = hub.subscribe().borrow().merge_requests.iter().filter(|m| m.state == MrState::Opened).cloned().collect();
        seen_mrs |= !mrs.is_empty();
        let mut found = Vec::new();
        let mut used = HashMap::new();
        for r in &repos {
            let mine: Vec<&MergeRequest> = mrs.iter().filter(|m| m.repo.as_deref() == (!r.primary).then_some(r.name.as_str())).collect();
            if mine.is_empty() || !origin_is(r.dir(), r.project.as_deref()).await {
                continue;
            }
            fetch(r.dir(), &mine, missing.entry(r.name.clone()).or_default()).await;
            for m in mine {
                let (Some(source), Some(target)) = (commit(r.dir(), &m.source_branch).await, commit(r.dir(), &m.target_branch).await) else { continue };
                // Not fetched yet as the forge has it (pushed since): next time.
                if m.head_sha.as_deref().is_some_and(|h| h != source) {
                    continue;
                }
                let key = (source.clone(), target);
                let files = match checked.get(&key) {
                    Some(f) => f.clone(),
                    None => match conflicting(r.dir(), &key.1, &key.0).await {
                        Some(f) => f,
                        None => continue,
                    },
                };
                if !files.is_empty() {
                    found.push(LocalConflict { repo: m.repo.clone(), iid: m.iid, head_sha: source, files: files.clone() });
                }
                used.insert(key, files);
            }
        }
        checked = used;
        hub.update(|s| {
            let changed = s.local_conflicts != found;
            s.local_conflicts = found;
            changed
        });
    }
}

/// The clone's `origin` is the repository's forge project (`project`): otherwise (a fork, another
/// remote) its branches are not the MRs' and say nothing of their conflicts.
async fn origin_is(dir: &Path, project: Option<&str>) -> bool {
    let Some(project) = project.map(|p| p.trim_matches('/').to_lowercase()).filter(|p| !p.is_empty()) else { return false };
    let Ok(url) = git(dir, &["remote", "get-url", "origin"]).await else { return false };
    names_project(&url, &project)
}

/// `url` (https or ssh, `.git` or not) is that of `project` (`group/app`, lower case).
fn names_project(url: &str, project: &str) -> bool {
    let url = url.trim().trim_end_matches('/').to_lowercase();
    let url = url.strip_suffix(".git").unwrap_or(&url);
    url.strip_suffix(project).is_some_and(|head| head.ends_with('/') || head.ends_with(':'))
}

/// Git options of every fetch here: no FETCH_HEAD written, which a `git pull` of the user's reads.
const FETCH: [&str; 5] = ["fetch", "--quiet", "--no-tags", "--no-write-fetch-head", "origin"];

/// The MRs' source and target branches, all at once, but those `missing` names; one at a time
/// if that fails, a branch then failing alone (while others came) added to `missing`. A lock
/// taken by another fetch, the network down: the next round tries again.
async fn fetch(dir: &Path, mrs: &[&MergeRequest], missing: &mut HashSet<String>) {
    let mut branches: Vec<&str> = mrs.iter().flat_map(|m| [m.source_branch.as_str(), m.target_branch.as_str()]).collect();
    branches.sort_unstable();
    branches.dedup();
    // A branch no MR names any more is forgotten: if it comes back, it is fetched again.
    missing.retain(|b| branches.contains(&b.as_str()));
    branches.retain(|b| !missing.contains(*b));
    if branches.is_empty() {
        return;
    }
    let spec = |b: &str| format!("+refs/heads/{b}:refs/remotes/origin/{b}");
    let mut args: Vec<String> = FETCH.iter().map(|a| a.to_string()).collect();
    args.extend(branches.iter().map(|b| spec(b)));
    if git(dir, &args.iter().map(String::as_str).collect::<Vec<_>>()).await.is_ok() {
        return;
    }
    let mut failed = Vec::new();
    for b in &branches {
        let spec = spec(b);
        if let Err(e) = git(dir, &[&FETCH[..], &[spec.as_str()]].concat()).await {
            tracing::debug!("conflicts: fetch {b} in {}: {e:#}", dir.display());
            failed.push(b.to_string());
        }
    }
    if failed.len() < branches.len() {
        missing.extend(failed);
    }
}

/// The commit `origin/<branch>` points at, if the clone has it.
async fn commit(dir: &Path, branch: &str) -> Option<String> {
    git(dir, &["rev-parse", "--verify", "--quiet", &format!("refs/remotes/origin/{branch}^{{commit}}")]).await.ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The files `source` conflicts on when merged into `target` (empty: none); `None` when git could
/// not say (older than 2.38, a commit missing).
async fn conflicting(dir: &Path, target: &str, source: &str) -> Option<Vec<String>> {
    match run_code(dir, &["merge-tree", "--write-tree", "--name-only", "--no-messages", target, source]).await {
        Ok((Some(0), _)) => Some(Vec::new()),
        // The tree first, then the files in conflict, one per line, until an empty one.
        Ok((Some(1), out)) => {
            let mut files: Vec<String> = out.lines().skip(1).take_while(|l| !l.is_empty()).map(str::to_string).collect();
            files.dedup();
            Some(files)
        }
        Ok((code, _)) => {
            tracing::debug!("conflicts: git merge-tree in {}: exit {code:?}", dir.display());
            None
        }
        Err(e) => {
            tracing::debug!("conflicts: git merge-tree in {}: {e:#}", dir.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args).env("GIT_AUTHOR_NAME", "Ada").env("GIT_AUTHOR_EMAIL", "a@x").env("GIT_COMMITTER_NAME", "Ada").env("GIT_COMMITTER_EMAIL", "a@x").output().unwrap();
        assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
    }

    fn write(dir: &Path, file: &str, text: &str) {
        std::fs::write(dir.join(file), text).unwrap();
        sh(dir, &["add", file]);
        sh(dir, &["commit", "-q", "-m", file]);
    }

    /// A branch that changed the line its target changed too conflicts, on that file only; one
    /// that changed another file does not.
    #[tokio::test]
    async fn finds_the_files_in_conflict() {
        let dir = std::env::temp_dir().join(format!("prism-conflicts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        sh(&dir, &["init", "-q", "-b", "main"]);
        write(&dir, "a.txt", "one\n");
        write(&dir, "b.txt", "two\n");
        sh(&dir, &["checkout", "-q", "-b", "feat/clash"]);
        write(&dir, "a.txt", "mine\n");
        sh(&dir, &["checkout", "-q", "main"]);
        sh(&dir, &["checkout", "-q", "-b", "feat/calm"]);
        write(&dir, "c.txt", "new\n");
        sh(&dir, &["checkout", "-q", "main"]);
        write(&dir, "a.txt", "theirs\n");
        for b in ["main", "feat/clash", "feat/calm"] {
            sh(&dir, &["update-ref", &format!("refs/remotes/origin/{b}"), &format!("refs/heads/{b}")]);
        }
        let main = commit(&dir, "main").await.unwrap();
        assert_eq!(conflicting(&dir, &main, &commit(&dir, "feat/clash").await.unwrap()).await, Some(vec!["a.txt".to_string()]));
        assert_eq!(conflicting(&dir, &main, &commit(&dir, "feat/calm").await.unwrap()).await, Some(vec![]));
        assert_eq!(commit(&dir, "feat/gone").await, None);
        // A clone of the repository's project, whatever the way: others are not.
        sh(&dir, &["remote", "add", "origin", "git@git.acme.io:Shop/App.git"]);
        assert!(origin_is(&dir, Some("shop/app")).await);
        assert!(!origin_is(&dir, Some("shop/other-app")).await && !origin_is(&dir, None).await);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_origin_names_its_project() {
        assert!(names_project("https://gitlab.com/shop/app.git", "shop/app"));
        assert!(names_project("https://github.com/Shop/App/", "shop/app"));
        assert!(names_project("git@gitlab.com:shop/app.git", "shop/app"));
        assert!(!names_project("https://gitlab.com/me/shop/app2.git", "shop/app"));
        assert!(!names_project("https://gitlab.com/myshop/app.git", "shop/app"));
    }

    /// A branch origin no longer has is left out of the next fetches; the others come.
    #[tokio::test]
    async fn a_missing_branch_is_left_out() {
        let base = std::env::temp_dir().join(format!("prism-conflicts-fetch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (up, clone) = (base.join("up"), base.join("clone"));
        std::fs::create_dir_all(&up).unwrap();
        sh(&up, &["init", "-q", "-b", "main"]);
        write(&up, "a.txt", "one\n");
        let ok = std::process::Command::new("git").arg("clone").arg("-q").arg(&up).arg(&clone).output().unwrap();
        assert!(ok.status.success());
        let mr = MergeRequest { source_branch: "feat/gone".into(), target_branch: "main".into(), ..Default::default() };
        let mut missing = HashSet::new();
        fetch(&clone, &[&mr], &mut missing).await;
        assert_eq!(missing, HashSet::from(["feat/gone".to_string()]));
        assert!(commit(&clone, "main").await.is_some());
        let _ = std::fs::remove_dir_all(base);
    }
}
