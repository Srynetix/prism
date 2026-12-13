import { hasCore, invoke, isDesktop, isMain, localListen } from './bridge'
import { live } from './live.svelte'
import { agentsEnabled, agentsSettings } from './agents.svelte'
import { t } from './i18n.svelte'
import { toastError } from './toast.svelte'
import type { Agent } from './types'
import type { Snapshot } from './bindings/Snapshot'
import type { AssistantProposal } from './bindings/AssistantProposal'
import type { Fact } from './bindings/Fact'
import type { FactKind } from './bindings/FactKind'
import type { AssistantMemory } from './bindings/AssistantMemory'
import type { Thread } from './bindings/Thread'
import type { ToldLine } from './bindings/ToldLine'

/**
 * Prism's assistant (`[agents.assistant]`): asked in your own words from the palette (« Ask
 * Prism »), a new conversation each time — an agent of the configured CLI in its own folder, with
 * Prism's MCP server, its tools and its memory. Its conversations and its memory live in the
 * Assistant panel (AssistantPanel.svelte); its proposals (a ticket, an agent, a note, a repository,
 * a fact) are cards in its Chat, applied in a click (AssistantCard.svelte).
 */

export type AssistantTab = 'thread' | 'conversations' | 'orders' | 'memory'

/** `selected`: the side thread shown in the Side threads tab. */
/**
 * `terminal`: the conversation shown in its terminal (its CLI's own screen: menus, a choice the
 * Chat does not offer) instead of its Chat; kept from one conversation to the next.
 */
export const assistantView = $state({ open: false, selected: null as string | null, tab: 'thread' as AssistantTab, asking: false, terminal: false })

/** The assistant can be asked: the app (agents run there), the agents on, the assistant on. */
export const assistantOn = () => hasCore() && isDesktop() && assistantEnabled()

/** The assistant on in the computer's Prism: its tab on the phone too. */
export const assistantEnabled = () => agentsEnabled() && (agentsSettings().assistant?.enabled ?? true)

/**
 * The panel opened: on its main thread, or on `tab`; with `selected`, on that conversation (the
 * thread when it is one of its sessions, else the side thread).
 */
export function openAssistant(selected?: string | null, tab?: AssistantTab) {
  assistantView.open = true
  const inThread = !!selected && threadOf(live.snapshot).sessions.some((x) => x.agent === selected)
  assistantView.tab = tab ?? (selected && !inThread ? 'conversations' : 'thread')
  if (selected !== undefined && !inThread) assistantView.selected = selected
}

// The menu bar's dot or menu, or the floating window's ⌘↵ (`ask::open_thread`): its thread here.
if (isMain()) void localListen('open-assistant', () => openAssistant(null, 'thread'))

export const closeAssistant = () => (assistantView.open = false)
export const toggleAssistant = () => (assistantView.open ? closeAssistant() : openAssistant())

/** A conversation of the assistant (not one of the agents of the Agents view). */
export const isAssistant = (a: Pick<Agent, 'launch'>) => !!a.launch?.assistant

/** Its main thread: its sessions (the last one current), its side threads. */
export const threadOf = (s: Snapshot | null | undefined): Thread => s?.assistant?.thread ?? { sessions: [], sides: [] }

/** The thread's current session's agent, if it still exists. */
export function currentSession(s: Snapshot | null | undefined): Agent | null {
  const id = threadOf(s).sessions.at(-1)?.agent
  return (id && s?.agents.find((a) => a.id === id)) || null
}

/** Its side threads (and the conversations from before the thread), the latest first: not its sessions. */
export function conversations(s: Snapshot | null | undefined): Agent[] {
  const sessions = new Set(threadOf(s).sessions.map((x) => x.agent))
  return (s?.agents ?? []).filter((a) => isAssistant(a) && !sessions.has(a.id)).sort((a, b) => (b.created_at ?? '').localeCompare(a.created_at ?? ''))
}

