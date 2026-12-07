import { describe, expect, it } from 'vitest'
import { inline, listTree, parse, withMentions, type Block, type ListNode } from './markdown'

const lists = (md: string) => parse(md).filter((b): b is Extract<Block, { kind: 'list' }> => b.kind === 'list')
const numbers = (md: string) => lists(md).map((l) => l.items.map((i) => i.number ?? '•'))
const text = (md: string) => lists(md).map((l) => l.items.map((i) => i.spans.map((s) => s.text).join('')))

describe('numbered lists', () => {
  it('keeps a loose list whole, as agents write them: one item, a blank line, the next', () => {
    expect(numbers('1. **First** — a\n\n2. **Second** — b\n\n3. Third')).toEqual([[1, 2, 3]])
  })

  it('counts on `1.` `1.` `1.`, and keeps the author’s numbers otherwise', () => {
    expect(numbers('1. a\n1. b\n1. c')).toEqual([[1, 2, 3]])
    expect(numbers('3. c\n4. d')).toEqual([[3, 4]])
  })

  it('keeps a numbered item’s indented paragraph in it, and its nested bullets as bullets', () => {
    const md = '1. Install\n\n   Run it once.\n   - with pnpm\n2. Start'
    expect(numbers(md)).toEqual([[1, '•', 2]])
    expect(text(md)[0][0]).toBe('Install')
    expect(lists(md)[0].items[0].blocks).toEqual([{ kind: 'paragraph', spans: [{ text: 'Run it once.' }] }])
  })

  it('goes on with an item’s text on its next line, indented or not, but not after a blank line', () => {
    expect(text('1. Install\n   it once\n2. Start')).toEqual([['Install it once', 'Start']])
    expect(text('- a long item\nwrapped\n- b')).toEqual([['a long item wrapped', 'b']])
    expect(parse('- a\n\nThen.').map((b) => b.kind)).toEqual(['list', 'paragraph'])
  })

  it('ends at a heading, a rule or a quote right under it', () => {
    expect(parse('- a\n## Next').map((b) => b.kind)).toEqual(['list', 'heading'])
    expect(parse('- a\n* * *\n- b').map((b) => b.kind)).toEqual(['list', 'rule', 'list'])
    expect(parse('- a\n> said').map((b) => b.kind)).toEqual(['list', 'quote'])
  })

  it('ends at a paragraph after a blank line, and a numbered list after it starts at its own number', () => {
    expect(parse('1. a\n\nThen:\n\n2. b').map((b) => b.kind)).toEqual(['list', 'paragraph', 'list'])
    expect(numbers('1. a\n\nThen:\n\n2. b')).toEqual([[1], [2]])
  })

  it('separates a bulleted list from a numbered one', () => {
    expect(numbers('- a\n- b\n\n1. c')).toEqual([['•', '•'], [1]])
  })
})

