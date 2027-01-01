/**
 * The files an agent names in its Chat (`web/src/App.svelte:42`, `[the gauge](src/gauge.ts)`, a name
 * alone), as links that open them in its Files tab. A word that looks like a path is only asked
 * about: the core says which are files of the folders it works in, and where (`agent_files_named`);
 * the others stay as written. Asked together, once each; those not found again after each turn, for
 * the files it made since.
 */
import { getContext, setContext } from 'svelte'
import { hasCore, invoke } from './bridge'
import { askPlace } from './place-pins.svelte'
import { folderRef } from './places'
import type { NamedFile } from './bindings/NamedFile'
import type { Span } from './markdown'

/** A file as written: its name, without its line. */
export interface FileMention {
  name: string
  line?: number
}
/** A file there is: where, and the line named. */
export type FileLink = NamedFile & { line?: number }

/** `:12`, `:12:5`, `:12-20`, `#L12`, `#L12-L20`, `#L12C3` at the end of a path. */
const LINE = String.raw`(?::(\d{1,7})(?::\d+|[-–]\d+)?|#L(\d{1,7})(?:C\d+)?(?:-L?\d+(?:C\d+)?)?)`
const LINE_END = new RegExp(`${LINE}$`)
/** Files known by their name alone, without an extension. */
const BARE = /^(?:Makefile|Dockerfile|Containerfile|Justfile|justfile|LICENSE|LICENCE|NOTICE|CODEOWNERS|Gemfile|Rakefile|Procfile|Brewfile|Vagrantfile|Jenkinsfile|Caddyfile)$/

/** `text` as a whole names a file (inline code, a link's address): its name and line; null: it cannot. */
export function fileMention(text: string): FileMention | null {
  const m = LINE_END.exec(text)
  const name = m ? text.slice(0, m.index) : text
  const n = Number(m?.[1] ?? m?.[2])
  if (!name || name.length > 400 || /[\s<>|*?"'`{};,\\]|:\/\/|\/$|^-|\.\.\./.test(name)) return null
  // A folder in it, or an extension (`.gitignore` too), not a number (`0.14.0`); otherwise a name known for a file.
  if (!/\/[^/]+$/.test(name) && !/\.[A-Za-z][\w-]*$/.test(name) && !BARE.test(name)) return null
  return n ? { name, line: n } : { name }
}

/** In plain words, a path ends with an extension: `and/or` is none. Not inside an address (`a@b.org`, `x.org/a.html`). */
const IN_WORDS = new RegExp(String.raw`(?<![\w@/.:~$+-])((?:~/|\.{0,2}/)?(?:[\w@.+$()[\]-]+/)*[\w@.+$()[\]-]*\.[A-Za-z][A-Za-z0-9]{0,9})${LINE}?(?![\w/@-])`, 'g')

/** The files a sentence may name, with their place in it. */
export function filesInWords(text: string): (FileMention & { start: number; end: number })[] {
  return [...text.matchAll(IN_WORDS)].flatMap((m) => {
    // `(src/a.ts)`: the bracket is the sentence's.
    const open = /^[([]+/.exec(m[1])?.[0].length ?? 0
    const at = fileMention(m[0].slice(open))
    // `ann@shop.example`: someone's address.
    return at && !/^[^/]+@[^/]+$/.test(at.name) ? [{ ...at, start: m.index + open, end: m.index + m[0].length }] : []
  })
}

/* ---------- Which are files ---------- */

/** By agent and name: where it is; null: no such file; absent: not asked yet. */
const known = $state<Record<string, Record<string, NamedFile | null>>>({})
const waiting = new Map<string, Set<string>>()
/** Asked, not answered yet: a name drawn again meanwhile is not asked twice. */
const asking = new Set<string>()
let timer: ReturnType<typeof setTimeout> | undefined
/** As many as the core looks for at once. */
const BATCH = 300

/** The file an agent names, read reactively: null until the core found it (asked for, the first time). */
export function fileNamed(id: string, name: string): NamedFile | null {
  const at = known[id]?.[name]
  if (at === undefined && hasCore() && !asking.has(`${id}\n${name}`)) queue(id, [name])
  return at ?? null
}

function queue(id: string, names: string[]) {
  waiting.set(id, new Set([...(waiting.get(id) ?? []), ...names]))
  timer ??= setTimeout(ask, 60)
}

async function ask() {
  timer = undefined
  const asked = [...waiting]
  waiting.clear()
  for (const [id, set] of asked) for (const n of set) asking.add(`${id}\n${n}`)
  const { touchedBy } = await import('./dictation.svelte')
  for (const [id, set] of asked) {
    for (let names = [...set]; names.length; names = names.slice(BATCH)) {
      const some = names.slice(0, BATCH)
      const found = await invoke<(NamedFile | null)[]>('agent_files_named', { id, names: some, seen: touchedBy(id) }).catch(() => [])
      known[id] = { ...known[id], ...Object.fromEntries(some.map((n, i) => [n, found[i] ?? null])) }
      for (const n of some) asking.delete(`${id}\n${n}`)
    }
  }
}

/**
 * Looked for again: those not found (a turn over: it may have made them), or `all` (it works
 * elsewhere). Meanwhile the links stay as they are.
 */
export function recheckFiles(id: string, all = false) {
  const names = Object.entries(known[id] ?? {}).flatMap(([name, at]) => (all || !at ? [name] : []))
  if (names.length) queue(id, names)
}

/** Forgotten with its Chat. */
export const forgetFiles = (id: string) => delete known[id]

/* ---------- In its words ---------- */

/** Its words with the files they name as spans of their own (`file`); a link to a file of the folder too. */
export function withFiles(list: Span[], find: (name: string) => NamedFile | null): Span[] {
  const at = (m: FileMention | null): FileLink | null => {
    const f = m && find(m.name)
    return f ? { ...f, ...(m.line ? { line: m.line } : {}) } : null
  }
  return list.flatMap((s) => {
    if (s.rel) {
      const file = at(fileMention(s.rel))
      return [file ? { ...s, file } : s]
    }
    if (s.href || s.ticket || s.action || s.image || s.emoji || s.mr !== undefined) return [s]
    if (s.code) {
      const file = at(fileMention(s.text))
      return [file ? { ...s, file } : s]
    }
    const out: Span[] = []
    let last = 0
    for (const m of filesInWords(s.text)) {
      const file = at(m)
      if (!file) continue
      if (m.start > last) out.push({ ...s, text: s.text.slice(last, m.start) })
      out.push({ ...s, text: s.text.slice(m.start, m.end), file })
      last = m.end
    }
    if (!last) return [s]
    if (last < s.text.length) out.push({ ...s, text: s.text.slice(last) })
    return out
  })
}

/* ---------- The Chat they are in ---------- */

export interface Host {
  id: string
  /** Shows its Files tab. */
  open: () => void
}
const HOST = Symbol('chat-files')

/** For what a Chat holds: its agent's files are links (null: there is no Files tab to show). */
export function setFilesHost(host: () => Host | null) {
  setContext(HOST, host)
}
/** In a component's setup: the Chat it is in, read reactively. */
export function filesHost(): () => Host | null {
  return getContext<(() => Host | null) | undefined>(HOST) ?? (() => null)
}

/** Opens `file` in the agent's Files tab, on its folder, at its line. */
export async function openNamed(host: Host, file: FileLink) {
  // The editor with it: not loaded with every text Prism shows.
  const { openFile } = await import('./files-editor.svelte')
  askPlace(host.id, file.place)
  openFile(folderRef(host.id, file.place), file.path, { line: file.line })
  host.open()
}
