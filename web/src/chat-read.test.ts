import { describe, expect, it } from 'vitest'
import type { ConversationEntry, ConversationTurn } from './agents.svelte'
import { lastRead, markOf, newFrom, noteRead } from './chat-read'

const text = (s: string) => ({ type: 'text', text: s }) as ConversationEntry
const reminder = { type: 'reminder', source: 'harness', text: 'r' } as ConversationEntry
const turn = (n: number, entries: ConversationEntry[], prompt = `p${n}`) => ({ n, at: `2027-01-01T10:${String(n).padStart(2, '0')}:00Z`, prompt, entries }) as unknown as ConversationTurn
const shows = (_: ConversationTurn, e: ConversationEntry[]) => e.some((x) => x.type !== 'reminder')

describe('newFrom', () => {
  const read = [turn(1, [text('a')]), turn(2, [text('b'), text('c')])]
  it('says nothing when all is read, or nothing ever was', () => {
    expect(newFrom(read, markOf(read), shows)).toBeNull()
    expect(newFrom(read, null, shows)).toBeNull()
    expect(markOf([])).toBeNull()
  })
  it('starts at the entry written since, in the turn read last', () => {
    expect(newFrom([read[0], turn(2, [text('b'), text('c'), text('d')])], markOf(read), shows)).toEqual({ n: 2, from: 2 })
    // Only its prompt was read.
    expect(newFrom([turn(1, [text('a')])], markOf([turn(1, [])]), shows)).toEqual({ n: 1, from: 0 })
  })
  it('starts at the turn sent since; what never shows is not new', () => {
    expect(newFrom([...read, turn(3, [])], markOf(read), shows)).toEqual({ n: 3, from: null })
    const quiet = turn(2, [text('b'), text('c'), reminder])
    expect(newFrom([read[0], quiet], markOf(read), shows)).toBeNull()
    expect(newFrom([read[0], quiet, turn(3, [reminder], ''), turn(4, [text('e')], '')], markOf(read), shows)).toEqual({ n: 4, from: null })
  })
  it('finds its turn by its time: numbers shift, and it may be out of the page', () => {
    const shifted = [{ ...read[1], n: 12 }, { ...turn(3, [text('x')]), n: 13 }]
    expect(newFrom(shifted, markOf(read), shows)).toEqual({ n: 13, from: null })
    expect(newFrom([turn(8, [text('x')]), turn(9, [])], markOf(read), shows)).toEqual({ n: 8, from: null })
  })
})

describe('noteRead', () => {
  it('keeps how far each was read', () => {
    expect(lastRead('a')).toBeNull()
    noteRead('a', { turn: 't', entries: 2 })
    noteRead('a', { turn: 't', entries: 3 })
    expect(lastRead('a')).toEqual({ turn: 't', entries: 3 })
  })
})