describe('nested lists', () => {
  const depths = (md: string) => lists(md).map((l) => l.items.map((i) => i.depth))
  const shape = (nodes: ListNode[]): unknown[] => nodes.map((n) => (n.children.length ? [n.item.spans.map((s) => s.text).join(''), shape(n.children)] : n.item.spans.map((s) => s.text).join('')))

  it('goes one level down per deeper indentation, whatever its width (2, 3 or 4 spaces)', () => {
    expect(depths('- a\n  - b\n    - c\n- d')).toEqual([[0, 1, 2, 0]])
    expect(depths('- a\n    - b\n        - c\n    - d')).toEqual([[0, 1, 2, 1]])
    expect(depths('1. a\n   - b\n   - c\n2. d')).toEqual([[0, 1, 1, 0]])
  })

  it('comes back to the level its indentation matches', () => {
    expect(depths('- a\n    - b\n        - c\n  - d')).toEqual([[0, 1, 2, 1]])
  })

  it('numbers each level on its own', () => {
    expect(numbers('1. a\n   1. a1\n   2. a2\n2. b\n   1. b1')).toEqual([[1, 1, 2, 2, 1]])
  })

  it('takes a stray space for no level, and a first item indented for the list’s own level', () => {
    expect(depths('- a\n - b\n- c')).toEqual([[0, 0, 0]])
    expect(depths('  - a\n- b\n  - c')).toEqual([[0, 0, 1]])
  })

  it('stops at eight levels deep', () => {
    const stairs = Array.from({ length: 20 }, (_, k) => `${' '.repeat(2 * k)}- ${k}`).join('\n')
    expect(Math.max(...depths(stairs)[0])).toBe(8)
  })

  it('gives a line back at an item’s indentation, after its sublist, to that item: after the sublist', () => {
    const [l] = lists('- a\n  - b\n  more about a\n- c')
    expect(l.items.map((i) => i.spans.map((s) => s.text).join(''))).toEqual(['a', 'b', 'c'])
    expect(l.items[0].blocks).toBeUndefined()
    expect(l.items[0].after).toEqual([{ kind: 'paragraph', spans: [{ text: 'more about a' }] }])
    expect(l.items[0].afterLine).toBe(3)
  })

  it('keeps a sublist after a blank line, numbered under bullets or the reverse', () => {
    expect(depths('- Point A\n\n  1. first\n\n  2. second\n\n- Point B')).toEqual([[0, 1, 1, 0]])
    expect(numbers('- Point A\n\n  1. first\n\n  2. second\n\n- Point B')).toEqual([['•', 1, 2, '•']])
  })

  it('reads a table, a quote, a heading or a rule under an item as blocks of that item', () => {
    const [l] = lists('1. Compare:\n\n   | a | b |\n   |---|---|\n   | 1 | 2 |\n\n   > quoted\n2. Next')
    expect(l.items.map((i) => i.number)).toEqual([1, 2])
    expect(l.items[0].blocks?.map((b) => b.kind)).toEqual(['table', 'quote'])
    expect(l.items[0].blocks?.[0]).toMatchObject({ rows: [[[{ text: 'a' }], [{ text: 'b' }]], [[{ text: '1' }], [{ text: '2' }]]] })
    expect(lists('- a\n  ### Sub\n  ---\n- b')[0].items[0].blocks?.map((b) => b.kind)).toEqual(['heading', 'rule'])
  })

  it('notes each item’s line', () => {
    expect(lists('Intro\n\n- a\n  ```\n  - not\n  ```\n  - b')[0].items.map((i) => i.line)).toEqual([3, 7])
  })

  it('makes a tree: each item with the items under it', () => {
    const [l] = lists('- a\n  - b\n    - c\n  - d\n- e')
    expect(shape(listTree(l.items))).toEqual([['a', [['b', ['c']], 'd']], 'e'])
  })
})

describe('code blocks', () => {
  const kinds = (md: string) => parse(md).map((b) => b.kind)

  it('keeps a code block indented under a list item in it, whole, blank lines and all', () => {
    const md = '1. Install:\n\n   ```bash\n   pnpm i\n\n   - not an item\n   ```\n\n   Then check.\n2. Run.\n\nAfter.'
    expect(kinds(md)).toEqual(['list', 'paragraph'])
    const [item, next] = lists(md)[0].items
    expect(item.spans.map((s) => s.text).join('')).toBe('Install:')
    expect(item.blocks?.map((b) => b.kind)).toEqual(['code', 'paragraph'])
    expect(item.blocks?.[0]).toMatchObject({ kind: 'code', text: 'pnpm i\n\n- not an item' })
    expect(next.number).toBe(2)
  })

  it('closes a fence only on as many of the same character, alone on its line', () => {
    expect(parse('````md\n```js\nx\n```\n````\nAfter')).toMatchObject([{ kind: 'code', text: '```js\nx\n```' }, { kind: 'paragraph' }])
    expect(parse('~~~\n```\n~~~')).toMatchObject([{ kind: 'code', text: '```' }])
  })

  it('opens no block on backticks closed on the same line', () => {
    expect(kinds('Use ```x``` here\n```foo```\nmore')).toEqual(['paragraph'])
  })
})

