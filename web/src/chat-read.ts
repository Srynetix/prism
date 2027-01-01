import type { ConversationEntry, ConversationTurn } from './agents.svelte'

/**
 * How far each agent's Chat was read, here (this window, this phone): its last turn and how many
 * of its entries, when its end was last in sight. What came since goes under a « New » line.
 * Times and counts only, no word of the conversation; the chats read last, for a month.
 */
export interface ReadMark {
  /** The turn: when it was sent (its number shifts as a long session is read further back). */
  turn: string
  entries: number
}

const KEY = 'prism.chat-read'
const KEPT = 30 * 24 * 3600_000
const MAX = 200

type Stored = Record<string, ReadMark & { on: number }>
let marks: Stored | undefined

function all(): Stored {
  if (marks) return marks
  marks = {}
  try {
    const v: unknown = JSON.parse(localStorage.getItem(KEY) ?? '{}')
    for (const [id, m] of Object.entries((v ?? {}) as Record<string, Partial<Stored[string]> | null>)) {
      if (typeof m?.turn === 'string' && typeof m.entries === 'number' && typeof m.on === 'number' && Date.now() - m.on < KEPT) marks[id] = { turn: m.turn, entries: m.entries, on: m.on }
    }
  } catch {
    // Storage unavailable, or not ours: nothing read yet.
  }
  return marks
}

export function lastRead(id: string): ReadMark | null {
  const m = all()[id]
  return m ? { turn: m.turn, entries: m.entries } : null
}

export function noteRead(id: string, mark: ReadMark) {
  const was = all()[id]
  if (was?.turn === mark.turn && was.entries === mark.entries) return
  all()[id] = { ...mark, on: Date.now() }
  marks = Object.fromEntries(Object.entries(all()).sort((a, b) => b[1].on - a[1].on).slice(0, MAX))
  try {
    localStorage.setItem(KEY, JSON.stringify(marks))
  } catch {
    // Storage unavailable: kept for this run only.
  }
}

const keyOf = (t: Pick<ConversationTurn, 'at' | 'n'>) => t.at ?? `#${t.n}`

/** All of it read. */
export function markOf(turns: ConversationTurn[]): ReadMark | null {
  const last = turns.at(-1)
  return last ? { turn: keyOf(last), entries: last.entries.length } : null
}

/**
 * Where what came after `mark` starts: a turn, whole (`from` null), or from one of its entries on.
 * `shows`: whether entries have something to show (a reminder left out is nothing new). None when
 * there is nothing new, or nothing was read before (a Chat opened for the first time).
 */
export function newFrom(turns: ConversationTurn[], mark: ReadMark | null, shows: (turn: ConversationTurn, entries: ConversationEntry[]) => boolean): { n: number; from: number | null } | null {
  if (!mark) return null
  let i = turns.findIndex((t) => keyOf(t) === mark.turn)
  if (i >= 0) {
    const t = turns[i]
    if (shows(t, t.entries.slice(mark.entries))) return { n: t.n, from: mark.entries }
    i++
  } else {
    // Read too far back to be here: the first one sent since.
    const read = Date.parse(mark.turn)
    i = turns.findIndex((t) => !!t.at && Date.parse(t.at) > read)
    if (i < 0) return null
  }
  const next = turns.slice(i).find((t) => !!t.prompt.trim() || shows(t, t.entries))
  return next ? { n: next.n, from: null } : null
}
