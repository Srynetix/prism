//! An agent's folder: its files, diff, previews, scratchpad pages, attachments, and git (commit, push, sync, MR).

use super::*;

/// `place` to read, `listed` among the agent's folders and `known` to Prism.
fn readable_place(place: &str, listed: bool, known: impl Fn(&std::path::Path) -> bool) -> Result<PathBuf> {
    ensure!(listed, tr!("{path} is not one of this agent's folders any more", path = place));
    let dir = PathBuf::from(place);
    ensure!(known(&dir), tr!("{path} is not a repository Prism knows: add it to read it here", path = place));
    Ok(dir)
}

impl Agents {
    /// The folder the agent works in: its worktree, otherwise its launch folder. Its worktree
    /// removed under it, an error saying so: its files, shells and diff are not the repository's.
    pub fn dir(&self, id: &str) -> Result<PathBuf> {
        let (record, worktree, lost) = self.folder(id)?;
        if let (None, Some(lost)) = (&worktree, lost) {
            bail!(tr!("its worktree {path} was removed", path = lost.display()));
        }
        Ok(worktree.unwrap_or(record.cwd))
    }

    /// The folder its side panel reads: `place`, one of the agent's (`Agent::places`) or a clone or
    /// worktree Prism follows, or its own. Any other folder is refused, and one Prism does not know
    /// (`git::known`): the agent chose it.
    pub fn dir_at(&self, id: &str, place: Option<&str>) -> Result<PathBuf> {
        let Some(place) = place else { return self.dir(id) };
        let snap = self.inner.hub.subscribe();
        let listed = {
            let s = snap.borrow();
            s.agents.iter().find(|a| a.id == id).is_some_and(|a| a.places.iter().any(|p| p.path == place) || s.repos.iter().any(|r| r.path == place) || s.worktrees.iter().any(|w| !w.prunable && w.path == place))
        };
        readable_place(place, listed, prism_base::git::known)
    }

    /// Where a process of the agent can run: `dir`, else its launch folder (its worktree removed).
    /// Its launch folder being that worktree (a CLI Prism makes the worktree for), its repository.
    pub(crate) fn run_dir(&self, id: &str) -> Result<PathBuf> {
        let (record, worktree, _) = self.folder(id)?;
        if let Some(w) = worktree {
            return Ok(w);
        }
        if record.cwd.is_dir() {
            return Ok(record.cwd);
        }
        self.repo_of(&record).filter(|r| r.is_dir()).with_context(|| tr!("its folder is gone: {dir}", dir = record.cwd.display()))
    }

    /// The folder its conversation names files under: its worktree, even removed.
    pub(crate) fn worked_in(&self, id: &str) -> Result<PathBuf> {
        let (record, worktree, lost) = self.folder(id)?;
        Ok(worktree.or(lost).unwrap_or(record.cwd))
    }

    /// Its record, its worktree if it exists, the one removed under it otherwise (`lost_worktree`).
    pub(crate) fn folder(&self, id: &str) -> Result<(Record, Option<PathBuf>, Option<PathBuf>)> {
        let record = self.record(id)?;
        let folds = self.inner.folds.lock().unwrap();
        let fold = folds.get(id).cloned().unwrap_or_default();
        drop(folds);
        let worktree = effective_worktree(&record, &fold);
        let lost = worktree.is_none().then(|| lost_worktree(&record, &fold)).flatten();
        Ok((record, worktree, lost))
    }

    /// The files of the agent's folder the Web view can show (`ignored`: those `.gitignore` leaves out too).
    pub async fn pages(&self, id: &str, ignored: bool) -> Result<Vec<files::Page>> {
        let dir = self.dir(id)?;
        let mut pages = files::pages(&dir, ignored).await?;
        // The pages imported (Import…), under their own address, first.
        let imported = tokio::task::spawn_blocking(move || crate::web_import::pages(&dir)).await?;
        pages.splice(0..0, imported.into_iter().map(|path| files::Page { path, ignored: false }));
        Ok(pages)
    }

    /// A page imported into its Web view (`url`, a file's link; `page`, the page it belongs to):
    /// downloaded into its folder, its address returned (`@imported/<name>`).
    pub async fn web_import(&self, id: &str, url: &str, page: Option<&str>) -> Result<String> {
        crate::web_import::import(&self.dir(id)?, &self.web_ledger(), url, page).await
    }

