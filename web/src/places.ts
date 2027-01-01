/**
 * The folders an agent works in (`Agent.places`: its own first, then the repositories and worktrees
 * linked to it or touched by its tools) and the one its side panel reads. A folder is named by a
 * *ref*: the agent's id alone for its own folder, `<id>@<path>` for another. What is kept per
 * folder (open files, review notes) is kept by ref; the core gets the two apart (`at`).
 *
 * The panel reads any other clone or worktree Prism follows too (`otherPlaces`), picked by hand.
 */
import { agentRepo } from './repositories'
import type { Agent, Snapshot } from './types'
import type { AgentPlace } from './bindings/AgentPlace'

export const folderRef = (id: string, place?: string | null) => (place ? `${id}@${place}` : id)
/** The agent of a ref (an id holds no `@`). */
export const agentOf = (ref: string) => (ref.includes('@') ? ref.slice(0, ref.indexOf('@')) : ref)
/** The folder of a ref; null: the agent's own. */
export const placeOf = (ref: string): string | null => (ref.includes('@') ? ref.slice(ref.indexOf('@') + 1) : null)
/** A ref as the commands take it. */
export const at = (ref: string): { id: string; place?: string } => {
  const place = placeOf(ref)
  return place ? { id: agentOf(ref), place } : { id: ref }
}
/** A file of the folder as the agent is told about it: whole, out of its own folder. */
export const pathIn = (ref: string, path: string) => {
  const place = placeOf(ref)
  return place ? `${place}/${path}` : path
}

export const placesOf = (a: Agent): AgentPlace[] => a.places ?? []
/** Where it works now, when that is not its own folder. */
export const elsewhere = (a: Agent): AgentPlace | null => placesOf(a).slice(1).find((p) => p.active) ?? null

const base = (path: string) => path.split('/').filter(Boolean).pop() ?? path

/** `placesOf`, its own folder alone when it has no other. */
export function placesHere(a: Agent, s: Snapshot | null): AgentPlace[] {
  if (a.places?.length) return a.places
  const path = a.worktree ?? a.cwd
  return [{ path, repo: agentRepo(a, s) ?? base(path), branch: a.branch, active: true, known: true }]
}

/** The clones and worktrees Prism follows that are not in `places`, by repository, those of `places` first. */
export function otherPlaces(places: AgentPlace[], s: Snapshot | null): AgentPlace[] {
  const worktrees = (s?.worktrees ?? []).filter((w) => !w.prunable).map((w) => ({ path: w.path, repo: w.repo, branch: w.branch }))
  const clones = (s?.repos ?? []).map((r) => ({ path: r.path, repo: r.name, branch: worktrees.find((w) => w.path === r.path)?.branch ?? null }))
  const seen = new Set(places.map((p) => p.path))
  const others = [...clones, ...worktrees].filter((p) => !seen.has(p.path) && seen.add(p.path))
  const here = (repo: string) => Number(places.some((p) => p.repo === repo))
  return others.map((p) => ({ ...p, active: false, known: true })).sort((a, b) => here(b.repo) - here(a.repo) || a.repo.localeCompare(b.repo))
}

/** A folder in words: `repo · branch`, its name without a branch. */
export const placeName = (p: AgentPlace) => `${p.repo}${p.branch ? ` · ${p.branch}` : base(p.path) === p.repo ? '' : ` · ${base(p.path)}`}`

/**
 * The folder its panel shows: the one pinned while it is still there and read, else the one it
 * works in, else (one Prism does not know) its own. Null: its own. `others`: those it may be pinned
 * on besides.
 */
export function shownPlace(places: AgentPlace[], pinned: string | null, others: AgentPlace[] = []): string | null {
  const reads = (p: AgentPlace | undefined) => p?.known
  const pin = pinned === null ? undefined : [...places, ...others].find((p) => p.path === pinned)
  const shown = reads(pin) ? pin : places.find((p) => p.active && p.known)
  return shown && shown !== places[0] ? shown.path : null
}
