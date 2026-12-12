---
title: Pages, blocks and layout
group: Start
related: welcome, settings, keyboard, ref-blocks
---
Prism shows everything as blocks arranged on pages. This guide explains how to choose your pages, rearrange their blocks, and use the controls shared by every page: the filter, Mine, the date picker and the status bar.

## Pages of the rail
Each icon of the rail on the left is a page; `⌘1` to `⌘9` (or `1` to `9`, and `gt` / `gT`) switch between them. The pages are stacked in the rail's order: going to another one slides the screen up or down to it (at once when animations are off or macOS reduces motion), and Agents, Settings and Help come in from the right. On a trackpad, two fingers up or down over the rail go to the next or previous page; over the page itself, they only scroll. Settings › Interface › Appearance › **Swipe between pages** (`[appearance] page_swipe`, on by default) turns the gesture off. Without any setting, Prism shows one empty **Dashboard**: fill it with **+ Block** in Edit layout, or pick a template in the pages wizard.

A page icon can carry a badge: a red dot when a runner is down, the number of stale worktrees, or the number of broken data pipelines, whichever page hosts the matching block. The **Agents** icon shows how many agents wait for you.

## Choosing your pages
![The pages wizard: the starter pack's Developer template and the pages it creates](images/wizard.webp)

The pages wizard opens on its own the first time, when no pages are configured. Its templates come from your packs: your team's pack brings those of its roles (Developer, Product, Data…). Without any, the wizard offers to import **Prism's starter pack**, which brings the **Developer** template: tickets, merge requests, worktrees and agents. It is a pack like any other afterwards, in **Settings › General › Packs** (or `prism pack import prism:starter` from a terminal).

The wizard goes in five steps, each started from what this machine already has: **Forge** (glab or gh installed, and whom they are signed in as: *signed in as …*, or the login command to run; or no forge), **Agents** (the agent CLIs found in the PATH, with their path and version, the first ticked being the default; a link to install one that is missing), **Repositories** (the git repositories of your working folders and of `~/Development`, `~/src`, `~/code`…, those of the chosen forge ticked: written as `[[repos]]` with their MRs and worktrees, and their folder as a working folder when you have none), **Tickets** (ClickUp, Jira, Obsidian, or no tracker: the tickets then come from your merge request titles and branches) and **Your page** (the template, and **Read my macOS Calendar**, macOS only). Nothing is searched until the wizard opens, no token is read, and only *signed in as …* reaches the window. **Check again** looks once more, after a `gh auth login` say. **Skip** passes over a step: the config keeps what it says for it. Under each step, **Your first page** shows the blocks as they come; the last one shows the pages, without the blocks whose source is missing (no forge signed in, no repository, no agent CLI or tmux, no tracker, no kubectl context), listed apart as **Left out**: no block empty and in error on the first day, **+ Block** adds one once its source is set. **Start** writes the pages to `config.toml` together with the steps' choices; **Open the demo** opens the demo profile in its own Prism, next to this one, to see Prism filled before connecting anything.

[Open the pages wizard](prism:wizard)

You can also edit pages one by one in **Settings › Interface › Pages** (the `[[views]]` table): a name, an icon, a color, and the blocks of each column, written as one string per column, such as `todo sessions notes`. **Start from a template…** opens the pages wizard. Pages apply as soon as you save.

## Rearranging a page
![Edit layout: each block gets its handle and controls; + Block, + Column, + Band and Reset in the header](images/edit-layout.webp)


1. Click **Edit layout** in the header.
2. Drag a block by its handle to another place or another column.
3. Click **+ Block** to add a block. The menu groups them by what they are about (Overview, Tickets, Code & agents, CI & delivery, Security, Infra, Data, Custom, Fun); hovering one shows its help and a live preview; a block can appear on several pages.
4. Click **+ Column** to add a column (four at most), or **×** on a block to remove it from this page.
5. Click **Done**, or press `Esc`. Empty columns are removed.

The blocks are written to `config.toml` as you go, in the page's **Blocks by column** (Settings › Interface › Pages), with the page's Id, so renaming or moving a page keeps its layout. **Reset** brings the page back to equal sizes and normal blocks; its blocks stay. **Pages…** jumps to Settings › Interface › Pages, the whole table. Columns and blocks resize with the mouse; double-click a handle to go back to the default proportions.

> [!TIP]
> Renaming a page in Settings › Interface › Pages keeps its layout as long as its **Id** stays the same.

## Managing pages from the rail
Right-click a page in the rail (or its **⋯** in Edit layout) for its menu:

- **Rename** (`F2` for the page shown): type the name in place, `Enter` keeps it, `Esc` leaves it as it was.
- **Icon and color…**: a grid of icons and colors, seen in the rail and the header as you pick; `Enter`, **Done** or a click elsewhere keeps them, `Esc` puts them back.
- **Duplicate**: a copy after it, with its sizes and its blocks' states.
- **Move up** and **Move down**; or drag the page along the rail.
- **Edit layout**, on that page.
- **Hide**: the page leaves the rail without being deleted. **Hidden pages**, at the bottom of the rail, lists them; a click puts one back.
- **Delete** (click twice): **Undo** in the message that follows puts it back for a few seconds. The last page cannot be deleted.

In Edit layout, **+ Page** under the rail's pages adds one after the page shown: an empty page, a copy of this one, or a page of your packs' templates. It opens in Edit layout, its name ready to be typed. In the header, the page's icon and name change in place too.

Everything is written to `[[views]]` in `config.toml`, as Settings › Interface › Pages does; a page keeps its **Id** when renamed, and with it its layout.

### Pages of a pack
A pack can bring pages. They carry a **pack** mark in Edit layout and in their menu, and keep up with the pack: in `config.toml`, such a page is a row with its `id` alone (and `hidden` when hidden). Renaming it, changing its icon, color or blocks writes it whole: it no longer follows the pack, and Prism says so with **Undo**. Its menu then offers **Back to the pack's page**. A hidden pack page stays up to date.

## Block controls
Hover a block's title to reveal its controls:

- **?** explains the block: what it is for, what you see, where its data comes from, and **Read the guide →** for the full story.
- Three size buttons: **Normal**, **Short** (a few lines: just your MRs and reviews, the current meeting and the next one…) and **Collapsed** (title only). Normal blocks share the remaining height. On the keyboard: `za` collapses, `zs` switches to short.
- **Zoom** enlarges the block to the whole page (`zz`); `Esc` restores it.

## Table columns
In a table (Environments, Worktrees, the week of Time logged), drag the right edge of a column's header to make it wider or narrower; the other columns keep their width. Double-click the edge to give the table back its automatic widths. Each table remembers its widths, on this computer.

## Filter and Mine
The filter in the header (`/` to go there, `Esc` to clear) accepts a ticket id, an MR number such as `!1957`, or any text. It follows the links between tickets, MRs, branches and sessions, and applies to every block, Alerts included. It stays as long as the window is open.

**Mine** (`m`) keeps only your MRs (as author) and your tickets (as assignee), with their pipelines and jobs. Claude sessions, the `main` and `release/*` pipelines, and the infra, CI, Claude and review alerts stay visible. Mine combines with the filter.

## The date picker
The ‹ day › picker in the header chooses the day you look at: it drives time entries, the merged MRs section and the agenda. ‹ and › step a day; a click on the day opens a calendar of the month (`←` `→` `↑` `↓` move in it, `Enter` picks, `Esc` closes). **Today** comes back to the current day. The rest of the dashboard always shows the current state.

## The status bar
The line at the bottom of the window is shared by every page. By default it is balanced in three zones, each item shown when it has something to say: on the left what waits for you — the agents waiting (a click opens the Agents view on the first one), your running or failed pipeline (failed, its failing job's logs; running, its MR), the next meeting —, lightly tinted; then your work, the **Repos** menu and the sprint day; on the right the computer: plan usage, **Prism** and the clock (the time, handy in full screen; the date on hover). Most items open what they describe in one click.

**Prism** is one dot and a few words for Prism itself: green when all is well, amber for a warning or something to update, red for an error. A click lists what is there: a new Prism (Settings › General › Updates), packs or modules changed at their source (Settings › General › Packs), and its problems ([Settings and config.toml](prism:help/settings) says what they are).

Every other item is hidden until you show it: reminders, the digest, routines to review, Prism MCP, What waits for you, other profiles and computers, open shells, In passing, the audio player, feedback, the connection dot, and the blocks' own (the Pet, CPU and RAM, Sound, service incidents, custom blocks). When the window is too narrow, the least needed items move into a **⋯** at the end of the bar; what waits for you never does.

> [!NOTE]
> Right-click the status bar to choose which items it shows, or **Customize…** to arrange them: drag them along the bar, the orange line parting left from right, or into the tray above to hide them. The order is saved as `[appearance] statusbar`, the hidden items as `statusbar_hidden` (Settings › Interface › Appearance); **Default order** goes back to the default bar. A config that already sets either keeps its bar as written; the former `update`, `packs` and `problems` read as **Prism**.

## On half a screen
Prism fits half a screen, next to an editor or a browser: the window goes down to 640 × 480 px. Under 1,200 px wide, it lays itself out for the room it has rather than squeezing:

- the rail shows its icons alone, their names in their tooltips;
- a page's blocks go one under the other, the page scrolling;
- a header or a bar keeps its main actions on one line, and moves the others into its **⋯**, measured as it goes: widen the window and they come back. The status bar does the same, its least needed items first;
- the Agents view shows one agent at a time, its terminal or its Chat the whole width: its list is a drawer (the button at the start of its header, or `⌘B`), closed once an agent is picked; its side panel opens over the terminal (**Terminal** or **Chat** goes back), its tabs a selector in the **⋯** when they no longer fit; agents side by side wait for a wider window.

Under 720 px, the drawers and dialogs take the whole width. A block follows its own width rather than the window's: narrow in a wide page, it behaves as on half a screen. The window zoom (`⌘+` / `⌘-`) changes the room too: at 125 %, a 1,440 px window lays out as a 1,150 px one.

## Custom blocks
A block of your own, without Rust nor Svelte: a command, or a script written in `config.toml`, that prints JSON. Declare it in **Settings › Interface › Custom blocks** (or `[[custom_blocks]]`): **Command** runs a program with its arguments as given, never through a shell; **Script** holds the program itself, in the Files tab's editor, run by its shebang (bash, python3, node, `uv run --script` with its dependencies; `/bin/sh` without one), with starting templates that already print valid JSON. **Run now** runs what you are editing, saved or not, and shows its output; **Write with an agent** opens the launcher with the contract and your description, and **Load the agent’s script** brings what it wrote into the editor.

Its output is one JSON object whose `kind` is `list` (title, sub, state `ok`/`warn`/`ko`, badge, link), `gauge` or `stats` (numbers with `warn`/`ko` thresholds, and a sparkline of their last values), `markdown`, or `table` (a click on a column sorts it); anything else shows as it is. Its `alerts` go to Alerts, one per `key`, and its `status` to the status bar; a failure, a timeout or JSON off the contract shows in **Problems** with the end of its error output. Each block is a page block of its own, `custom:<id>`, under **Custom** in **+ Block**; on the phone, they are all in the **Custom blocks** view (but those with `remote = false`).

Actions (`[[custom_blocks.actions]]`) put buttons on the lines they apply to (`when = "state != 'ok'"`): a command or a script run with the line as `PRISM_ITEM`, the block read again after, or an agent opened in the launcher with the line given as data. They come from the config only: a script's output never says what to run.

> [!WARNING]
> A custom block runs with your rights, at intervals, while nobody watches. One saved from Settings is trusted as saved; one added or changed anywhere else (an editor, an agent, a pack's update) waits for your trust: the block shows what changed and where it came from, and **Trust and run** (two clicks, on the computer only) lets it run. A pack's block keeps its trusted version running meanwhile; a phone can remove a block waiting, never trust it. Secrets go by reference (`env = { TOKEN = "keychain:<service>" }`), never in clear.

## On the phone

The phone remote shows one block at a time, whatever your pages hold: every block of Prism, and a pack's, is a view. Four are bottom tabs (`[remote] tabs`, by default home, assistant, mrs, agents — tickets when the assistant is off); the others are under **More**, by group as in **+ Block**. It opens on **Home**: the agents waiting for an answer, the MRs that need you, your tickets in progress, the next meeting, and the most serious alerts, each opening its own view. A few views gather blocks: **Tickets** (sprint and to pick), **CI · Delivery** (CI health and the delivery blocks), **Infra** (pods, environments, vulnerabilities). A block off on the computer is left out. The blocks' filters, sorts and groupings (an MR filter, a ticket list's status, person, grouping and sort, the agents' filter…) are the same on the computer and on the phone: changed on one, the other shows them the next time the block opens. Tabs, folds and widths stay each screen's. From a phone, this needs its actions on (Settings › Remote).

[Read: Settings and config.toml](prism:help/settings)
