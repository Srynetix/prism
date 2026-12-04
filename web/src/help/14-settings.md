---
title: Settings and config.toml
group: Make it yours
related: setup, keyboard, fun, ref-settings
---
Every Prism setting lives in one file, `~/.config/prism/config.toml`, and the **Settings** view mirrors it field by field. Change a value in either place: it is the same setting.

## Opening Settings
![Settings: the domains on the left, their pages next, the page open on the right](images/settings.webp)


Press `⌘,`. `Esc` closes the view.

Settings opens on its **Overview**: every feature by domain with its switch beside it, a click on its name opening its page, and four counters above (changes not saved, keys of your own in config.toml, keys a pack gives, pages to check), each a click away from their list.

Settings reads in three columns, as the system's own. On the left, the **Overview** and the seven domains, each with its icon and color and how many of its features are on (`3/5`). In the middle, the pages of the domain shown, its groups apart by a line, each page's providers under it (the one in use marked, a click opens its part of the page). On the right, the page, its path (the domain, then the page) above its title. `↑` and `↓` move within the domains or the pages, showing what they reach; `→` goes from the domains to the pages, `←` back.

- **General**: Configuration (Packs, Config file, Cleanup), Profiles and machines (Profiles; Machines: another computer's Prism, and what other computers may do here), Prism (Updates, Feedback, Command line), Diagnostics (Logs, Dependencies).
- **Interface**: Appearance, Pages, Custom blocks, the pet; Alerts (Thresholds, Notifications, Audio, Sound); Shortcuts and tools (Palette, Open with).
- **Work**: Tracker, Calendar, Mail, Notes, the day's trail.
- **Code**: Forge and repositories (Forge, Repositories, Worktrees, Dev servers), Quality (Renovate, Vulnerabilities).
- **Agents**: Agent CLI; In session (Quick answers, Quick actions, In passing, Overlaps), Prism and the agents (Assistant, Routines, Prism MCP, Dictation), Tools (Files, Notion, Console, Tokens).
- **Infra**: Kubernetes (Clusters, Pods, ArgoCD), Machine (Docker, System, Disk usage), Monitoring (Changes, Data, Status pages).
- **Remote**: Access, Devices, Exposure, Sessions, Away: Prism from a phone.

A page has one mark for its state, the same in the list, the overview, the search and a page's anchors: a dot, green when its feature is on, hollow when off, amber when it has unsaved changes, red when a check failed there or its source could not be read. A feature that can be switched off (Docker, Vulnerabilities, ClickUp…) has its switch in the page header.

Wherever there are several providers, the choice is at the top of the feature's page: Tracker (ClickUp, Jira, Obsidian), Calendar, Mail, Forge (GitLab, GitHub), Agent CLI (Claude Code, Command Code, OpenCode, Codex, Antigravity CLI). The page holds what they share, then the chosen provider's own keys (Forge › GitLab `[gitlab]`: host, merge queue label; each CLI its `[agents.<cli>]`: **Binary** and **Extra arguments**…). The others wait folded at the bottom, **Other providers**, still editable: an agent CLI that a repository runs says so (**N repos**). A page with several sections has their anchors along its top; a page made of several stages shows them as tabs.

The keys rarely changed are folded at the end of their section (**5 advanced settings**, and their names): a click opens them, and the search finds them all the same.

[Open Settings](prism:settings/overview)

## Finding a setting
The search box at the top of the pages (`/` or `⌘F`) lists the settings themselves, not their pages: each result says where it lives (domain › page › section), its key, its value and where that value comes from, and a switch, a choice or a number changes right there. `↑` and `↓` choose a result, `↵` opens its page on that key, highlighted (its fold opened if it was an advanced one, or another provider's), `Esc` clears. The pages answering take the middle column, from every domain, each naming its own; they also show as chips above the results.

It looks in the label, the key (`agents.font_size`), the hint, the choices, the value (`vim`, `gitlab`) and other words for the same thing (« dark » finds the theme, « do not disturb » the quiet hours), accents and case aside, every word typed found somewhere (« chat size »). Letters in order close together find a word misspelt (`wrkt`). A table in brackets keeps its keys only: `[forge] branch`.

Under the box, the filters list: **On** (the features switched on), **Not saved**, **Not default** (your own keys in config.toml), **From a pack**, **Attention** (a check failed, or a source could not be read), each with its count.

## Reading a field
Each field shows its label, a short explanation and its key in the file. Two badges tell you when a change takes effect:
- **applies now**: applied as soon as you save.
- **restart**: read at launch, applied at the next start of Prism.

A folder (a repository's clone, the worktrees folder, the Obsidian vault…) can be typed, or chosen with the folder button next to it, which opens the system's picker; a folder in your home is written `~/…`. Under **Packs**, **Choose…** picks a pack file to import the same way.

On the right, a badge says where the value comes from: **default** (the key is in no file, the built-in value applies), **pack <name>** (a pack gives it), **config.toml** (your own), or **not saved** (changed here, until you save). `↺` goes back: a change not saved is dropped; a key of config.toml is removed, and the pack's value, otherwise the default, applies again. A changed field is highlighted until you save.

Some values are checked live: a repository's project on the forge, a kube context, a repository path, a folder, your gcloud login. The verdict appears next to the field, with a tick or a warning, and **Check again** runs the checks once more. For a source (the forge, ClickUp, Worktrees…), the top of the section also says whether it was **Read correctly with the current config** or why the last read failed.

> [!TIP]
> A red dot next to a page means a check failed there, or that source could not be read; an amber one, unsaved changes.

## Saving
Changes are not written until you save.

1. Edit as many fields as you like, in any section. A bar at the bottom counts the unsaved changes; **Show the changes** lists them key by key, before → after, each with `↺` to drop it.
2. Press `⌘S` or click **Save to config.toml**. **Discard** drops them instead.
3. If a saved setting is read at launch, the bar names the sections concerned and offers **Restart Prism**.

After editing `config.toml` by hand, `restart` in the console, or `prism restart` in a terminal, restarts Prism so that it rereads it.

The **TOML** button (closed at first: each key already says its table and origin; Prism remembers it once opened) shows the file next to the settings, with what saving would write. Saving rewrites only the keys you changed: your comments, the order and the layout of the file are kept, and the previous version is copied to `config.toml.bak`.

With packs, a menu at the top of that panel switches between three views:
- **config.toml**: your file, with what saving would write.
- **Pack <name>**: the pack's file as imported in `packs/`, read-only (**Update** in Settings › General › Packs reads it again).
- **Merged**: the packs, then your file on top, as Prism combines them: tables key by key, `[[repos]]` by name, anything else replaced; the pack's `[pack]` header and the sections a pack may not set are left out. Unsaved changes show in it, highlighted. The built-in defaults are not shown.

> [!NOTE]
> Settings that apply on save include Appearance, Console, Notes, Alerts, Pages, Agents, the worktree stale delay and the ClickUp workflow statuses. Most source settings (the forge, ClickUp lists, Runners, Data…) wait for a restart.

## From the phone
With **Settings** on in Settings › Remote › Exposure (`[remote] settings`, off by default), the remote has **More › Settings**: the same tree, every value read, tokens never (they stay in the keychain). A few keys change from there, marked *editable*: the notifications (digest, digest times, what still notifies at once, quiet hours, focus events), the alert thresholds, and the appearance (theme, language, density, animations, tooltips, screensaver). **Save** shows what will change, then asks for the phone's passkey, every time; the computer checks each key again before writing config.toml, and logs which phone changed what. Anything that runs a program, lets someone in or decides what Prism reads (agents, dev servers, updates, packs, profiles, the remote itself) is changed on the computer only.

**New projects from the phone.** Add your **Working folders** in Settings › Code › Repositories (`[[workspaces]]`), one per kind of project — say *Work* in `~/Development` with your company's group, *Personal* in `~/Perso` with none (your own account) and its own **Forge**, GitHub while the profile is on GitLab. A working folder's projects are cloned from, created and published on its forge (glab or gh, logged in on the computer); a project on another forge than the profile's is written with `forge = "github"` in `[[repos]]`: the Repos menu links to it there, and its MRs join the same block, read with that forge's tool and login; its pipelines are not followed. New project and Clone a project offer them on the computer (the first by default; a click on one sets the folder, the group and the forge), and the remote gets **More › New project** (`[remote] projects`, on by default, Settings › Remote › Exposure). The phone picks one of the working folders and gives the name, its group prefilled: the computer creates the folder there and nowhere else, with a git repository on the main branch, a README.md and a first commit, and on request the project on GitLab or GitHub (glab or gh, the computer's login), set as origin and pushed. Your passkey is asked every time, and the computer logs which phone created what. The project is added to `[[repos]]` in config.toml, with worktrees on; it shows in the repositories once Prism restarts (**More › Restart Prism**). A project created without the forge stays local as long as you like: **Kept local**, under the form, lists the repositories with a clone and no project (the one just created included), and **Publish** creates its project on the forge (the group of its working folder offered), named after its folder, sets it as origin and pushes its current branch, with your passkey; its `project` is written in config.toml. On the computer, **Publish on GitLab…** (or GitHub) in Settings › Code › Repositories, the **Publish…** button of a repository without a project in the Repos menu, or the palette's *Publish a local project* do the same. A repository that has a remote already is not published: give its Project instead. Without a working folder, the phone creates nothing. [Open Settings › Code › Repositories](prism:settings/repos)

**Several profiles, one phone.** Each profile is its own Prism, even when they all show in windows of one app; the phone reaches them all through one of them. The profile whose remote has the tunnel (tailscale or other) is the hub: the phone is paired with it, unlocks with it, and its notifications come from it. In each other profile, set Settings › Remote › Access › **Tunnel** to **relay** (`[remote] tunnel = "relay"`, `enabled = true`): its Prism listens on 127.0.0.1 only, on a free port it tells the hub with a secret (`remote/endpoint.json` in its data folder, readable by you only), and the phone reaches it at `/p/<profile>/` of the hub's address. The hub checks the session and your passkey; each profile keeps its own rights (Exposure: actions, critical, typing…). On the phone, the header gets the profile switcher: **All** shows the agents waiting in every profile on Home, each with its profile's badge and its quick answers, a card per profile, and Agents grouped by profile; the other views are the hub's. A profile chosen shows alone, its own tabs, the header's line and the tab shown in its color; a new agent starts there. A closed profile has **Open**: its Prism starts on the computer beside the hub's, with your passkey. An agent waiting in any profile wakes the phone, the notification naming the profile and the agent, and a tap opens it there. With the hub's Prism closed, no profile is reached from the phone.

## From another computer
Another computer's Prism — a server running `prism-server`, a second desktop on macOS or Linux — opens in a window of this one, as if it ran here: its pages, its agents and their terminals, its worktrees, its settings, answered by that Prism. Its remote is on (Settings › Remote › Access, or `[remote] enabled = true` in its config.toml), behind Tailscale or at the end of an SSH tunnel. Add it in Settings › General › Machines (`[[machines]]`): a **Name**, its **Address** (`https://build-srv.tail1234.ts.net`, or `http://127.0.0.1:9000` with `ssh -L 9000:127.0.0.1:<its port> build-srv`; plain HTTP only to this computer, so the token never crosses a network in clear), and optionally its **SSH host** (its name in `~/.ssh/config`), with which its folders open here in VS Code over Remote-SSH. [Open Settings › General › Machines](prism:settings/machines)

**Pairing.** The profile menu (the badge at the foot of the rail) lists it under **Other computers**. The first time, its window asks for a code: on that computer, run `prism-server peer pair` (or Settings › Remote › Devices › **Pair a computer**, on a Prism with a window). It shows six digits for five minutes; type them here, and that computer asks to accept this one by its name. Once accepted, this computer receives its token once and keeps it in its keychain, never in the page. Five wrong codes end the pairing; a second computer with a name already paired gets its own (`MacBook (2)`). `prism-server peer add <name>` prints a token to paste instead (**Paste a token instead**), or to set as `PRISM_MACHINE_TOKEN_<NAME>` where no keychain is unlocked; `peer list` lists them, `peer remove <name>` revokes one (or **Revoke** in Devices), and its windows close at once.

**Its window.** A blue band over the page and a blue rail edge say whose Prism it is: its name, its profile, and, out of reach, why (its Prism closed, the tunnel down, no network) and since when, the page dimmed showing its last state until it answers again. What belongs to this computer stays here: the file pickers, Reveal in Finder, Terminal, the Dock, Prism's updates, Google's sign-in. Files of an agent's folder downloaded (Files tab) are prepared there, a zip for several, and saved here where this computer's dialog says. A machine with several profiles (each its own `prism-server --profile <id> serve`, the others with `[remote] tunnel = "relay"` behind the one with the tunnel) lists them under its name, each in a window of its own; a closed one is greyed.

**What it may do, and what asks you first.** Each machine decides, in its own Settings › General › Machines (`[remote.peers]`): **Actions**, **Critical actions**, **Typing** (terminals, a text to an agent, a file written) and **Settings** (saving its settings, packs, tokens), all on by default; it always reads, and every call that changes something is logged there with this computer's name. What that machine classes critical — a merge, a manual job, an agent stopped, a worktree removed, a secret of an agent's folder downloaded, a command of one of its own blocks — first asks the person here: Touch ID or the account's password on a Mac, the desktop's polkit agent on Linux (refused without polkit), Windows Hello on Windows (a face, a finger or the PIN; refused when it is not set up). The app asks it, not the page; **No confirmation** in Settings › General › Machines skips it for one machine. That confirmation guards against someone at this computer, not against its token in other hands: what holds on that machine is its own switches. **Actions** includes launching an agent, which runs commands of its own: with it on, Typing off does not keep this computer from running code there. A token is worth that machine's account: keep it as an SSH key.

**Without opening it.** The status bar has a chip per machine: its agents, those waiting for you (every profile's), faded when out of reach; a click opens its window. An agent waiting there for a permission or its turn notifies here as one of yours would, quiet hours and the digest included, and counts in the menu bar.

**From the phone.** A phone paired with this computer reaches the machines it is paired with too: each machine's profiles show in the phone's profile switcher under its name (`build-srv · Work`), in All with their waiting agents, and an agent waiting there wakes the phone. This computer relays it (`/m/<machine>/`): the phone pairs and unlocks here, your passkey confirms here what that machine asks, and the machine answers with its own rights for a phone (its Settings › Remote › Exposure) and what it lets this computer do (`[remote.peers]`), both, each profile of that machine its own. So the phone reaches it while this computer is on, its Prism open, and the way to the machine up (Tailscale, an SSH tunnel's end); out of reach, it shows faded. Revoked there (`prism peer remove`) or removed here, it closes on the phone. The dev servers' preview stays this computer's, and that machine's modules are not loaded on the phone (nor in its window here): their code would run in this computer's page.

## The Config file page
**Settings › General › Config file** shows the path of the file, with **Reveal in Finder**, **Open in editor** and **Reload** (read the file again after editing it by hand). You can always edit `config.toml` directly: it is the source of truth. If the file does not load, Prism still opens, and the error shows in **Alerts** and in Settings.

[Open Settings › General › Config file](prism:settings/file)

## Logs, to troubleshoot
When a source does not read and its message is not enough, look at the logs. Prism writes them to a file of the profile, besides standard error: `~/Library/Logs/app.prism.desktop/prism.log` on macOS (a profile other than the default one in `profiles/<id>` inside), `~/.local/state/app.prism.desktop/` on Linux. **Settings › General › Logs** shows the path, with **Reveal in Finder**, **Open**, **Copy last 300 lines** (to paste into a report) and **Show last lines**. **Level** (`[logs] level`, read at launch) is `info` by default: set `debug`, restart, reproduce the problem, copy the lines, then set it back. The file never holds a token nor a message's content; it is rotated at 5 MB.

[Open Settings › General › Logs](prism:settings/logs)

## Problems
What Prism could not do no longer stays in the log: the status bar's **Prism** item, on its right, counts what fails now and what failed since you last opened it, in red when one of them is an error (with a new Prism or packs to update above them). A click lists them: **Failing now** (a source that does not read, the config or a pack that does not load, a pack's or the updates' source out of reach), each with **Settings** to where it is fixed, then **Lately** (the last warnings and errors of the core, a repeated one counted, and the actions that failed, with their age). **Copy** puts them all on the clipboard, for an issue or a message; **Clear** forgets what failed lately (what fails now stays); **Log** opens Settings › General › Logs. The palette's *Problems* opens the list too. It stays on the computer: the phone never sees it.

## Dependencies
**Settings › General › Dependencies** lists the tools Prism runs — `tmux`, `git`, the agent CLIs (`claude`, `cmd`, `opencode`, `codex`, each at its **Binary** when set), `glab`, `gh`, `kubectl`, `gcloud`, `trivy`, `docker`, and on Linux the audio helpers (`pactl`, `playerctl`) — with the version each one gives, where it was found in the PATH, and what Prism runs it for. A tool your config needs (tmux and git, the agent CLI and the forge's chosen, kubectl with Kubernetes on, trivy with Vulnerabilities on) and that is missing reads **Not found**, with how to install it; the others, **Optional**. **Copy** puts the list on the clipboard for a report; **Refresh** asks each tool its version again (the answer is otherwise kept 10 minutes, after installing or updating one). The versions also go with a feedback request (the **Tools** line), never the paths.

[Open Settings › General › Dependencies](prism:settings/dependencies)

## Updates
**Settings › General › Updates** shows this Prism's version and the newest release of its source (`[updates] source`: `glab:group/project`, read with glab, or `gh:owner/repo`, read from GitHub directly: neither gh nor a GitHub account for a public repository, gh and its login only for a private one). Your team's pack usually sets it; the open-source Prism follows `gh:Srynetix/prism`. Prism checks at launch and every 6 hours (**Check for updates**); a newer one shows in the status bar. **Install** (click twice) replaces Prism and restarts it on macOS and from an AppImage; with a `.deb` or an Arch package, it downloads the package for `sudo apt install` or `sudo pacman -U`.

[Open Settings › General › Updates](prism:settings/updates)

## Feedback
**Send feedback** opens an issue on the repository Prism comes from (`[feedback] repo`, or else `[updates] source`) or on a pack's (the repository it was imported from), with glab or gh: the access you already have, no token. Open it from the console (`feedback`), **Help › Send Feedback…**, the status bar, a block's **?** (*Suggest something for this block…*) or **More** on the phone.

The composer shows the issues that look like yours (a 👍 rather than a duplicate) and exactly what goes with it, each line off-able: Prism's version, where it was opened from, the packs and the versions of the tools it runs (**Tools**, as Settings › General › Dependencies lists them, a needed one missing named so), ticked; the theme and the last errors of the log (paths, addresses and emails stripped), not ticked. A **capture of the window** (macOS and Linux: spectacle, grim, scrot or import — the composer says when none is there), shown in the composer, is uploaded with the issue on GitLab and GitHub; on both it is also on the clipboard, to paste into a comment. Nothing of the config, the tickets or the mail is ever sent. **Preview** shows the issue as the forge will. **Draft with an agent** asks an agent to read the code, look for a duplicate and write the draft, which comes back into the composer: the agent never opens the issue. When glab or gh cannot open it, the forge's new issue page opens filled in. A draft is kept until it is sent.

**Settings › General › Feedback** lists where feedback goes and the issues opened from Prism. With **Follow my requests**, their state is read again with the updates: a closed one shows in the status bar, and a release whose notes name it (`#214`) says *Brings your request* in Updates. **Labels** gives each kind (Feature, Bug, Idea) its label.

[Open Settings › General › Feedback](prism:settings/feedback)

## Cleanup
**Settings › General › Cleanup** says what you really use. Prism counts on this machine how much each feature is used — a block when a page showing it comes up, an agent action when it runs, a palette entry when it is chosen, the Agents view, a quick answer, a thread, a page swipe — in the profile's `usage.json`: nothing leaves the machine. Once the counts cover 30 days (the page says how many until then), **On, never used** lists the features switched on that nothing used over the last 30 days: **Turn off** writes their switch off like any field (saved with `⌘S`), **Keep** (click twice) takes the line off for good. **Most used** lists what you use most, and **Different from default** the keys your `config.toml` sets to another value than their default, each with **Reset** (the pack's value, else the default, applies), the rest in the **TOML** panel. **Hide turned-off features in Settings** (`[cleanup] hide_off`) takes the features switched off out of the tree; a search still finds them.

[Open Settings › General › Cleanup](prism:settings/cleanup)

## Tooltips
Prism shows its own tooltips, in the theme's colours, with shortcuts as keys (`Only mine` `m`). Under **Settings › Interface › Appearance**, **Tooltips** sets the delay before one shows (moving to the next one shows it at once), or switches back to the system's.

## Where the alert thresholds live
Every threshold behind an **Alerts** line or a badge is in **Settings › Interface › Thresholds** (`[alerts]`), one per rule: a branch behind its base, a job waiting for a runner, a review waiting for you, an idle ticket, a Claude session waiting, ArgoCD out of sync, the meeting reminder, a worktree in use, the data pipeline thresholds and the large MR size. They all apply as soon as you save.

[Open Settings › Interface › Thresholds](prism:settings/alerts)

## Claude usage and the status bar
The status bar along the bottom of the window, its zones and how to arrange it are in [Pages, blocks and layout](prism:help/pages).

The **Claude usage** block shows your plan's 5-hour window and week, with the reset time. It uses the token Claude Code keeps in the system keychain. When that token has expired, **Settings › Agents › Agent CLI › Claude Code › Refresh the token** (`[agents.claude] refresh_token`, on by default) lets Prism run `claude doctor`, which renews it without calling the model, at most every 15 minutes.
