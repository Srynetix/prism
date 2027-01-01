import { EditorView } from '@codemirror/view'
import { beforeEach, describe, expect, it } from 'vitest'

const page = globalThis as { location?: unknown; addEventListener?: unknown; isTauri?: boolean }
page.location ??= { hash: '' }
page.addEventListener ??= () => {}
const { bufferOf, checkStamps, closeTab, discard, ensureLoaded, fileShown, keyOf, metaOf, openFile, setEditing, showList } = await import('./files-editor.svelte')
const { useTransport } = await import('./bridge')

const TEXT = 'one\ntwo\nthree\n'
let stamp = '1'
let url = 'data:image/png;base64,old'
beforeEach(() => {
  page.isTauri = false
  stamp = '1'
  url = 'data:image/png;base64,old'
  useTransport({
    invoke: (async (command: string, a: { path: string; paths: string[] }) => {
      if (command === 'agent_files_stamps') return a.paths.map(() => stamp)
      if (a.path.endsWith('.png')) return { kind: 'image', url, size: 3 }
      return { kind: 'text', text: TEXT, head: null, new: false, size: TEXT.length, stamp: '1' }
    }) as never,
    listen: async () => () => {},
  })
})
const state = (agent: string, path: string) => bufferOf(agent, path)!.state!

describe('a file on a phone', () => {
  it('is read: no cursor to place until Edit, none left after Done', async () => {
    await ensureLoaded('phone', 'a.txt')
    expect(state('phone', 'a.txt').facet(EditorView.editable)).toBe(false)
    expect(state('phone', 'a.txt').readOnly).toBe(true)
    setEditing('phone', 'a.txt', true)
    expect(state('phone', 'a.txt').facet(EditorView.editable)).toBe(true)
    expect(state('phone', 'a.txt').readOnly).toBe(false)
    setEditing('phone', 'a.txt', false)
    expect(state('phone', 'a.txt').facet(EditorView.editable)).toBe(false)
  })
  it('its edit dropped, its text is the disk’s', async () => {
    await ensureLoaded('phone', 'b.txt')
    const b = bufferOf('phone', 'b.txt')!
    b.state = b.state!.update({ changes: { from: 4, to: 7, insert: 'deux\nplus' } }).state
    discard(keyOf('phone', 'b.txt'))
    expect(b.state.doc.toString()).toBe(TEXT)
    expect(metaOf('phone', 'b.txt')?.dirty).toBe(false)
  })
  it('shows once opened, over the list it goes back to', () => {
    expect(fileShown('list')).toBe(false)
    openFile('list', 'a.txt')
    expect(fileShown('list')).toBe(true)
    showList('list')
    expect(fileShown('list')).toBe(false)
    openFile('list', 'a.txt')
    closeTab('list', 'a.txt')
    expect(fileShown('list')).toBe(false)
  })
})

it('on the computer, a file is edited at once', async () => {
  page.isTauri = true
  await ensureLoaded('desk', 'a.txt')
  expect(state('desk', 'a.txt').facet(EditorView.editable)).toBe(true)
  expect(state('desk', 'a.txt').readOnly).toBe(false)
})

it('an image made again is read again', async () => {
  const shown = () => (bufferOf('img', 'a.png')!.preview as { url: string }).url
  await ensureLoaded('img', 'a.png')
  expect(await checkStamps('img')).toBe(false)
  url = 'data:image/png;base64,new'
  expect(await checkStamps('img')).toBe(false)
  expect(shown()).toContain('old')
  stamp = '2'
  expect(await checkStamps('img')).toBe(true)
  expect(shown()).toContain('new')
})