/**
 * Words to the main thread: its current session, or a new one Prism starts when the current one
 * ended, is from another day or its context is full. The id of the session that took them.
 */
export async function say(text: string): Promise<string> {
  return invoke<string>('assistant_say', { text: text.trim() })
}

/** Asked from the palette (or the thread's empty box): into the main thread, the panel open on it. */
export async function askPrism(text: string): Promise<string | null> {
  const asked = text.trim()
  if (!asked) return null
  assistantView.asking = true
  try {
    const id = await say(asked)
    openAssistant(null, 'thread')
    return id
  } catch (e) {
    toastError(String(e))
    return null
  } finally {
    assistantView.asking = false
  }
}

/** « Do not disturb »: `hour`, `tomorrow` (the morning brief), `on` (until lifted), `off`. */
export type QuietMode = 'hour' | 'tomorrow' | 'on' | 'off'

/** The batches of events held (or let go again): they go once it is lifted. */
export const setQuiet = (mode: QuietMode) => invoke<void>('assistant_quiet', { mode }).catch((e) => toastError(String(e)))

/** « Do not disturb » while it holds: until when (null: until lifted); absent: off. */
export const quietOf = (s: Snapshot | null | undefined): { until: Date | null } | null => {
  const q = s?.assistant?.quiet
  return q ? { until: q.until ? new Date(q.until) : null } : null
}

/** The events held for the next batch. */
export const heldOf = (s: Snapshot | null | undefined): number => s?.assistant?.held ?? 0

/** What it said on its own (`assistant_tell`), the latest first. */
export const toldOf = (s: Snapshot | null | undefined): ToldLine[] => [...(s?.assistant?.told?.lines ?? [])].reverse()

/** Its lines said since the user last read them, the latest first. */
export function unreadOf(s: Snapshot | null | undefined): ToldLine[] {
  const seen = s?.assistant?.told?.seen
  // As dates: the texts' fractions of a second differ in length.
  const after = seen ? Date.parse(seen) : -Infinity
  return toldOf(s).filter((l) => Date.parse(l.at) > after)
}

/** Its lines read up to now: the panel or the phone's tab open on them. One call at a time. */
let seeing = false
export function markSeen(s: Snapshot | null | undefined) {
  if (seeing || !unreadOf(s).length) return
  seeing = true
  void invoke<void>('assistant_seen')
    .catch(() => {})
    .finally(() => (seeing = false))
}

/**
 * Its dot (the status bar's, the menu bar's: `prism_core::assistant::dot`): a card waits for your
 * click, a line « to see » is unread, its current session is at work, or nothing to say.
 */
export type Dot = 'card' | 'notice' | 'working' | 'off'
export function dotOf(s: Snapshot | null | undefined): Dot {
  if (proposalsOf(s).length) return 'card'
  if (unreadOf(s).some((l) => l.level === 'notice')) return 'notice'
  const cur = currentSession(s)
  if (cur?.state === 'running' && (cur.status === 'running' || cur.status === 'background')) return 'working'
  return 'off'
}

/** The proposals waiting for a click, of one conversation or all. */
export const proposalsOf = (s: Snapshot | null | undefined, agent?: string): AssistantProposal[] => (s?.assistant?.proposals ?? []).filter((p) => !agent || p.agent === agent)

/** A side thread: a conversation of its own for a big request, opened in the Side threads tab. */
export async function askSide(text: string): Promise<string | null> {
  const asked = text.trim()
  if (!asked) return null
  assistantView.asking = true
  try {
    const id = await invoke<string>('assistant_ask', { text: asked })
    openAssistant(id, 'conversations')
    return id
  } catch (e) {
    toastError(String(e))
    return null
  } finally {
    assistantView.asking = false
  }
}

/** What became of a proposal, told to the assistant waiting for it. */
export const answerProposal = (id: number, status: string, detail: Record<string, unknown> = {}) => invoke<void>('assistant_answer', { id, status, detail })

