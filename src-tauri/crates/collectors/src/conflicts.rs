//! The open MRs that conflict with their target, found in their repository's local clone
//! (`git merge-tree`, which touches neither the working tree nor a branch): the forge checks again
//! only when asked, and GitLab says nothing of an MR to rebase until its rebase fails (the merge
//! queue's). Every 2 minutes, the MRs' branches fetched first; each pair of commits checked once.
//! What it finds goes to `Snapshot::local_conflicts`, and from there to each MR's `conflict_files`.

use std::{collections::HashMap, path::Path, time::Duration};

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
            if mine.is_empty() || !prism_base::git::has_origin(r.dir()).await {
                continue;
            }
            fetch(r.dir(), &mine).await;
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

/// The MRs' source and target branches, all at once; one at a time if that fails (a branch
/// deleted since the forge's read).
async fn fetch(dir: &Path, mrs: &[&MergeRequest]) {
    let mut branches: Vec<&str> = mrs.iter().flat_map(|m| [m.source_branch.as_str(), m.target_branch.as_str()]).collect();
    branches.sort_unstable();
    branches.dedup();
    let spec = |b: &str| format!("+refs/heads/{b}:refs/remotes/origin/{b}");
    let mut args = vec!["fetch".to_string(), "--quiet".into(), "--no-tags".into(), "origin".into()];
    args.extend(branches.iter().map(|b| spec(b)));
    if git(dir, &args.iter().map(String::as_str).collect::<Vec<_>>()).await.is_ok() {
        return;
    }
    for b in branches {
        if let Err(e) = git(dir, &["fetch", "--quiet", "--no-tags", "origin", &spec(b)]).await {
            tracing::debug!("conflicts: fetch {b} in {}: {e:#}", dir.display());
        }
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
        let _ = std::fs::remove_dir_all(dir);
    }
}
