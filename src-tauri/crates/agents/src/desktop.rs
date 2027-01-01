//! A Claude Desktop session taken on in Prism (Resume in Prism): an agent in the same folder, on a
//! copy of its conversation (`--fork-session`, under the agent's own id). Desktop's stays as it
//! is: the two go on apart, never written by both. Its worktree stays Desktop's: no folder of the
//! agent's to remove when it closes.
//!
//! Claude Code writes the copy at its first message: until then the agent's Chat shows the session
//! copied (`Record::forked`), and a relaunch copies it again rather than resume it.

use super::*;

impl Agents {
    /// The Desktop session `session` taken on by a new agent, whose identifier is returned.
    pub async fn take_desktop(&self, session: &str) -> Result<String> {
        let found = self.inner.hub.subscribe().borrow().sessions.iter().find(|s| s.origin == state::SessionOrigin::Desktop && s.id == session).cloned();
        let s = found.context(tr("unknown session"))?;
        // Two at work in one folder, and a call without its answer in the copy.
        ensure!(!matches!(s.status, SessionStatus::Running | SessionStatus::WaitingTool), tr("its turn is not over in Claude Desktop: let it finish, or stop it there first"));
        let transcript = s.transcript.as_deref().map(PathBuf::from).filter(|t| t.is_file()).context(tr("its conversation is not found on this computer"))?;
        // Continued in another session since: the last one, which holds it all.
        let transcript = continued::latest(&transcript);
        let source = transcript.file_stem().map(|n| n.to_string_lossy().into_owned()).filter(|n| provider::valid_session(n)).context(tr("its conversation is not found on this computer"))?;
        // The CLI looks for a session under the folder it ran in.
        let cwd = s.cwd.or(s.path).map(PathBuf::from).context(tr("no folder to start the agent in"))?;
        ensure!(cwd.is_dir(), tr!("its folder is gone: {dir}", dir = cwd.display()));
        let provider = Provider::Claude;
        let account = self.account_holding(provider, &transcript)?;
        let id = uuid::Uuid::new_v4().to_string();
        let title = Some(s.title.trim()).filter(|t| !t.is_empty()).unwrap_or("Agent").to_string();
        let spec = state::LaunchSpec { title: title.clone(), cwd: Some(cwd.display().to_string()), provider: Some(provider), account, ..Default::default() };
        let argv = provider.fork(&id, &source, &self.wiring(provider), None).context(tr("its conversation is not found on this computer"))?;
        let argv = provider.with_cli(argv, &self.cli(provider, Some(&spec)));
        // Where it worked, which no hook of Prism noted: read in its conversation.
        let (events, log) = (self.inner.events.clone(), id.clone());
        let worked = tokio::task::spawn_blocking(move || {
            let files: Vec<PathBuf> = continued::chain(&transcript).into_iter().map(|(p, _)| p).collect();
            places::worked(&files).iter().try_for_each(|l| hook::append(&events, &log, l))
        })
        .await?;
        if let Err(e) = worked {
            tracing::warn!("agents: {id}: where its session worked is not kept: {e}");
        }
        let created_at = Utc::now();
        if let Err(e) = self.inner.tmux.new_session(&id, &cwd, &self.env(&id, provider, None, Some(&spec)), &argv).await {
            let _ = std::fs::remove_file(self.inner.events.join(format!("{id}.jsonl")));
            return Err(e);
        }
        let record = Record { id: id.clone(), provider, title, cwd, prompt: None, worktree: None, category: None, tags: Vec::new(), ticket: None, mr: None, launch: Some(spec), prepared: false, extra: Vec::new(), legs: Vec::new(), resumed: None, forked: Some(source), branch: None, repo: None, created_at };
        self.update_registry(|reg| reg.records.push(record))?;
        // Its CLI may ask before it starts (the folder's trust): its screen read until a hook comes.
        self.inner.relaunched.lock().unwrap().insert(id.clone(), Utc::now());
        Ok(id)
    }

    /// The account whose folder holds `transcript` (`<home>/projects/<folder>/<id>.jsonl`): the
    /// default one, or the CLI's usual folder (`None`).
    fn account_holding(&self, provider: Provider, transcript: &Path) -> Result<Option<String>> {
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let home = transcript.ancestors().nth(3).map(real).unwrap_or_default();
        let holds = |account: &Option<String>| self.cli_home(provider, account.as_deref()).or_else(|| provider.home(None)).is_some_and(|h| real(&h) == home);
        [self.account_for(provider, None)?, None].into_iter().find(holds).with_context(|| tr!("its conversation is in {dir}, which no account of Prism's Claude Code uses by default", dir = home.display()))
    }

    /// The conversation agent `id` was copied from, while its own is not written yet.
    pub(crate) fn copied_from(&self, id: &str) -> Option<PathBuf> {
        let source = self.record(id).ok()?.forked?;
        usage::find_transcript(self.home_of(id).as_deref(), &source)
    }
}