describe('code blocks in quotes', () => {
  it('reads a quote holding a code block as blocks, the code whole', () => {
    const [q] = parse('> Run:\n>\n> ```sh\n> ls\n>\n> - not an item\n> ```\n>\n> Done.')
    expect(q).toMatchObject({ kind: 'quote', spans: [] })
    const blocks = q.kind === 'quote' ? q.blocks : undefined
    expect(blocks?.map((b) => b.kind)).toEqual(['paragraph', 'code', 'paragraph'])
    expect(blocks?.[1]).toMatchObject({ text: 'ls\n\n- not an item' })
  })

  it('does the same in a callout, and leaves a quote of text alone as one run of text', () => {
    expect(parse('> [!TIP]\n> ```\n> x\n> ```')).toMatchObject([{ kind: 'callout', tone: 'tip', blocks: [{ kind: 'code', text: 'x' }] }])
    const [q] = parse('> a\n> b')
    expect(q).toMatchObject({ kind: 'quote', spans: [{ text: 'a\nb' }] })
    expect(q.kind === 'quote' && q.blocks).toBeUndefined()
  })

  it('reads a list in a quote, nested, as a list', () => {
    const [q] = parse('> Note:\n> - a\n>   - b')
    const blocks = q.kind === 'quote' ? q.blocks : undefined
    expect(blocks?.map((b) => b.kind)).toEqual(['paragraph', 'list'])
    expect(blocks?.[1]).toMatchObject({ items: [{ depth: 0 }, { depth: 1 }] })
  })
})

describe('tables', () => {
  const rows = (md: string) =>
    parse(md)
      .filter((b): b is Extract<Block, { kind: 'table' }> => b.kind === 'table')
      .map((t) => t.rows.map((r) => r.map((c) => c.map((s) => s.text).join(''))))

  it('keeps an escaped pipe in its cell', () => {
    expect(rows('| a | b |\n|---|---|\n| x \\| y | z |')).toEqual([[['a', 'b'], ['x | y', 'z']]])
  })

  it('keeps a pipe in code in its cell, escaped or not', () => {
    expect(rows('| a | b |\n|---|---|\n| `x | y` | `p \\| q` |')).toEqual([[['a', 'b'], ['x | y', 'p | q']]])
  })

  it('cuts on a pipe after a lone backtick', () => {
    expect(rows('| a | b |\n|---|---|\n| ` x | y |')).toEqual([[['a', 'b'], ['` x', 'y']]])
  })
})

describe('inline code', () => {
  const code = (md: string) => inline(md).filter((s) => s.code).map((s) => s.text)

  it('reads code between runs of as many backticks, the backticks inside it kept', () => {
    expect(code('Use ``a`b`` and `c`')).toEqual(['a`b', 'c'])
    expect(code('A fence: ```` ``` ````')).toEqual(['```'])
    expect(code('Wrap it: `` `x` ``')).toEqual(['`x`'])
  })

  it('leaves a run without its match as text', () => {
    expect(code('``a` b')).toEqual([])
    expect(inline('``a` b').map((s) => s.text).join('')).toBe('``a` b')
  })
})

describe('mentions', () => {
  const chips = (text: string, marks: Parameters<typeof withMentions>[1]) => withMentions(inline(text), marks).filter((s) => s.mention).map((s) => `${s.text}:${s.mention}`)

  it('reads a forge username, mine lit, never an address nor the dot after it', () => {
    expect(chips('@ann and @Bob.b, see a@b.com or @bob.', { me: 'bob' })).toEqual(['@ann:other', '@Bob.b:other', '@bob:me'])
  })

  it('leaves code and links alone', () => {
    expect(chips('`@ann` [@bob](https://x.y) @carl', {})).toEqual(['@carl:other'])
  })

  it('reads only the known tokens of a tracker, the longest first', () => {
    expect(chips('@Ann Two and @Ann, not @Bob', { known: [{ text: '@Ann', mine: true }, { text: '@Ann Two', mine: false }] })).toEqual(['@Ann Two:other', '@Ann:me'])
    expect(chips('@Ann', { known: [] })).toEqual([])
    expect(chips('@Annabelle, @Ann.', { known: [{ text: '@Ann', mine: false }] })).toEqual(['@Ann:other'])
  })
})

describe('bare URLs', () => {
  const links = (md: string) => inline(md).filter((s) => s.href).map((s) => s.href)
  it('leaves the punctuation that ends a sentence out of the link', () => {
    expect(links('See https://example.org/a/b.')).toEqual(['https://example.org/a/b'])
    expect(links('https://example.org/x, then https://example.org/y; https://example.org/z?!')).toEqual(['https://example.org/x', 'https://example.org/y', 'https://example.org/z'])
  })
  it('keeps the dots and the query inside the URL', () => {
    expect(links('Open https://example.org/v1.2/file.ts?a=1&b=2 now')).toEqual(['https://example.org/v1.2/file.ts?a=1&b=2'])
  })
})
