//! What an agent's transcript tells (Claude Code, Codex; Command Code: its conversation only): its conversation, context, activity, slash commands; its CLI's models.

use super::*;

impl Agents {
    /// What the agent did, from its hook log (the Activity tab).
    pub fn activity(&self, id: &str) -> Result<activity::Activity> {
        if self.inner.registry.lock().unwrap().get(id).is_none() {
            bail!(tr("unknown agent"));
        }
        Ok(activity::read(&self.inner.events.join(format!("{id}.jsonl"))))
    }

    /// What the agent's context is made of (the context gauge's detail), from its transcript:
    /// Claude Code's or Codex's, absent for the others or before a first reply.
    pub async fn breakdown(&self, id: &str) -> Result<Option<breakdown::Breakdown>> {
        let provider = self.provider(id)?;
        if !provider.has_transcript() {
            return Ok(None);
        }
        let Some(transcript) = self.transcript(id)? else { return Ok(None) };
        let cwd = self.worked_in(id).ok();
        Ok(tokio::task::spawn_blocking(move || breakdown::read(&transcript, cwd.as_deref())).await?)
    }

    /// The slash commands its CLI takes (its Chat box's autocomplete), as the CLI tells them for
    /// its folder, with its executable and arguments (`[agents.<cli>]`).
    pub async fn slash_commands(&self, id: &str) -> Result<Vec<slash::SlashCommand>> {
        let provider = self.provider(id)?;
        let cwd = self.run_dir(id)?;
        let argv = provider.with_cli(vec![provider.program().into()], self.inner.settings.lock().unwrap().cli(provider));
        slash::list(provider, argv, cwd).await
    }

    /// How `provider` is launched (`[agents.<cli>]`), with the model and the effort picked for the
    /// agent in place of the CLI's own when there are.
    pub(crate) fn cli(&self, provider: Provider, launch: Option<&state::LaunchSpec>) -> prism_core::config::CliConfig {
        let mut cli = self.inner.settings.lock().unwrap().cli(provider).clone();
        let picked = |v: Option<&String>| v.map(|s| s.trim()).filter(|s| !s.is_empty()).map(String::from);
        if let Some(m) = picked(launch.and_then(|l| l.model.as_ref())) {
            cli.model = Some(m);
        }
        if let Some(e) = picked(launch.and_then(|l| l.effort.as_ref())) {
            cli.effort = Some(e);
        }
        // Prism's MCP server and skill: Claude Code's plugin, Codex's options (OpenCode's in its
        // environment, `env`); or its « in passing » mode alone (`suggest_task`, `dismiss_task`).
        // Nothing written here: the launcher's preview builds this too.
        // Its files written with the rest of the wiring, as the agent launches (`write_wiring`).
        let whole = self.prism_mcp(launch);
        if whole || self.aside_mcp() {
            cli.args.extend(provider.mcp_args(&self.inner.work, whole));
        }
        // The assistant: Prism's tools without asking, no tool that writes, runs or reads files
        // (it reads code through `assistant_explore`, its read-only subagent).
        if launch.is_some_and(|l| l.assistant) {
            cli.args.extend(provider.assistant_args());
        } else if self.aside_mcp() {
            cli.args.extend(provider.aside_allowed());
        }
        cli
    }

    /// The agent gets Prism's MCP server: `[agents] prism_mcp`, or its launch asked for it (the
    /// assistant always does).
    pub(crate) fn prism_mcp(&self, launch: Option<&state::LaunchSpec>) -> bool {
        launch.is_some_and(|l| l.prism_mcp || l.assistant) || self.inner.settings.lock().unwrap().prism_mcp
    }

    /// The agent gets the « in passing » tools (`[agents.aside] enabled`): with the whole server,
    /// or alone.
    pub(crate) fn aside_mcp(&self) -> bool {
        self.inner.settings.lock().unwrap().aside.enabled
    }

    /// The command line of Prism's MCP server the agent gets, if any: the whole one, or its
    /// « in passing » mode alone.
    pub(crate) fn mcp_command(&self, launch: Option<&state::LaunchSpec>) -> Option<Vec<String>> {
        if self.prism_mcp(launch) {
            Some(prism_core::mcp::command())
        } else {
            self.aside_mcp().then(prism_core::mcp::aside_command)
        }
    }

