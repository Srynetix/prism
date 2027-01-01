import { describe, expect, it, vi } from 'vitest'

const page = globalThis as { location?: unknown; addEventListener?: unknown }
page.location ??= { hash: '' }
page.addEventListener ??= () => {}
const { fileMention, fileNamed, filesInWords, recheckFiles, withFiles } = await import('./chat-files.svelte')
const { inline } = await import('./markdown')
const { useTransport } = await import('./bridge')

describe('fileMention', () => {
  it('a path, or a name with an extension, with its line', () => {
    expect(fileMention('web/src/App.svelte')).toEqual({ name: 'web/src/App.svelte' })
    expect(fileMention('App.svelte:42')).toEqual({ name: 'App.svelte', line: 42 })
    expect(fileMention('src/a.rs:12:5')).toEqual({ name: 'src/a.rs', line: 12 })
    expect(fileMention('src/a.rs:12-20')).toEqual({ name: 'src/a.rs', line: 12 })
    expect(fileMention('src/a.ts#L7-L9')).toEqual({ name: 'src/a.ts', line: 7 })
    expect(fileMention('/Users/ann/app/routes/[slug]/+page.svelte')).toEqual({ name: '/Users/ann/app/routes/[slug]/+page.svelte' })
    for (const name of ['.gitignore', 'justfile', 'scripts/deploy', './a.sh', '~/app/a.ts']) expect(fileMention(name)).toEqual({ name })
  })
  it('nothing else', () => {
    for (const s of ['', 'build', 'cargo test', 'web/src/', '0.14.0', '12:30', 'https://x.org/a.html', 'src/**/*.ts', '--a.b', 'a.b()…, c', '{a.b}', 'a...b']) expect(fileMention(s), s).toBeNull()
  })
})

describe('filesInWords', () => {
  const names = (s: string) => filesInWords(s).map((m) => [s.slice(m.start, m.end), m.name, m.line])
  it('the paths of a sentence, without its punctuation', () => {
    expect(names('See src/a.ts:12, (web/b.svelte) and ./c.rs.')).toEqual([['src/a.ts:12', 'src/a.ts', 12], ['web/b.svelte', 'web/b.svelte', undefined], ['./c.rs', './c.rs', undefined]])
    expect(names('In /Users/ann/app/a.ts')).toEqual([['/Users/ann/app/a.ts', '/Users/ann/app/a.ts', undefined]])
  })
  it('no address, number nor choice of words', () => {
    for (const s of ['https://x.org/docs/a.html', 'ann@shop.example', 'version 0.14.0', 'and/or', '« e.g. »']) expect(names(s).filter(([t]) => t !== 'e.g'), s).toEqual([])
  })
})

describe('withFiles', () => {
  const files: Record<string, { place: string | null; path: string }> = { 'src/a.ts': { place: null, path: 'src/a.ts' }, 'b.svelte': { place: '/w/next', path: 'web/b.svelte' } }
  const find = (name: string) => files[name] ?? null
  it('links the files there are: in code, in words, by a link', () => {
    const spans = withFiles(inline('Fixed `src/a.ts:3` and b.svelte, not `gone.ts`; see [the gauge](src/a.ts#L9), [this](other/x.ts).'), find)
    expect(spans.filter((s) => s.file).map((s) => [s.text, s.file, !!s.code])).toEqual([
      ['src/a.ts:3', { place: null, path: 'src/a.ts', line: 3 }, true],
      ['b.svelte', { place: '/w/next', path: 'web/b.svelte' }, false],
      ['the gauge', { place: null, path: 'src/a.ts', line: 9 }, false],
    ])
    expect(spans.map((s) => s.text).join('')).toBe('Fixed src/a.ts:3 and b.svelte, not gone.ts; see the gauge, this.')
  })
  it('leaves a web link as it is', () => {
    expect(withFiles(inline('[src/a.ts](https://x.org/src/a.ts)'), find)[0]).toEqual({ text: 'src/a.ts', href: 'https://x.org/src/a.ts' })
  })
})

describe('fileNamed', () => {
  it('asks once for all names, and again for those not found', async () => {
    vi.useFakeTimers()
    const asked: string[][] = []
    let made = false
    useTransport({
      invoke: (async (_: string, a: { names: string[] }) => {
        asked.push(a.names)
        return a.names.map((n) => (n === 'a.ts' || made ? { place: null, path: `src/${n}` } : null))
      }) as never,
      listen: async () => () => {},
    })
    expect([fileNamed('x', 'a.ts'), fileNamed('x', 'b.ts'), fileNamed('x', 'a.ts')]).toEqual([null, null, null])
    await vi.advanceTimersByTimeAsync(100)
    await vi.waitFor(() => expect(fileNamed('x', 'a.ts')).toEqual({ place: null, path: 'src/a.ts' }))
    expect(fileNamed('x', 'b.ts')).toBeNull()
    await vi.advanceTimersByTimeAsync(100)
    expect(asked).toEqual([['a.ts', 'b.ts']])
    made = true
    recheckFiles('x')
    expect(fileNamed('x', 'a.ts')).toEqual({ place: null, path: 'src/a.ts' })
    await vi.advanceTimersByTimeAsync(100)
    await vi.waitFor(() => expect(fileNamed('x', 'b.ts')).toEqual({ place: null, path: 'src/b.ts' }))
    expect(asked).toEqual([['a.ts', 'b.ts'], ['b.ts']])
    vi.useRealTimers()
  })
})