    /// Prism's own record of the pages imported from a Notion block (`web_import`): out of the
    /// agents' folders, which they and their repositories write.
    fn web_ledger(&self) -> std::path::PathBuf {
        self.inner.work.join("web-imports.json")
    }

    /// An imported page put back on the Notion HTML block it came from.
    pub async fn web_publish(&self, id: &str, path: &str) -> Result<()> {
        let rel = path.strip_prefix(crate::web_import::IMPORTED).and_then(|r| r.strip_prefix('/')).context("not an imported page")?;
        crate::web_import::publish(&self.dir(id)?, &self.web_ledger(), rel).await
    }

    /// An imported page of its Web view removed (`@imported/<name>`).
    pub fn web_remove(&self, id: &str, path: &str) -> Result<()> {
        let rel = path.strip_prefix(crate::web_import::IMPORTED).and_then(|r| r.strip_prefix('/')).context("not an imported page")?;
        crate::web_import::remove(&self.dir(id)?, &self.web_ledger(), rel)
    }

    /// Where a page of its Web view came from, when imported.
    pub fn web_origin(&self, id: &str, path: &str) -> Result<Option<crate::web_import::Origin>> {
        Ok(path.strip_prefix(crate::web_import::IMPORTED).and_then(|r| r.strip_prefix('/')).and_then(|rel| crate::web_import::origin(&self.dir(id).ok()?, &self.web_ledger(), rel)))
    }

    /// The files of the agent's folder, with their git state (`ignored`: those `.gitignore` leaves out too).
    pub async fn files(&self, id: &str, place: Option<&str>, ignored: bool) -> Result<files::Listing> {
        files::list(&self.dir_at(id, place)?, ignored).await
    }

    /// Files of the agent's folder written to `dest` (the computer's save dialog): one as it is,
    /// several or a folder as a zip, as it goes. The name to save it under.
    pub async fn export(&self, id: &str, place: Option<&str>, paths: Vec<String>, name: String, max: u64, dest: PathBuf) -> Result<String> {
        let dir = self.dir_at(id, place)?;
        tokio::task::spawn_blocking(move || files::export(&dir, &paths, &name, max, true, &dest, |p| std::fs::File::create(p))).await?
    }

    /// The same made ready for a phone: written to a file of Prism's own, which the remote serves
    /// once, then removes; in its data folder (the owner's only, not a shared /tmp), a new file
    /// never one there already (a link). A folder brings no hidden file (`.env`…) unless named.
    pub async fn prepare_download(&self, id: &str, place: Option<&str>, paths: Vec<String>, name: String) -> Result<files::Prepared> {
        let folder = self.dir_at(id, place)?;
        let dest = self.download_slot()?;
        let to = dest.clone();
        let name = tokio::task::spawn_blocking(move || files::export(&folder, &paths, &name, files::MAX_DOWNLOAD, false, &to, prism_base::files::create_private)).await??;
        Ok(files::Prepared { name, path: dest.display().to_string() })
    }

