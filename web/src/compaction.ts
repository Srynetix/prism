import type { Agent, ContextUse } from './types'

/** How full a context is, against the point where its CLI compacts it on its own, or its window. */
export type Fullness = {
  /** Its share of the whole window, 0 to 1 (0: window unknown). */
  share: number
  /** Where on the window the compaction comes, 0 to 1; none: off, unknown, or at its very end. */
  mark: number | null
  /** The tokens left before the compaction, else before the window's end. */
  left: number
  /** The size it is compacted at; none: off or unknown. */
  at: number | null
  level: 'ok' | 'warn' | 'ko'
}

export function fullness(c: ContextUse): Fullness {
  const at = c.compaction?.at ?? null
  const limit = at ?? c.size ?? 0
  const near = limit ? c.used / limit : 0
  return {
    share: c.size ? Math.min(1, c.used / c.size) : 0,
    mark: at && c.size && at < c.size ? at / c.size : null,
    left: Math.max(0, limit - c.used),
    at,
    level: near >= 0.85 ? 'ko' : near >= 0.7 ? 'warn' : 'ok',
  }
}

/** Past its time by this much, the computer slept or the CLI kept it: nothing to count down to. */
const LATE_MS = 3 * 60_000

/**
 * The minutes before an agent left at its prompt is compacted for being idle; none: it works,
 * waits on a permission, is over, or is too small for it.
 */
export function idleMinutes(a: Pick<Agent, 'context' | 'state' | 'status'>, now: number): number | null {
  const at = a.context?.compaction?.idle_at
  if (!at || a.state !== 'running' || a.status === 'running' || a.status === 'waiting_tool') return null
  const ms = Date.parse(at) - now
  return ms < -LATE_MS ? null : Math.max(1, Math.ceil(ms / 60_000))
}