/** Where a conversation stands, in a few words, for its line in the panel. */
export function conversationState(a: Agent, s: Snapshot | null | undefined): { label: string; tone: 'wait' | 'run' | 'done' | 'idle' } {
  if (proposalsOf(s, a.id).length) return { label: t('Proposal to validate'), tone: 'wait' }
  if (a.state === 'exited' || a.state === 'gone') return { label: t('Ended'), tone: 'idle' }
  if (a.status === 'failed') return { label: t('API error'), tone: 'wait' }
  if (a.status === 'needs_you' || a.status === 'waiting_tool') return { label: t('Waiting for you'), tone: 'wait' }
  if (a.status === 'running') return { label: t('Working…'), tone: 'run' }
  return { label: t('Answered'), tone: 'done' }
}

/** Its conversations grouped by day: Today, Yesterday, then dates. */
export function byDay(list: Agent[], now = new Date()): { day: string; list: Agent[] }[] {
  const key = (d: Date) => `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`
  const today = key(now)
  const yesterday = key(new Date(now.getTime() - 86_400_000))
  const out: { day: string; list: Agent[] }[] = []
  for (const a of list) {
    const d = new Date(a.created_at)
    const k = key(d)
    const day = k === today ? t('Today') : k === yesterday ? t('Yesterday') : d.toLocaleDateString(undefined, { day: 'numeric', month: 'short' })
    const last = out.at(-1)
    if (last?.day === day) last.list.push(a)
    else out.push({ day, list: [a] })
  }
  return out
}

/** Its memory, as the Memory tab shows it. */
export const memory = $state({ dir: '', facts: [] as Fact[], loaded: false, error: '' })

export async function loadMemory() {
  try {
    const m = await invoke<AssistantMemory>('assistant_memory')
    Object.assign(memory, { dir: m.dir, facts: m.facts, loaded: true, error: '' })
  } catch (e) {
    Object.assign(memory, { loaded: true, error: String(e) })
  }
}

/** A fact written: a new one without `id`. */
export async function saveFact(fact: { id?: string; kind: FactKind; text: string; source?: string }) {
  const saved = await invoke<Fact>('assistant_memory_save', { fact: { id: fact.id ?? '', kind: fact.kind, text: fact.text, source: fact.source ?? '' } })
  await loadMemory()
  return saved
}

export async function forgetFact(id: string) {
  await invoke<void>('assistant_memory_forget', { id })
  await loadMemory()
}

export async function forgetEverything() {
  const n = await invoke<number>('assistant_memory_clear')
  await loadMemory()
  return n
}

export const FACT_KINDS: FactKind[] = ['project', 'convention', 'decision', 'you']
export const factKindLabel = (k: FactKind) => ({ project: t('Project'), convention: t('Convention'), decision: t('Decision'), you: t('You') })[k]

/** The facts of `kind` (all: none). */
export const factsOf = (kind: FactKind | null) => (kind ? memory.facts.filter((f) => f.kind === kind) : memory.facts)

/** Live: the snapshot's conversations. */
export const liveConversations = () => conversations(live.snapshot)

/**
 * The repositories the assistant proposed, opened in Settings › Code › Repositories' Add panel: told
 * `added` once the config has them (saved), by their proposal's id.
 */
const repoAdds = new Map<number, string>()
export const awaitRepo = (id: number, name: string) => repoAdds.set(id, name.toLowerCase())

export function watchRepoAdds(s: Snapshot | null | undefined) {
  if (!s || !repoAdds.size) return
  const known = new Set((s.repos ?? []).map((r) => r.name.toLowerCase()))
  const waiting = new Set(proposalsOf(s).map((p) => p.id))
  for (const [id, name] of repoAdds) {
    if (!waiting.has(id)) repoAdds.delete(id)
    else if (known.has(name)) {
      repoAdds.delete(id)
      void answerProposal(id, 'added', { repo: name }).catch((e) => toastError(String(e)))
    }
  }
}
