//! Tickets and logged time, whatever the tracker.


use super::State;

use crate::collectors::time::NewEntry;

use crate::app::AppState;

use super::Cmd;

/// A Kanban board found in a repository's clone (`obsidian_repo_boards`).
#[derive(serde::Serialize)]
pub struct RepoBoard {
    pub repo: String,
    pub path: String,
}

/// Settings › Work › Tracker › Obsidian: the Kanban boards of the repositories' clones, to add as boards read
/// with the code (`[[obsidian.boards]] in_repo`).
#[prism_macros::command]
pub async fn obsidian_repo_boards() -> Cmd<Vec<RepoBoard>> {
    let cfg = crate::config::load(&crate::config_path())?;
    let clones: Vec<(String, std::path::PathBuf)> = cfg.repositories().into_iter().filter_map(|r| Some((r.name, r.path?))).filter(|(_, p)| p.is_dir()).collect();
    let found = tokio::task::spawn_blocking(move || {
        clones.into_iter().flat_map(|(repo, clone)| crate::collectors::obsidian::kanban_files(&clone).into_iter().map(move |path| RepoBoard { repo: repo.clone(), path })).collect()
    })
    .await
    .map_err(anyhow::Error::from)?;
    Ok(found)
}

/// ClickUp time entry. Only the app's webview can call it: no more open HTTP port.
#[prism_macros::command]
pub async fn log_time(state: State<'_, AppState>, entry: NewEntry) -> Cmd {
    state.time.log(entry).await.map_err(Into::into)
}

/// My sprint: the current sprint's retro (`crate::retro`), its Markdown with the points the window
/// has; none without a sprint that has a start date.
#[prism_macros::command(async)]
pub fn retro_get(state: State<'_, AppState>, points: Option<Vec<crate::blocks::trail::retro::RetroPoint>>) -> Cmd<Option<crate::blocks::trail::retro::Retro>> {
    Ok(crate::retro::current(&state.hub, &state.store, points))
}

/// My sprint shown: its figures kept to compare the next sprints with; `history`, the window's former
/// pref, moved into the store when it has none. The demo keeps nothing.
#[prism_macros::command]
pub fn retro_keep(state: State<'_, AppState>, history: Option<Vec<crate::blocks::trail::retro::RetroSummary>>) -> Cmd {
    if crate::demo::active() {
        return Ok(());
    }
    crate::retro::keep(&state.hub, &state.store, history).map_err(Into::into)
}

/// Content of a ticket (description, subtasks, comments), read when its preview opens.
#[prism_macros::command]
pub async fn get_ticket(state: State<'_, AppState>, id: String) -> Cmd<crate::collectors::task_view::TaskView> {
    if crate::demo::active() {
        return crate::demo::details::ticket(&state.hub.subscribe().borrow(), &id).map_err(Into::into);
    }
    tracing::debug!("front: ticket {id}");
    state.tracker().ticket(&id).await.map_err(Into::into)
}

/// The tickets whose id or name has every word of `query`, beyond the ones the window shows (the palette).
#[prism_macros::command]
pub async fn search_tickets(state: State<'_, AppState>, query: String) -> Cmd<Vec<crate::state::Ticket>> {
    if crate::demo::active() {
        return Ok(crate::demo::details::search_tickets(&state.hub.subscribe().borrow(), &query));
    }
    state.tracker().search(&query).await.inspect_err(|e| tracing::warn!("tracker: search: {e:#}")).map_err(Into::into)
}

/// A ticket's commits in the local clones (the ticket panel): named in their message, or on its branches.
#[prism_macros::command]
pub async fn ticket_commits(state: State<'_, AppState>, id: String) -> Cmd<Vec<crate::collectors::ticket_commits::TicketCommit>> {
    if crate::demo::active() {
        return Ok(crate::demo::details::ticket_commits(&id));
    }
    let repos = state.hub.subscribe().borrow().repos.clone();
    Ok(crate::collectors::ticket_commits::read(&repos, &id).await)
}

/// Image of a ticket (attachment, description image), as a `data:` URL.
#[prism_macros::command]
pub async fn ticket_image(state: State<'_, AppState>, url: String) -> Cmd<String> {
    state.tracker().image(&url).await.map_err(Into::into)
}

