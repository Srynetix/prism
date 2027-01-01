import { describe, expect, it } from 'vitest'
import type { ConversationTool, ConversationTurn } from '../../agents.svelte'
import { fromPrism, matches, promptImages, proposalCard, publishedCards, pushedOut, segments, silentReply, summarize, sumSteps } from './turns'

const tool = (t: Partial<ConversationTool>) => ({ type: 'tool' as const, tool: 'Edit', kind: 'write' as const, what: null, state: 'ok' as const, output: null, diff: [], added: 0, removed: 0, at: null, ms: null, ...t })

const turn: ConversationTurn = {
  n: 2,
  prompt: 'Round per line on credit notes',
  at: '2026-10-17T10:00:00Z',
  last: '2026-10-17T10:22:00Z',
  tokens: 0,
  cost: null,
  model: null,
  entries: [
    tool({ what: 'src/vat.ts', added: 3 }),
    tool({ tool: 'Bash', kind: 'command', what: 'npm test', state: 'failed' }),
    tool({ what: 'src/vat.ts', added: 1, removed: 2 }),
    tool({ tool: 'Bash', kind: 'command', what: 'npm test' }),
    { type: 'text', text: '## **Done**\n\nAll **green** now.' },
  ],
}

describe('turns', () => {
  it('sums a turn up', () => {
    expect(summarize(turn)).toEqual({ files: [{ path: 'src/vat.ts', added: 4, removed: 2 }], commands: 2, failed: 1, ms: 22 * 60_000, last: 'Done' })
  })

  it('finds a turn by its prompt, its words or its tools', () => {
    expect(matches(turn, 'credit')).toBe(true)
    expect(matches(turn, 'GREEN vat.ts')).toBe(true)
    expect(matches(turn, 'credit pipeline')).toBe(false)
    expect(matches(turn, '  ')).toBe(true)
  })

  it('keeps an edit with its diff out of the folded steps', () => {
    const edit = tool({ what: 'src/vat.ts', diff: ['- a', '+ b'], added: 1, removed: 1 })
    const writing = tool({ what: 'src/vat.ts', diff: ['+ c'], added: 1, state: 'running' })
    const read = tool({ tool: 'Read', kind: 'read', what: 'src/vat.ts' })
    const segs = segments([read, read, edit, read, writing])
    expect(segs.map((s) => (s.type === 'steps' ? `steps ${s.from}:${s.entries.length}` : `one ${s.at}`))).toEqual(['steps 0:2', 'one 2', 'steps 3:2'])
  })

  it("shows a turn's last plan as its own, the earlier ones folded", () => {
    const todo = (status: 'pending' | 'completed') => tool({ tool: 'TodoWrite', kind: 'other', todos: [{ text: 'Fix', status }] })
    const first = todo('pending')
    const last = todo('completed')
    const read = tool({ tool: 'Read', kind: 'read', what: 'src/vat.ts' })
    const segs = segments([first, read, last, read])
    expect(segs.map((s) => (s.type === 'steps' ? `steps ${s.from}:${s.entries.length}` : `one ${s.at}`))).toEqual(['steps 0:2', 'one 2', 'steps 3:1'])
  })

  it('shows what it published as one card, at its last call of the turn', () => {
    const pub = (id: string) => tool({ tool: 'mcp__claude-artifacts__edit_version', kind: 'other', published: id })
    const [a, b, c] = [pub('c1'), pub('c2'), pub('c3')]
    const published = [{ kind: 'page' as const, calls: ['c1', 'c2'], changes: 1 }, { kind: 'doc' as const, calls: ['c3'], changes: 0 }]
    const cards = publishedCards([a, b, c], published)
    expect([...cards.keys()]).toEqual([b, c])
    const segs = segments([a, b, c], new Set(cards.keys()))
    expect(segs.map((s) => (s.type === 'steps' ? `steps ${s.from}:${s.entries.length}` : `one ${s.at}`))).toEqual(['steps 0:1', 'one 1', 'one 2'])
  })

  it('folds the steps between its words, a question apart', () => {
    const ask = tool({ tool: 'AskUserQuestion', kind: 'other', ask: { questions: [] } as never })
    const think = { type: 'thinking' as const, text: '', ms: null }
    const segs = segments([think, ...turn.entries.slice(0, 2), ask, turn.entries[3], turn.entries[4]])
    expect(segs.map((s) => (s.type === 'steps' ? `steps ${s.from}:${s.entries.length}` : `one ${s.at}`))).toEqual(['steps 0:3', 'one 3', 'steps 4:1', 'one 5'])
  })

  it('keeps a subagent out of the fold', () => {
    const agent = tool({ tool: 'Agent', kind: 'agent' })
    const segs = segments([turn.entries[0], agent, turn.entries[1], turn.entries[2]])
    expect(segs.map((s) => (s.type === 'steps' ? `steps ${s.from}:${s.entries.length}` : `one ${s.at}`))).toEqual(['steps 0:1', 'one 1', 'steps 2:2'])
  })

  it('finds a reminder’s words only when reminders are shown', () => {
    const reminded: ConversationTurn = { ...turn, entries: [tool({ tool: 'Read', kind: 'read', what: 'a.ts', reminders: ['consider malware'] }), { type: 'reminder', source: 'hook', text: 'worktree of SHOP-437' }] }
    expect([matches(reminded, 'malware'), matches(reminded, 'SHOP-437')]).toEqual([false, false])
    expect([matches(reminded, 'malware', true), matches(reminded, 'SHOP-437', true)]).toEqual([true, true])
  })

  it('keeps a reminder in the run of steps it came in, not counted', () => {
    const hook = { type: 'reminder' as const, source: 'hook' as const, text: 'context' }
    const segs = segments([hook, turn.entries[0], hook, turn.entries[1], hook])
    expect(segs.map((s) => (s.type === 'steps' ? `steps ${s.from}:${s.entries.length}` : `one ${s.at}`))).toEqual(['one 0', 'steps 1:4'])
    expect(sumSteps([turn.entries[0], hook, turn.entries[1]]).steps).toBe(2)
  })

  it('sums its steps up, each file once', () => {
    expect(sumSteps(turn.entries.slice(0, 4))).toEqual({ steps: 4, read: 0, edited: 1, added: 4, removed: 2, commands: 2, others: 0, failed: 1 })
  })
})

