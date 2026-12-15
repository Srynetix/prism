import { live } from './live.svelte'
import { setPref } from './layout.svelte'
import { FAVORITES, GONE_MS, favoriteIds, isArchived, setArchived } from './agent-archive.svelte'
import type { SessionStatus, Snapshot } from './types'

/**
 * Agents and Claude Desktop sessions in favorites: a « Favorites » group at the head of the lists
 * (the Agents view whatever its grouping, the phone's Agents), whatever their state — working,
 * waiting, read, finished. A favorite is never archived: making one unarchives it, archiving it
 * takes it out of the favorites (`agent-archive.svelte.ts`). Shared computer ↔ phone (`agents.favorites`).
 */

/** What a favorite needs: an agent or a Desktop session. */
interface Favorable {
  id: string
  status: SessionStatus
  last_activity: string | null
  needs_action?: string | null
  launch?: { from?: string | null } | null
}

export const isFavorite = (x: { id: string }) => favoriteIds().includes(x.id)

export function setFavorite(x: Favorable, on: boolean) {
  const rest = favoriteIds().filter((id) => id !== x.id)
  if (on && isArchived(x)) setArchived(x, false)
  setPref(FAVORITES, on ? [...rest, x.id] : rest)
}

/** Since when each favorite is seen in neither list (this window only). */
const missing = new Map<string, number>()

/**
 * The favorites to forget at `now`: those gone from both lists (closed, a Desktop session
 * deleted) for `GONE_MS` without a break, counted only while Claude Desktop's sessions read
 * (`answered`, no error), as the archived ones: a reload or a failing source empties a list for a while.
 */
export function favoritesGone(s: Pick<Snapshot, 'agents' | 'sessions' | 'answered' | 'errors'>, ids: string[], now: number): string[] {
  const here = new Set([...(s.agents ?? []), ...(s.sessions ?? [])].map((x) => x.id))
  const listed = (s.answered ?? []).includes('sessions') && !s.errors?.sessions
  const out: string[] = []
  for (const id of ids) {
    if (here.has(id) || !listed) {
      missing.delete(id)
      continue
    }
    const since = missing.get(id) ?? now
    missing.set(id, since)
    if (now - since >= GONE_MS) {
      missing.delete(id)
      out.push(id)
    }
  }
  for (const id of missing.keys()) if (!ids.includes(id)) missing.delete(id)
  return out
}

$effect.root(() => {
  $effect(() => {
    const s = live.snapshot
    const ids = favoriteIds()
    if (!s || !ids.length) return
    const gone = favoritesGone(s, ids, Date.now())
    if (gone.length) setPref(FAVORITES, ids.filter((id) => !gone.includes(id)))
  })
})