    /// A new file of Prism's own for a phone's download (`prepare_download`, a container's files):
    /// in its data folder (the owner's only, not a shared /tmp), never one there already (a link),
    /// which the remote serves once, then removes. Refused while too much waits to be fetched.
    pub fn download_slot(&self) -> Result<std::path::PathBuf> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = self.inner.work.join("downloads");
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir)?;
        // Those a Prism quit before serving (kept 5 minutes at most otherwise).
        for e in std::fs::read_dir(&dir)?.flatten() {
            if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() > std::time::Duration::from_secs(3600)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        // Those still waiting to be fetched: a phone asking in a loop fills no disk.
        let waiting: u64 = std::fs::read_dir(&dir)?.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
        if waiting > 2 * files::MAX_DOWNLOAD {
            bail!(tr("downloads are still waiting to be fetched: try again in a few minutes"));
        }
        Ok(dir.join(format!("{}-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), uuid::Uuid::new_v4().simple())))
    }

    /// Files of its folder's dependencies written since it was launched (`files::deps_changed`).
    pub async fn deps_changed(&self, id: &str) -> Result<Vec<String>> {
        let dir = self.dir(id)?;
        let since: std::time::SystemTime = self.inner.registry.lock().unwrap().get(id).map(|r| r.created_at).context(tr("unknown agent"))?.into();
        Ok(tokio::task::spawn_blocking(move || files::deps_changed(&dir, since)).await?)
    }

    /// The diff of the agent's folder: against `HEAD`, or (`branch`) against its worktree's base.
    pub async fn diff(&self, id: &str, place: Option<&str>, branch: bool) -> Result<files::Diff> {
        let dir = self.dir_at(id, place)?;
        let base = if branch { Some(self.base(&dir)?) } else { None };
        files::diff(&dir, base.as_deref()).await
    }

    /// Every path the agent's branch changes against its base, untracked files included, the
    /// diff's size cap aside; and a fingerprint of what `of` of them hold now.
    pub async fn changed_paths(&self, id: &str) -> Result<Vec<String>> {
        let dir = self.dir(id)?;
        let base = self.base(&dir)?;
        files::changed_paths(&dir, Some(&base)).await
    }

    pub async fn fingerprint(&self, id: &str, of: &[String]) -> Result<String> {
        files::fingerprint(&self.dir(id)?, of).await
    }

    /// An image of that diff, as a `data:` URL: its new version, or (`old`) the one it is compared to.
    pub async fn diff_image(&self, id: &str, place: Option<&str>, path: &str, branch: bool, old: bool) -> Result<String> {
        let dir = self.dir_at(id, place)?;
        let base = if branch { Some(self.base(&dir)?) } else { None };
        files::diff_image(&dir, path, base.as_deref(), old).await
    }

    /// The base branch of a folder's worktree, otherwise of the repository it is in (a folder of a main checkout).
    fn base(&self, dir: &std::path::Path) -> Result<String> {
        let snap = self.inner.hub.subscribe();
        let path = dir.display().to_string();
        let snap = snap.borrow();
        let wts = &snap.worktrees;
        let base = wts.iter().find(|w| w.path == path).or_else(|| wts.iter().filter(|w| w.is_main && dir.starts_with(&w.path)).max_by_key(|w| w.path.len()));
        // A repository without worktrees of its own here (`[[repos]]` only): its remote's default branch.
        let repo = || snap.repos.iter().find(|r| vcs::repo_root(dir).as_deref() == std::path::Path::new(&r.path).canonicalize().ok().as_deref()).map(|r| format!("origin/{}", r.base));
        base.map(|w| w.base.clone()).or_else(repo).context(tr("no base branch known for this folder"))
    }

    /// A file of the agent's diff, whole, as it is in its working tree.
    pub async fn text(&self, id: &str, place: Option<&str>, path: &str) -> Result<String> {
        files::text(&self.dir_at(id, place)?, path).await
    }

    /// A file of the agent's folder, checked to be inside it: to open it in the editor.
    pub fn file_path(&self, id: &str, place: Option<&str>, path: &str) -> Result<PathBuf> {
        files::resolve(&self.dir_at(id, place)?, path)
    }

    /// A file of the agent's folder for the Files preview.
    pub async fn preview(&self, id: &str, place: Option<&str>, path: &str) -> Result<files::Preview> {
        files::preview(&self.dir_at(id, place)?, path).await
    }

    /// The files its Chat names (`files::named`): where it works now first, then its own folder, the
    /// others it works in; one named whole, in any clone or worktree Prism follows too. Each folder
    /// is one its side panel reads (`dir_at`).
    pub async fn named(&self, id: &str, names: Vec<String>, seen: &[String]) -> Result<Vec<Option<files::Named>>> {
        let home = dirs::home_dir();
        let names: Vec<String> = names.into_iter().map(|n| match (n.strip_prefix("~/"), &home) {
            (Some(rest), Some(h)) => h.join(rest).display().to_string(),
            _ => n,
        }).collect();
        let (places, others): (Vec<(String, bool)>, Vec<String>) = {
            let snap = self.inner.hub.subscribe();
            let s = snap.borrow();
            let a = s.agents.iter().find(|a| a.id == id).context(tr("unknown agent"))?;
            let whole = names.iter().any(|n| std::path::Path::new(n).is_absolute());
            let others = s.repos.iter().map(|r| &r.path).chain(s.worktrees.iter().filter(|w| !w.prunable).map(|w| &w.path)).filter(|_| whole);
            (a.places.iter().filter(|p| p.known).map(|p| (p.path.clone(), p.active)).collect(), others.cloned().collect())
        };
        let at = |place: &String| Some(files::Folder { dir: self.dir_at(id, Some(place)).ok()?, place: Some(place.clone()) });
        let own = self.dir(id).ok();
        // Its own folder by its place too when it was launched under the top of its repository.
        let other = |p: &&(String, bool)| own.as_deref() != Some(std::path::Path::new(&p.0));
        let mut folders: Vec<files::Folder> = own.iter().map(|dir| files::Folder { place: None, dir: dir.clone() }).collect();
        folders.extend(places.iter().filter(other).filter_map(|(p, _)| at(p)));
        // Where it works now first: its own folder, unless it went elsewhere.
        if let Some((now, _)) = places.iter().find(|(p, active)| *active && !own.as_ref().is_some_and(|o| o.starts_with(p)))
            && let Some(i) = folders.iter().position(|f| f.place.as_ref() == Some(now))
        {
            folders[..=i].rotate_right(1);
        }
        let found = files::named(folders, &names, seen).await;
        // Named whole, in a folder the agent does not work in.
        let left: Vec<String> = names.iter().zip(&found).filter(|(n, f)| f.is_none() && std::path::Path::new(n).is_absolute()).map(|(n, _)| n.clone()).collect();
        if left.is_empty() {
            return Ok(found);
        }
        let more = files::named(others.iter().filter(|p| left.iter().any(|n| std::path::Path::new(n).starts_with(p))).filter_map(at).collect(), &left, &[]).await;
        let more: std::collections::HashMap<String, files::Named> = left.into_iter().zip(more).filter_map(|(n, f)| Some((n, f?))).collect();
        Ok(names.iter().zip(found).map(|(n, f)| f.or_else(|| more.get(n).cloned())).collect())
    }

    /// Lines of the agent's folder matching the Files tab's search.
    pub async fn search(&self, id: &str, place: Option<&str>, query: &files::Query) -> Result<files::Found> {
        files::search(&self.dir_at(id, place)?, query).await
    }

    /// The version on disk of files of the agent's folder open in its Files tab.
    pub fn stamps(&self, id: &str, place: Option<&str>, paths: &[String]) -> Result<Vec<Option<String>>> {
        let dir = self.dir_at(id, place)?;
        // A page of the Web view by its address too (`@scratchpad/…`, `@imported/…`).
        Ok(paths
            .iter()
            .map(|p| match p.split_once('/') {
                Some((files::SCRATCHPAD, rel)) => self.scratchpad(id).and_then(|s| files::stamps(&s, &[rel.to_string()]).pop().flatten()),
                Some((crate::web_import::IMPORTED, rel)) => files::stamps(&crate::web_import::root(&dir), &[rel.to_string()]).pop().flatten(),
                _ => files::stamps(&dir, std::slice::from_ref(p)).pop().flatten(),
            })
            .collect())
    }

    /// The agent's artifacts: the pages of its CLI session's scratchpad.
    pub fn artifacts(&self, id: &str) -> Result<Vec<files::Artifact>> {
        self.dir(id)?;
        Ok(self.scratchpad(id).map(|d| files::artifacts(&d)).unwrap_or_default())
    }

    /// The scratchpad of the agent's session: Claude Code's is Prism's id, or the conversation's
    /// since a `/clear`; Command Code's its own (reported by the mod at start); OpenCode, Codex and
    /// Antigravity CLI have none.
    pub(crate) fn scratchpad(&self, id: &str) -> Option<PathBuf> {
        let provider = self.inner.registry.lock().unwrap().get(id)?.provider;
        let session = match provider {
            Provider::Claude => self.inner.folds.lock().unwrap().get(id).and_then(|f| f.session.clone()).unwrap_or_else(|| id.to_string()),
            Provider::CommandCode => self.inner.folds.lock().unwrap().get(id)?.session.clone()?,
            Provider::OpenCode | Provider::Codex | Provider::Antigravity => return None,
        };
        // It names a folder: nothing but a UUID.
        if session.is_empty() || !session.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return None;
        }
        files::scratchpad(&provider.tmp_dir()?, &session)
    }

    /// A file from the agent's folder for the `prismfile:` scheme (`<agent>/<path>`).
    pub fn serve(&self, url_path: &str) -> std::result::Result<(Vec<u8>, &'static str), (u16, String)> {
        let path = files::percent_decode(url_path.trim_start_matches('/'));
        let (id, rel) = path.split_once('/').unwrap_or((&path, ""));
        let dir = self.dir(id).map_err(|e| (404, format!("{e:#}")))?;
        let (body, mime) = match rel.split_once('/') {
            Some((files::SCRATCHPAD, rel)) => files::serve(&self.scratchpad(id).ok_or((404, "no scratchpad for this agent".to_string()))?, rel),
            Some((crate::web_import::IMPORTED, rel)) => files::serve(&crate::web_import::root(&dir), rel),
            _ => files::serve(&dir, rel),
        }?;
        // A page gets the annotation script (Comment, in the Web view): inert until asked.
        Ok((if mime.starts_with("text/html") { files::with_annotate(body) } else { body }, mime))
    }

    /// Where a page of the Web view is on disk (`<path>` of the folder, or `@scratchpad/<path>`):
    /// what another agent is told to read it (its own scratchpad is another).
    pub fn page_file(&self, id: &str, path: &str) -> Result<PathBuf> {
        Ok(match path.split_once('/') {
            Some((files::SCRATCHPAD, rel)) => self.scratchpad(id).context("no scratchpad for this agent")?.join(rel),
            Some((crate::web_import::IMPORTED, rel)) => crate::web_import::root(&self.dir(id)?).join(rel),
            _ => self.dir(id)?.join(path),
        })
    }

    /// A text page of the Web view (`<path>` of the folder, or `@scratchpad/<path>`), resolved as `serve` does.
    pub fn page_text(&self, id: &str, path: &str) -> Result<String> {
        let dir = self.dir(id)?;
        match path.split_once('/') {
            Some((files::SCRATCHPAD, rel)) => files::page_text(&self.scratchpad(id).context("no scratchpad for this agent")?, rel),
            Some((crate::web_import::IMPORTED, rel)) => files::page_text(&crate::web_import::root(&dir), rel),
            _ => files::page_text(&dir, path),
        }
    }

    /// Saves a file attached to a prompt: in a running agent's folder (`id`), its path relative to
    /// it; for an agent to launch, in Prism's working folder, its absolute path.
    pub fn attach_file(&self, id: Option<&str>, name: &str, data: &[u8]) -> Result<String> {
        match id {
            Some(id) => attach::into_folder(&self.dir(id)?, name, data),
            None => attach::for_launch(&self.inner.work, name, data),
        }
    }

    /// An image attached to one of its prompts (its path as typed there), for its Chat.
    pub fn attachment(&self, id: &str, path: &str) -> Result<String> {
        attach::image(&self.dir(id)?, &self.inner.work, path)
    }

    /// Runs a chain's task in the agent's folder: its exit code and the end of its output.
    pub async fn task(&self, id: &str, command: &str) -> Result<chain::TaskRun> {
        chain::task(&self.dir(id)?, command).await
    }

    /// A chain's MR step: the agent's branch pushed, a draft MR opened into its base.
    pub async fn open_mr(&self, id: &str) -> Result<chain::OpenedMr> {
        let dir = self.dir(id)?;
        let record = self.record(id)?;
        let snap = self.inner.hub.subscribe().borrow().clone();
        let ticket = snap.agents.iter().find(|a| a.id == id).and_then(|a| a.ticket.clone());
        // Its own folder, then those of the other repositories it works in: an MR in each that has
        // commits, linked to one another.
        let mut opened = Vec::new();
        for folder in std::iter::once(dir.clone()).chain(record.extra.iter().filter(|p| p.is_dir()).cloned()) {
            if let Some(mr) = chain::open_mr(&folder, &record.title, ticket.as_deref(), &snap).await.with_context(|| folder.display().to_string())? {
                opened.push(mr);
            }
        }
        if opened.is_empty() {
            let branch = snap.agents.iter().find(|a| a.id == id).and_then(|a| a.branch.clone()).unwrap_or_default();
            bail!(tr!("no commit on {branch} beyond its base: nothing to open an MR for", branch = branch));
        }
        if opened.len() > 1
            && let Err(e) = chain::link_mrs(&opened, &snap).await
        {
            tracing::warn!("agents: linking the MRs of {id}: {e:#}");
        }
        let mut first = opened.remove(0);
        first.also = opened;
        Ok(first)
    }

    /// Its folder under git (its Git bar): where it stands.
    pub async fn git_state(&self, id: &str) -> Result<vcs::GitState> {
        let dir = self.dir(id)?;
        let snap = self.inner.hub.subscribe().borrow().clone();
        vcs::state(&dir, &snap).await
    }

    /// Its changes committed as `message`; its short hash.
    pub async fn git_commit(&self, id: &str, message: &str) -> Result<String> {
        self.not_working(id, tr("committed"))?;
        let snap = self.inner.hub.subscribe().borrow().clone();
        vcs::commit(&self.dir(id)?, message, &snap).await
    }

    /// Its branch pushed; `force`: over a branch rewritten here.
    pub async fn git_push(&self, id: &str, force: bool) -> Result<()> {
        let snap = self.inner.hub.subscribe().borrow().clone();
        vcs::push(&self.dir(id)?, force, &snap).await
    }

    /// Brought up to date with its base.
    pub async fn git_sync(&self, id: &str) -> Result<String> {
        self.not_working(id, tr("rebased"))?;
        let snap = self.inner.hub.subscribe().borrow().clone();
        vcs::sync(&self.dir(id)?, &snap).await
    }

    /// A text file of its folder written back, as it was read (`original`) until now.
    pub fn save_file(&self, id: &str, path: &str, original: &str, text: &str) -> Result<()> {
        self.not_working(id, tr("edited"))?;
        files::save(&self.dir(id)?, path, original, text)
    }

    /// Nothing changes its folder under it while it works: a half-written change, a file it writes.
    /// A worktree of the Worktrees block, by its path: the branches it can be switched to.
    pub async fn worktree_branches(&self, path: &str) -> Result<Vec<vcs::BranchChoice>> {
        vcs::branches(&self.shown_worktree(path)?).await
    }

    /// A worktree's branch brought up to date with its upstream (fast-forward only); refused while
    /// an agent works in it (its files would change under it), one at a time with a branch switch.
    pub async fn worktree_pull(&self, path: &str) -> Result<String> {
        let dir = self.shown_worktree(path)?;
        let _switching = self.inner.switching.lock().await;
        if let Some(title) = self.running_in("", &dir).await {
            bail!(tr!("the agent “{title}” is running in it: stop it first", title = title));
        }
        vcs::pull(&dir).await
    }

    /// A worktree switched to `branch`; refused while an agent works in it (its work would land on
    /// another branch than the one it was given), one just launched too (`running_in`).
    pub async fn worktree_switch(&self, path: &str, branch: &str) -> Result<String> {
        let dir = self.shown_worktree(path)?;
        let _switching = self.inner.switching.lock().await;
        if let Some(title) = self.running_in("", &dir).await {
            bail!(tr!("the agent “{title}” is running in it: stop it first", title = title));
        }
        vcs::switch(&dir, branch).await
    }

    /// `path`, if it is a worktree the Worktrees block shows, its folder there.
    fn shown_worktree(&self, path: &str) -> Result<std::path::PathBuf> {
        let known = self.inner.hub.subscribe().borrow().worktrees.iter().any(|w| w.path == path && !w.prunable);
        if !known || !std::path::Path::new(path).is_dir() {
            bail!(tr!("not a worktree Prism shows: {path}", path = path));
        }
        Ok(path.into())
    }

    pub(crate) fn not_working(&self, id: &str, what: &str) -> Result<()> {
        let busy = self.inner.folds.lock().unwrap().get(id).is_some_and(|f| matches!(f.status, SessionStatus::Running | SessionStatus::WaitingTool));
        if busy {
            bail!(tr!("it is working: its folder is {what} once its turn is over", what = what));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window names the folder to read: one of the agent's, and one Prism knows.
    #[test]
    fn reads_only_a_listed_and_known_place() {
        assert_eq!(readable_place("/w/next", true, |_| true).unwrap(), PathBuf::from("/w/next"));
        assert!(readable_place("/w/next", false, |_| true).is_err());
        assert!(readable_place("/w/next", true, |_| false).is_err());
    }
}