    /// The reasoning efforts `provider` takes (for `model`, Codex's levels being each model's), for
    /// Settings, the launcher and an agent's header; empty for a CLI without.
    pub async fn efforts(&self, provider: Provider, model: Option<&str>) -> Vec<String> {
        let cli = self.inner.settings.lock().unwrap().cli(provider).clone();
        let program = cli.bin.unwrap_or_else(|| provider.program().into());
        let model = model.map(String::from).or(cli.model);
        prism_core::agents::models::efforts(provider, &program, model.as_deref()).await
    }

    /// The models a CLI offers, for Settings' model field: from its catalog, or asked of it with
    /// its executable (`[agents.<cli>] bin`).
    pub async fn models(&self, provider: Provider) -> Vec<String> {
        let program = self.inner.settings.lock().unwrap().cli(provider).bin.clone().unwrap_or_else(|| provider.program().into());
        prism_core::agents::models::list(provider, &program).await
    }

    /// Its CLI's folder: its account's, else the CLI's usual one.
    pub(crate) fn home_of(&self, id: &str) -> Option<PathBuf> {
        let record = self.record(id).ok()?;
        self.cli_home(record.provider, record.launch.as_ref().and_then(|l| l.account.as_deref()))
    }

    /// Its transcript (Claude Code's, Command Code's) or rollout (Codex's); none for OpenCode, or
    /// before it has one. Command Code's found by the session its mod reported.
    pub(crate) fn transcript(&self, id: &str) -> Result<Option<PathBuf>> {
        let provider = self.provider(id)?;
        if !provider.has_conversation() {
            return Ok(None);
        }
        let (session, transcript) = self.inner.folds.lock().unwrap().get(id).map(|f| (f.session.clone(), f.transcript.clone())).unwrap_or_default();
        // The one its hooks named, else where the last read found it (`locate`): named under a
        // folder it was resumed in, while still written under its first one (its worktree, removed).
        let located = || self.inner.usages.lock().unwrap().get(id).and_then(|u| u.located.clone()).filter(|t| t.is_file());
        let transcript = match transcript {
            Some(t) => Some(PathBuf::from(t)).filter(|t| t.is_file()).or_else(located),
            None if provider.finds_transcript() => usage::find_transcript(self.home_of(id).as_deref(), session.as_deref().unwrap_or(id)),
            None if provider == Provider::CommandCode => session.as_deref().and_then(usage::find_command_code_transcript),
            None if provider == Provider::Antigravity => session.as_deref().and_then(crate::antigravity::transcript_of),
            None => None,
        };
        // A subagent's conversation taken for the agent's own (agy, before Prism knew): its root's.
        let transcript = if provider == Provider::Antigravity { transcript.map(|t| crate::antigravity::main_transcript(&t)) } else { transcript };
        // Claude Code moved it to another session (an update, its background sessions): the last.
        let transcript = if provider == Provider::Claude { transcript.map(|t| crate::continued::latest(&t)) } else { transcript };
        Ok(transcript.filter(|t| t.is_file()))
    }

    /// Image `n` pasted in one of its prompts (`Turn::pasted`), as a `data:` URL, for its Chat.
    pub fn pasted_image(&self, id: &str, line: u64, n: usize, part: u32) -> Result<String> {
        let transcript = self.transcript(id)?.or_else(|| self.copied_from(id)).context("no transcript")?;
        // A turn of a file the conversation continued from (`continued`): `part` files back.
        let chain = crate::continued::chain(&transcript);
        let (t, _) = chain.iter().rev().nth(part as usize).context("no such transcript")?;
        conversation::pasted_image(t, line, n)
    }