describe('promptImages', () => {
  it('takes the images out of the words', () => {
    expect(promptImages('@.prism/attach/shot.png It overflows, see @"/w/attach/My shot.jpg".')).toEqual({ text: 'It overflows, see .', images: ['.prism/attach/shot.png', '/w/attach/My shot.jpg'] })
  })
  it('leaves other mentions and addresses alone', () => {
    expect(promptImages('Read @src/a.ts and mail me@x.png')).toEqual({ text: 'Read @src/a.ts and mail me@x.png', images: [] })
  })
  it('takes images one space apart, as the Chat box writes them', () => {
    expect(promptImages('Look @.prism/attach/a.png @.prism/attach/b.jpg ')).toEqual({ text: 'Look', images: ['.prism/attach/a.png', '.prism/attach/b.jpg'] })
  })
  it('keeps punctuation after a bare path out of it', () => {
    expect(promptImages('(see @a.png) then @b.png.')).toEqual({ text: '(see ) then .', images: ['a.png', 'b.png'] })
  })
})

describe('a proposal of a change of Prism', () => {
  const propose = (t: Partial<ConversationTool>) => tool({ tool: 'mcp__prism__prism_propose_config', kind: 'other', propose: true, ...t })

  it('is a card while it waits and once answered, a step when invalid or handed on', () => {
    const waiting = propose({ state: 'running' })
    const applied = propose({ output: '{"status":"applied"}' })
    const refused = propose({ output: '{"status":"refused","reason":"not that repo"}' })
    const invalid = propose({ output: '{"status":"invalid","errors":["x"]}' })
    const handed = propose({ output: '{"status":"waiting"}' })
    for (const e of [waiting, applied, refused]) expect(proposalCard(e)).toBe(true)
    for (const e of [invalid, handed, tool({})]) expect(proposalCard(e)).toBe(false)
    // Never folded with the steps around it.
    const segs = segments([tool({}), waiting, tool({}), invalid])
    expect(segs.map((s) => s.type)).toEqual(['steps', 'one', 'steps'])
  })
})

describe("the assistant's thread", () => {
  const reminder = (text: string) => ({ type: 'reminder' as const, source: 'harness' as const, text })
  it('knows the turns Prism started on its own, never one with your words', () => {
    expect(fromPrism({ prompt: '', entries: [reminder('Prism: events since your last word…')] })).toBe(true)
    expect(fromPrism({ prompt: '', entries: [reminder('Prism: it is 08:30, the morning brief…')] })).toBe(true)
    expect(fromPrism({ prompt: 'What awaits me?', entries: [reminder('Prism: events since your last word…')] })).toBe(false)
    expect(fromPrism({ prompt: '', entries: [reminder('The date has changed.')] })).toBe(false)
  })
  it('leaves its « — » out, not a dash in its words', () => {
    expect(silentReply({ type: 'text', text: '—' })).toBe(true)
    expect(silentReply({ type: 'text', text: ' — \n' })).toBe(true)
    expect(silentReply({ type: 'text', text: '— !142 merged' })).toBe(false)
  })
  it("keeps a line it told apart from the steps", () => {
    expect(segments([{ type: 'thinking', text: 'hm' } as never, tool({ tool: 'mcp__prism__assistant_tell', kind: 'other' as never, assistant: 'tell', what: '!142 · shop merged' })]).map((s) => s.type)).toEqual(['steps', 'one'])
  })
})

describe('pushedOut', () => {
  const at = (n: number, minute: number) => ({ n, at: `2027-01-01T10:${String(minute).padStart(2, '0')}:00Z`, prompt: `p${minute}`, entries: [] }) as unknown as ConversationTurn
  it('keeps the turns new ones push out of the page', () => {
    const held = [at(1, 1), at(2, 2), at(3, 3)]
    expect(pushedOut(held, [at(2, 2), at(3, 3), at(4, 4)]).map((t) => t.n)).toEqual([1])
    expect(pushedOut(held, held)).toEqual([])
  })
  it('keeps none when the turns are numbered from elsewhere, or none is in both', () => {
    const held = [at(1, 11), at(2, 12), at(3, 13)]
    // Read further back: the same turns, ten numbers later.
    expect(pushedOut(held, [at(9, 9), at(10, 10), at(11, 11), at(12, 12), at(13, 13)])).toEqual([])
    expect(pushedOut(held, [at(3, 33), at(4, 34)])).toEqual([])
    expect(pushedOut([], held)).toEqual([])
  })
})