/// Status change of a ticket, from its preview.
#[prism_macros::command]
pub async fn set_ticket_status(state: State<'_, AppState>, task_id: String, status: String) -> Cmd {
    // Written down too: the window's message about it goes by.
    state.tracker().set_status(&state.hub, &task_id, &status).await.inspect_err(|e| tracing::warn!("tracker: {task_id} → {status}: {e:#}")).map_err(Into::into)
}

/// Assign a ticket to me, or remove me from it, from a board.
#[prism_macros::command]
pub async fn set_ticket_mine(state: State<'_, AppState>, task_id: String, assign: bool) -> Cmd {
    state.tracker().set_mine(&state.hub, &task_id, assign).await.inspect_err(|e| tracing::warn!("tracker: {task_id} {}: {e:#}", if assign { "assign me" } else { "unassign me" })).map_err(Into::into)
}

/// Priority of a ticket (`urgent`, `high`, `normal`, `low`, or none).
#[prism_macros::command]
pub async fn set_ticket_priority(state: State<'_, AppState>, task_id: String, priority: Option<crate::state::Priority>) -> Cmd {
    state.tracker().set_priority(&state.hub, &task_id, priority).await.map_err(Into::into)
}

/// A ticket's estimate in hours (`null`: cleared): the tracker's own (`field` `null`) or a custom field.
#[prism_macros::command]
pub async fn set_ticket_estimate(state: State<'_, AppState>, task_id: String, field: Option<String>, hours: Option<f64>) -> Cmd {
    state.tracker().set_estimate(&state.hub, &task_id, field.as_deref(), hours).await.map_err(Into::into)
}

/// Comment on a ticket, from its preview.
#[prism_macros::command]
pub async fn add_ticket_comment(state: State<'_, AppState>, task_id: String, text: String, mentions: Option<Vec<crate::collectors::task_view::Mention>>) -> Cmd {
    state.tracker().add_comment(&state.hub, &task_id, &text, &mentions.unwrap_or_default()).await.map_err(Into::into)
}

/// Who can be mentioned in a comment on the tickets of a list (`@`).
#[prism_macros::command]
pub async fn ticket_members(state: State<'_, AppState>, list: String) -> Cmd<Vec<crate::state::Person>> {
    if crate::demo::active() {
        return Ok(crate::demo::details::ticket_members());
    }
    state.tracker().members(&list).await.map_err(Into::into)
}

/// A new ticket on one of the sprint's boards, its description in Markdown, assigned to me if
/// asked; returns its key, to open it.
#[prism_macros::command]
pub async fn create_ticket(state: State<'_, AppState>, board: String, status: String, title: String, description: Option<String>, assign_me: Option<bool>) -> Cmd<String> {
    let new = crate::collectors::tracker::NewTicket { board, status, title, description: description.unwrap_or_default(), assign_me: assign_me.unwrap_or(false) };
    state.tracker().create(&state.hub, &new).await.map_err(Into::into)
}

/// Edit of one of my comments on a ticket.
#[prism_macros::command]
pub async fn edit_ticket_comment(state: State<'_, AppState>, task_id: String, comment: String, text: String, mentions: Option<Vec<crate::collectors::task_view::Mention>>) -> Cmd {
    state.tracker().edit_comment(&state.hub, &task_id, &comment, &text, &mentions.unwrap_or_default()).await.map_err(Into::into)
}

/// Immediate reread of the tracker (lists, sprint, slow queues), replying when it is done.
#[prism_macros::command]
pub async fn refresh_tickets(state: State<'_, AppState>) -> Cmd {
    if crate::demo::active() {
        return Ok(());
    }
    state.tracker().refresh().await.map_err(Into::into)
}

/// Adds a ticket to the current sprint, in addition to its list, from "To pick".
#[prism_macros::command]
pub async fn add_to_sprint(state: State<'_, AppState>, task_id: String) -> Cmd {
    state.tracker().add_to_sprint(&state.hub, &task_id).await.map_err(Into::into)
}

/// Edit of a ClickUp time entry displayed by Prism (ticket, start, duration, description).
#[prism_macros::command]
pub async fn update_time(state: State<'_, AppState>, id: String, entry: NewEntry) -> Cmd {
    state.time.update(&id, entry).await.map_err(Into::into)
}

/// Deletes a time entry displayed by Prism.
#[prism_macros::command]
pub async fn delete_time(state: State<'_, AppState>, id: String) -> Cmd {
    state.time.delete(&id).await.map_err(Into::into)
}