    /// The agent's conversation as a phone reads it (its Chat tab), its last `turns`: from Claude
    /// Code's or Command Code's transcript, or Codex's rollout; absent for OpenCode, or before it has one.
    /// `have`: the signatures of the turns the reader holds, left out (`Conversation::kept`).
    pub async fn conversation(&self, id: &str, turns: u32, have: &[String]) -> Result<Option<conversation::Conversation>> {
        // Its question asked or plan proposed, not in its transcript yet (Command Code): a conversation of its own
        // before its first turn is written.
        let waiting = self.inner.folds.lock().unwrap().get(id).and_then(|f| f.waiting.clone());
        // A Desktop session just taken on: the one it is a copy of, until its first message.
        let transcript = self.transcript(id)?.or_else(|| self.copied_from(id));
        if transcript.is_none() && waiting.is_none() {
            return Ok(None);
        }
        let cwd = self.worked_in(id).ok();
        // All of a session's turns, at most: the Chat's All (ChatView's ALL).
        let turns = turns.clamp(1, 5000) as usize;
        // Signed off the async workers too: all of a long session's turns are tens of ms.
        let have = have.to_vec();
        let mut c = tokio::task::spawn_blocking(move || {
            // Moved by Claude Code from session to session: all of them, in order.
            let chain = transcript.map(|t| crate::continued::chain(&t)).unwrap_or_default();
            let mut c = if chain.len() > 1 { conversation::read_chain(&chain, cwd.as_deref(), turns) } else { chain.first().map(|(t, _)| conversation::read(t, cwd.as_deref(), turns)).unwrap_or_default() };
            if let Some(w) = waiting {
                c.waiting(w);
            }
            c.only_new(&have);
            c
        })
        .await?;
        // What it is doing right now: its screen has it, its transcript not yet. Only while it
        // works, the Chat shows nothing of it otherwise (a tmux process a read saved).
        let working = self.inner.folds.lock().unwrap().get(id).is_none_or(|f| matches!(f.status, SessionStatus::Running | SessionStatus::WaitingTool | SessionStatus::Background));
        if working {
            c.live = self.inner.tmux.screen(id).await.ok().and_then(|s| live::read(&s));
        }
        // What it published, where its Web view shows it: in its scratchpad or its folder.
        if !c.published.is_empty() {
            let (pad, dir) = (self.scratchpad(id), self.dir(id).ok());
            for p in &mut c.published {
                p.page = p.file.as_deref().and_then(|f| page_of(std::path::Path::new(f), pad.as_deref(), dir.as_deref()));
            }
        }
        Ok(Some(c))
    }
}

/// A published file's address in the Web view: `@scratchpad/<path>` in the scratchpad, `<path>` in
/// the agent's folder; none elsewhere (only its link, then).
fn page_of(file: &std::path::Path, scratchpad: Option<&std::path::Path>, dir: Option<&std::path::Path>) -> Option<String> {
    let file = file.canonicalize().ok()?;
    let under = |root: Option<&std::path::Path>| root.and_then(|r| r.canonicalize().ok()).and_then(|r| file.strip_prefix(r).ok().map(|p| p.to_string_lossy().replace('\\', "/")));
    under(scratchpad).map(|rel| format!("{}/{rel}", crate::files::SCRATCHPAD)).or_else(|| under(dir))
}

#[cfg(test)]
mod published_tests {
    #[test]
    fn a_published_file_shows_from_the_scratchpad_or_the_folder() {
        let root = std::env::temp_dir().join(format!("prism-published-{}", std::process::id()));
        let (pad, dir) = (root.join("pad"), root.join("repo"));
        std::fs::create_dir_all(pad.join("r")).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(pad.join("r/index.html"), "x").unwrap();
        std::fs::write(dir.join("page.html"), "x").unwrap();
        std::fs::write(root.join("elsewhere.html"), "x").unwrap();
        assert_eq!(super::page_of(&pad.join("r/index.html"), Some(&pad), Some(&dir)).as_deref(), Some("@scratchpad/r/index.html"));
        assert_eq!(super::page_of(&dir.join("page.html"), Some(&pad), Some(&dir)).as_deref(), Some("page.html"));
        assert_eq!(super::page_of(&root.join("elsewhere.html"), Some(&pad), Some(&dir)), None);
        assert_eq!(super::page_of(&root.join("gone.html"), Some(&pad), Some(&dir)), None);
        std::fs::remove_dir_all(root).ok();
    }
}
