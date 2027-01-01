/**
 * The folders an agent works in (`Agent.places`: its own first, then the repositories and worktrees
 * linked to it or touched by its tools) and the one its side panel reads. A folder is named by a
 * *ref*: the agent's id alone for its own folder, `<id>@<path>` for another. What is kept per
 * folder (open files, review notes) is kept by ref; the core gets the two apart (`at`).
 */
import type { Agent } from './types'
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

/**
 * The folder its panel shows: the one pinned while it is still there and read, else the one it
 * works in, else (one Prism does not know) its own. Null: its own.
 */
export function shownPlace(places: AgentPlace[], pinned: string | null): string | null {
  const reads = (p: AgentPlace | undefined) => p?.known
  const pin = pinned === null ? undefined : places.find((p) => p.path === pinned)
  const shown = reads(pin) ? pin : places.find((p) => p.active && p.known)
  return shown && shown !== places[0] ? shown.path : null
}
