<script lang="ts" module>
  export type ChatViewMode = 'summary' | 'normal' | 'verbose'
  /** The view each Chat switched to (its rail), over `[agents] chat_view`, while Prism runs. */
  const chosenViews = $state<Record<string, ChatViewMode>>({})
</script>

<script lang="ts">
  import { holdEscape } from '../../layers.svelte'
  import { mrScopeOf } from '../../linkify'
  import { fileMention, fileNamed, forgetFiles, openNamed, recheckFiles, setFilesHost } from '../../chat-files.svelte'
  import FileName from './FileName.svelte'
  import { lastRead, markOf, newFrom, noteRead, type ReadMark } from '../../chat-read'
  import { tick, untrack } from 'svelte'
  import { pollsShown } from '../../polls.svelte'
  import { clock } from '../../clock.svelte'
  import Icon from '../Icon.svelte'
  import State from '../ui/State.svelte'
  import Markdown from '../Markdown.svelte'
  import ChatLegs from './ChatLegs.svelte'
  import AgentChain from '../AgentChain.svelte'
  import { agentAttachment, agentConversation, agentPastedImage, agentsSettings, chatFontSize, interruptAgent, modelName, type AgentConversation, type BackgroundTask, type ConversationEntry, type ConversationTool, type ConversationTurn } from '../../agents.svelte'
  import { chainActive, chainOf } from '../../agent-chains.svelte'
  import type { IconName } from '../../icons'
  import { span } from '../../time'
  import type { Agent } from '../../types'
  import { base, fromPrism, lastPlanCall, matches, promptImages, pushedOut, proposalCard, publishedCards, segments, shownEdit, silentReply, summarize, sumSteps } from './turns'
  import { copy } from '../../toast.svelte'
  import { linkOnly, openLink } from '../../links'
  import { invoke } from '../../bridge'
  import { toastError } from '../../toast.svelte'
  import type { Published } from '../../bindings/Published'
  import QuestionCard from './QuestionCard.svelte'
  import ProposalCard from './ProposalCard.svelte'
  import { live as shared } from '../../live.svelte'
  import { proposals as mcpProposals } from '../../mcp-view.svelte'
  import PlanCard from './PlanCard.svelte'
  import AsideCard from '../AsideCard.svelte'
  import AssistantCard from '../assistant/AssistantCard.svelte'
  import { isAssistant, proposalsOf as assistantProposals } from '../../assistant.svelte'
  import type { AssistantProposal } from '../../bindings/AssistantProposal'
  import { asideOfCall, isDoneCall, isSuggest } from '../../asides.svelte'
  import CommentedAnswer from './CommentedAnswer.svelte'
  import PromptImages, { type PromptImage } from './PromptImages.svelte'
  import type { PastedImages } from '../../bindings/PastedImages'
  import { commentable } from '../../comments'
  import { isDesktop } from '../../bridge'
  import { openInPrism } from '../../ref-links'
  import { draftOf, pendingAfter, setDraft, setPendingAfter } from '../../chat-drafts.svelte'
  import { toastInfo } from '../../toast.svelte'
  import { forgetAgentFiles, noteAgentFiles } from '../../dictation.svelte'
  import { t as tr, tc, tn } from '../../i18n.svelte'

  /**
   * An agent's conversation on a phone (its Chat tab), from its transcript rather than its
   * terminal: your prompts as bubbles, its words as Markdown, its tool calls a line each (a tap:
   * a command's last lines, an edit's diff), files read in a row folded into one. Read again every
   * few seconds while shown, kept at the bottom unless scrolled up; earlier turns on demand. Under
   * it, the terminal's last lines, live: a tap opens the terminal (its menus). Its questions
   * (`AskUserQuestion`) as cards, answered here.
   * On the computer (`wide`), the same in place of the agent's terminal, which stays attached under it.
   * Turns: the conversation as a list of its turns, each summed up (files edited, commands, how
   * long, its last words), searched; a tap goes to that turn.
   * As it works: its thinking (its words when its CLI keeps them), each call's time, a subagent's
   * own calls, its plan pinned on top, its background tasks under it (running, then those just
   * over: what they are, for how long, how they ended), and under the conversation what its CLI shows it doing
   * (its spinner's words, the call under way and its lines so far, the model answering), Esc at
   * hand. Each turn opens with its time and what it took: time, tokens, cost, and the model that
   * answered it.
   * Calm: its plan, its background tasks, its chain and its turns as chips on one rail, each a
   * popover (a sheet on a phone) rather than a bar; the calls and thoughts between two of its
   * answers folded into one line (`[agents] fold_steps`), the turn under way showing its last
   * ones; on a phone, the terminal's lines behind a tap on the line of what it does.
   * Its plans (plan mode) as cards, commented on passage by passage and answered here (PlanCard);
   * its long answers commented on too (`[agents] comment_answers`, CommentedAnswer).
   */
  let { id, agent, working, acts, typing, passkey = false, tail = [], wide = false, away = false, pending = null, onlanded, onterminal, onplan, onweb, onfiles }: {
    id: string
    /** Its chain, as a chip of the rail. */
    agent?: Agent
    /** Its turn is under way. */
    working: boolean
    /** It may be acted on (a phone: `[remote] actions`), and typed to (`[remote] typing`). */
    acts: boolean
    typing: boolean
    /** Typed words ask the phone's passkey. */
    passkey?: boolean
    /** The terminal's last lines, cleaned (a phone), behind a tap on what it does. */
    tail?: string[]
    /** On the computer: a reading width, in a wide pane. */
    wide?: boolean
    /** On a phone: another of its tabs shows, this one kept under it (hidden), read where you left it once back. */
    away?: boolean
    /** Words just sent, shown at once until its transcript has them (`onlanded`). */
    pending?: string | null
    onlanded?: () => void
    onterminal: () => void
    /** Opens its Plan tab. */
    onplan?: () => void
    /** Shows a page of its folder or scratchpad in its Web tab (an artifact it published). */
    onweb?: (address: string) => void
    /** Shows its Files tab: the files it names are links that open there. */
    onfiles?: () => void
  } = $props()
  /** The repositories it works in, whose MRs its `!12` name. */
  const mrScope = $derived(mrScopeOf(id, shared.snapshot))

  /** The files it names are links; looked for again after each turn, and where it goes to work. */
  const openFiles = () => {
    leave()
    onfiles?.()
  }
  setFilesHost(() => (onfiles ? { id, open: openFiles } : null))
  const here = $derived((agent?.places ?? []).filter((p) => p.active || p.known).map((p) => `${p.path}${p.active ? '*' : ''}`).join('\n'))
  $effect(() => {
    const agentId = id
    return () => void forgetFiles(agentId)
  })
  $effect(() => {
    void here
    untrack(() => recheckFiles(id, true))
  })
  $effect(() => {
    if (!working) untrack(() => recheckFiles(id))
  })
  /** The file a read or an edit names, once found. */
  const fileOf = (t: ConversationTool) => {
    const m = onfiles && (t.kind === 'read' || t.kind === 'write') && t.what ? fileMention(t.what) : null
    return m && fileNamed(id, m.name)
  }

  const PAGE = 30
  /** All its turns (the backend's limit too): Prism reads its transcript further back for them. */
  const ALL = 5000
  let turns = $state(PAGE)
  /**
   * Raw, replaced whole at each change: a deep proxy cost each read a trap and each comparison a
   * walk through it. Its turns' signatures go with each read: those unchanged come back by number
   * only (`kept`) and keep their object, so their block (their Markdown above all) is not rendered
   * again; while it works, only the last turn travels and moves.
   */
  let convo = $state.raw<AgentConversation | null | undefined>(undefined)
  // The files it read or wrote: words a dictation into its box expects.
  $effect(() => {
    const agent = id
    noteAgentFiles(agent, convo)
    return () => forgetAgentFiles(agent)
  })
  /** The last answer as read, to tell a change without walking `convo`. */
  let lastJson = ''
  let error = $state<string | null>(null)
  let pane: HTMLDivElement | undefined = $state()
  let atBottom = $state(true)
  let open = $state<Record<string, boolean>>({})

  let loading = false
  /** The next read asks all of the turns, none said held. */
  let resync = false
  async function load() {
    if (loading) return
    loading = true
    const asked = turns
    const whole = resync
    resync = false
    /** The first read since you are back: new turns wait under where you were. */
    const back = staying && !away
    const first = opening
    const clean = !newAt
    const lastWas = convo?.turns.at(-1)?.at
    try {
      const held = whole ? [] : (convo?.turns ?? [])
      const next = await agentConversation(id, asked, held.flatMap((t) => (t.sig ? [t.sig] : [])))
      error = null
      const json = JSON.stringify(next)
      if (json !== lastJson) {
        lastJson = json
        const byN = new Map(held.map((t) => [t.n, t]))
        const kept = (next?.kept ?? []).map((n) => byN.get(n))
        // A turn said held that is not (another agent's meanwhile): all of them again, at once.
        if (kept.some((t) => !t)) {
          lastJson = ''
          resync = true
          return
        }
        const read = [...(next?.turns ?? []), ...(kept as typeof held)].sort((a, b) => a.n - b.n)
        // Scrolled up, the turns new ones push out of the page read stay: what you read would move.
        const pushed = atBottom ? [] : pushedOut(held, read)
        if (pushed.length) turns = Math.min(ALL, turns + read[0].n - pushed[0].n)
        convo = next ? { ...next, turns: [...pushed, ...read], kept: undefined } : next
        // At the bottom, it stays there; the top still in sight (a short conversation), earlier turns follow.
        if (atBottom && anchor === null) requestAnimationFrame(() => (toBottom(), pane && pane.scrollTop < NEAR_TOP && earlier()))
      }
      if (anchor !== null && asked === turns) requestAnimationFrame(landed)
      if (back) requestAnimationFrame(settle)
      if (shown() && convo) {
        opening = false
        // Watched as it comes, nothing is new; nor once a turn starts under your eyes.
        if (noted() && !first && (clean || convo.turns.at(-1)?.at !== lastWas)) readTo = lastRead(id)
        requestAnimationFrame(lineSeen)
      }
    } catch (e) {
      error = String(e)
      older = false
      anchor = null
    } finally {
      loading = false
      // More asked meanwhile (scrolled up): read again at once, not at the next tick.
      if (turns !== asked || resync) void load()
    }
  }
  // Read again every second while it works or words wait to show, every 3 s otherwise; at once
  // when either changes.
  const fast = $derived(working || !!pending)
  const polls = pollsShown()
  /** It has a place on screen: none under a panel over it (a narrow window), another tab. */
  let laid = $state(true)
  const shown = () => !away && laid && polls()
  /**
   * What came since you last read it (chat-read.ts): under a « New » line, from where its end was
   * last in sight. It stays as you read, until you come back once at the end or a turn starts as
   * you watch.
   */
  let readTo = $state.raw<ReadMark | null>(null)
  /** No read yet since it shows. */
  let opening = true
  /** When it was last hidden: for an instant (drawn again, a pane resized), it was not left. */
  let hiddenAt = 0
  const AWAY_MS = 1000
  const newAt = $derived(convo ? newFrom(convo.turns, readTo, (turn, entries) => !unsaid(turn) && told(entries).some((e) => e.type !== 'reminder')) : null)
  $effect(() => {
    void id
    if (!shown()) return
    untrack(() => {
      restore()
      if (Date.now() - hiddenAt < AWAY_MS) return
      opening = true
      // Left while still reading what is new (a file it names, opened): the line stays.
      if (atBottom || leftAtEnd || !newAt) void moveLine(lastRead(id))
    })
    return () => (hiddenAt = Date.now())
  })
  /** Its end in sight: read until there. */
  function noted(): boolean {
    const mark = atBottom && shown() && convo ? markOf(convo.turns) : null
    if (mark) noteRead(id, mark)
    return !!mark
  }
  const newLineEl = () => pane?.querySelector<HTMLElement>('.newline') ?? null
  /** The line elsewhere, or gone: above what you read, that does not move. */
  async function moveLine(to: ReadMark | null) {
    const line = newLineEl()
    const after = line && pane && line.getBoundingClientRect().bottom <= pane.getBoundingClientRect().top ? line.nextElementSibling : null
    const was = after?.getBoundingClientRect().top ?? 0
    readTo = to
    lineMet = false
    await tick()
    if (after?.isConnected && pane && laidOut()) {
      pane.scrollTop += after.getBoundingClientRect().top - was
      top = pane.scrollTop
    }
  }
  /** The line is above what shows, not met yet: a button goes there. */
  let lineAbove = $state(false)
  let lineMet = false
  let meeting: ReturnType<typeof setTimeout> | undefined
  function lineIs(): 'above' | 'shown' | 'below' | null {
    const line = newLineEl()?.getBoundingClientRect()
    if (!line || !pane || !laidOut()) return null
    const view = pane.getBoundingClientRect()
    return line.bottom <= view.top ? 'above' : line.top < view.bottom ? 'shown' : 'below'
  }
  function lineSeen() {
    const where = lineIs()
    lineAbove = where === 'above' && !lineMet
    clearTimeout(meeting)
    // Met once it stays in sight, not as the scroll goes by.
    if (where === 'shown') meeting = setTimeout(() => lineIs() === 'shown' && (lineMet = true), 400)
  }
  $effect(() => {
    void id
    void turns
    // Hidden (another view, the window): read again once shown.
    if (!shown()) return
    // load() reads the turns held: tracked, each answer would read again at once (3 reads a second).
    untrack(() => void load())
    const t = setInterval(load, fast ? 1000 : 3000)
    return () => clearInterval(t)
  })
  /**
   * When the last turn started as the words were sent (kept with them, so that the Chat opened
   * again, from its terminal, still waits): a later one (or theirs) means they landed.
   */
  const started = (t: { at: string | null } | undefined) => (t?.at ? Date.parse(t.at) || 0 : 0)
  $effect(() => {
    if (!pending || !convo) return
    if (untrack(() => pendingAfter(id)) === undefined) setPendingAfter(id, started(convo.turns.at(-1)))
    if (atBottom) requestAnimationFrame(toBottom)
  })
  $effect(() => {
    const last = convo?.turns.at(-1)
    const after = pendingAfter(id)
    if (!pending || !last || after === undefined) return
    if (started(last) > after || last.prompt.trim() === pending.trim()) onlanded?.()
  })
  /** The rail's chip open: its popover, or its sheet on a phone. */
  type Drop = 'plan' | 'bg' | 'chain' | 'turns'
  let drop = $state<Drop | null>(null)
  // Over a drawer or a dialog, its Escape closes this first.
  $effect(() => {
    if (drop) return holdEscape(() => (drop = null))
  })
  /** The list of turns, searched; all of them read while it is open. */
  let query = $state('')
  function show(d: Drop) {
    drop = drop === d ? null : d
    if (drop === 'turns') turns = ALL
  }
  // Back at the bottom for a while, the list of turns closed: the last page again, so that a long
  // session's turns read once (the list, scrolling up) no longer render and travel at each read
  // (1000 turns: 166k nodes, 11 ms a read).
  const SETTLED_MS = 10_000
  $effect(() => {
    if (!atBottom || drop === 'turns' || turns <= PAGE) return
    const t = setTimeout(() => (turns = PAGE), SETTLED_MS)
    return () => clearTimeout(t)
  })
  const found = $derived(convo ? convo.turns.filter((t) => matches(t, query, remindersMode === 'shown')) : [])
  /** Back to the conversation, at that turn. */
  function jump(n: number) {
    drop = null
    atBottom = false
    requestAnimationFrame(() => document.getElementById(`turn-${n}`)?.scrollIntoView({ block: 'start' }))
  }

  /** Its background tasks: shown while one runs, or one ended in the last minutes, or open. */
  const background = $derived(convo?.background ?? [])
  const bgRunning = $derived(background.filter((b) => b.state === 'running'))
  const bgOpen = $derived(drop === 'bg')
  /** The time, every second while it works or a task runs: the call under way counts up. */
  const now = $derived(working || bgRunning.length > 0 ? clock(1000).now : Date.now())
  const bgShown = $derived(bgOpen || bgRunning.length > 0 || background.some((b) => b.ended && now - Date.parse(b.ended) < 10 * 60_000))
  /** The call under way: the last turn's last running one. */
  const running = $derived.by(() => {
    const entries = convo?.turns.at(-1)?.entries ?? []
    for (let i = entries.length - 1; i >= 0; i--) {
      const e = entries[i]
      if (e.type === 'tool' && e.state === 'running' && !e.ask && !e.proposal && !e.propose && !e.assistant) return e
    }
    return null
  })
  const live = $derived(working ? (convo?.live ?? null) : null)
  let stopping = $state(false)
  async function stop() {
    stopping = true
    try {
      await interruptAgent(id)
    } catch (e) {
      error = String(e)
    } finally {
      stopping = false
    }
  }

  /** Its plan, while a step is left. */
  const plan = $derived(convo?.plan ?? [])
  /**
   * What it published to claude.ai (artifacts, Claude Docs), as Claude Desktop shows them: a card
   * at each one's last call of a turn (`publishedCards`), the other calls steps.
   */
  const pubCards = $derived(new Map<ConversationEntry, Published>((convo?.turns ?? []).flatMap((t) => [...publishedCards(t.entries, convo?.published ?? [])])))
  const pubOwn = $derived(new Set(pubCards.keys()))
  /** Each turn's last plan call: its checklist, in the conversation (`lastPlanCall`). */
  const shownPlans = $derived(new Set<ConversationEntry>((convo?.turns ?? []).flatMap((t) => lastPlanCall(t.entries) ?? [])))
  const planDone = $derived(plan.filter((p) => p.status === 'completed').length)
  const planNow = $derived(plan.find((p) => p.status === 'in_progress') ?? plan.find((p) => p.status !== 'completed'))
  const planShown = $derived(plan.length > 0 && planDone < plan.length)

  /** Its plans proposed (plan mode), in order: the last one is answered; each shows its changes since the one before. */
  const proposals = $derived((convo?.turns ?? []).flatMap((t) => t.entries.flatMap((e) => (e.type === 'tool' && e.proposal ? [e.proposal] : []))))
  /**
   * Its changes of Prism waiting for you (`prism mcp`), each to the call waiting for it: by the
   * reason the call gave (the proposal keeps it), or the id `prism_wait_proposal` waits for. A
   * call of an earlier turn still without its answer (its CLI stopped meanwhile) waits no more.
   */
  const mine = $derived(mcpProposals(shared.snapshot).filter((p) => p.agent === id))
  const proposalOf = (call: ConversationEntry) => {
    const what = call.type === 'tool' && call.state === 'running' ? call.what?.trim() : undefined
    return what ? mine.find((p) => `#${p.id}` === what || p.why.trim() === what) : undefined
  }
  const lastEntries = $derived(convo?.turns.at(-1)?.entries ?? [])
  const lastPlan = $derived(proposals.at(-1)?.call)
  const before = (call: string) => {
    const i = proposals.findIndex((p) => p.call === call)
    return i > 0 && proposals[i - 1].text ? proposals[i - 1].text : null
  }
  /** Its long answers commented on (`[agents] comment_answers`). */
  const commentAnswers = $derived(agentsSettings().comment_answers ?? true)

  /**
   * A link in its conversation to an MR or a ticket Prism shows opens its panel (on the computer, as in
   * its Terminal); any other — and with ⇧ or ⌘ — goes on to the browser (main.ts).
   */
  function onlink(e: MouseEvent) {
    const a = (e.target as HTMLElement | null)?.closest?.('a[href]')
    if (!a || e.defaultPrevented || e.shiftKey || e.metaKey || e.ctrlKey || !isDesktop()) return
    if (openInPrism(a.getAttribute('href') ?? '')) e.preventDefault()
  }

  /** Its chain (Then…), while it has one. */
  const chain = $derived(agent ? chainOf(agent.id) : undefined)
  const chainHeld = $derived(!!chain && chain.runs[chain.current]?.state === 'held')
  const chainDone = $derived(chain ? chain.runs.filter((r) => r.state === 'done' || r.state === 'skipped' || r.state === 'failed').length : 0)

  /** A phone: the terminal's lines, unfolded under what it does. */
  let peek = $state(false)
  /**
   * Its view, as Claude Desktop's (`[agents] chat_view`, or the one this Chat switched to): `summary`,
   * its words and your prompts, a line per turn for what it did; `normal`, its steps folded, the turn
   * under way showing its last ones; `verbose`, a line per call. `normal` with `fold_steps` off
   * (before `chat_view`) reads as `verbose`.
   */
  const configuredView = $derived.by((): ChatViewMode => {
    const v = agentsSettings().chat_view ?? 'normal'
    return v === 'normal' && agentsSettings().fold_steps === false ? 'verbose' : v
  })
  const view = $derived(chosenViews[id] ?? configuredView)
  const fold = $derived(view !== 'verbose')
  const VIEWS: [ChatViewMode, string, string][] = [
    ['summary', tr('Summary'), tr('Its words and your prompts; a line per turn for what it did')],
    ['normal', tr('Normal'), tr('Its steps folded between its words, its edits shown')],
    ['verbose', tr('Verbose'), tr('Each of its calls on a line')],
  ]
  /** A turn's line in the summary view: the files it edited, its commands. */
  function didLine(turn: ConversationTurn): { text: string; added: number; removed: number; failed: number } | null {
    const s = summarize(turn)
    if (!s.files.length && !s.commands) return null
    const parts = [
      ...(s.files.length ? [s.files.length === 1 ? tr('Edited {file}', { file: base(s.files[0].path) }) : tr('Edited {n} files', { n: s.files.length })] : []),
      ...(s.commands ? [tn(s.commands, '{n} command', '{n} commands')] : []),
    ]
    return { text: parts.join(' · '), added: s.files.reduce((a, f) => a + f.added, 0), removed: s.files.reduce((a, f) => a + f.removed, 0), failed: s.failed }
  }
  /**
   * What Claude Code sent it besides your words (`[agents] chat_reminders`): its reminders, a
   * hook's context. `marker`, out of the conversation, a ⓘ at the end of the turn; `hidden`,
   * never; `shown`, where they came (a call's in its detail).
   */
  const remindersMode = $derived(agentsSettings().chat_reminders ?? 'marker')
  /**
   * Prism's assistant's thread: its « — » (nothing worth a word) never shows, nor do the turns
   * Prism started on its own (a batch of events, a brief) beyond what it said in them — no header
   * left alone, no reminder marker.
   */
  const assistantChat = $derived(!!agent && isAssistant(agent))
  const told = (entries: ConversationEntry[]) => entries.filter((e) => (remindersMode === 'shown' || e.type !== 'reminder') && !(assistantChat && silentReply(e)))
  /** A turn Prism started in its assistant's thread, with nothing said in it: left out once over. */
  const unsaid = (turn: ConversationTurn) => assistantChat && fromPrism(turn) && !told(turn.entries).some((e) => e.type !== 'reminder' && e.type !== 'thinking')
  type Told = { what: string; label: string | null; text: string }
  /** A turn's reminders, its calls' included, in their order. */
  function remindersOf(entries: ConversationEntry[]): Told[] {
    return entries.flatMap((e): Told[] => {
      if (e.type === 'reminder') return [{ what: e.source === 'hook' ? tr('Hook') : tr('Reminder'), label: e.label ?? null, text: e.text }]
      if (e.type === 'tool' && e.reminders?.length) return e.reminders.map((text) => ({ what: tr('After {tool}', { tool: e.tool }), label: e.what, text }))
      return []
    })
  }
  /** A call shown as a line of its own (`entryRow`'s last case), not as a card. */
  const plainCall = (t: ConversationTool) => !t.proposal && !proposalCard({ type: 'tool', ...t }) && !t.ask && !t.aside && !t.assistant && t.kind !== 'agent'
  /** Prism's assistant's calls of `action` under way, in the conversation's order. */
  const assistantCalls = (action: string) => (convo?.turns ?? []).flatMap((t) => t.entries).filter((e): e is ConversationEntry & ConversationTool => e.type === 'tool' && e.state === 'running' && e.assistant === action)
  const headOf = (s: string) => s.split('\n')[0].trim().toLowerCase().replace(/…$/, '')
  /** A call names a proposal: its title (or ticket, source, text, prompt) as the call gave it. */
  const names = (c: ConversationTool, p: AssistantProposal) => {
    const what = headOf(c.what ?? '')
    return !!what && [p.title, p.text, p.ticket ?? '', p.source ?? ''].some((x) => !!x && (headOf(x).startsWith(what) || what.startsWith(headOf(x))))
  }
  /**
   * Prism's assistant's proposal a call shows: one still waiting past its call (`waiting`, its id),
   * unless an `assistant_wait` shows it since; a running one by its id (`assistant_wait`), else the
   * one its title names, else paired in order with the other calls of its kind no title names.
   */
  function assistantProposalOf(call: ConversationTool): AssistantProposal | undefined {
    if (!call.assistant) return undefined
    const mineAll = assistantProposals(shared.snapshot, id)
    if (call.state !== 'running') {
      let waiting: number | undefined
      try {
        const o = call.output ? JSON.parse(call.output) : null
        if (o?.status === 'waiting' && typeof o.id === 'number') waiting = o.id
      } catch {
        // not JSON: no proposal
      }
      if (waiting === undefined || assistantCalls('wait').some((c) => c.what === `#${waiting}`)) return undefined
      return mineAll.find((p) => p.id === waiting)
    }
    if (call.assistant === 'wait') return mineAll.find((p) => `#${p.id}` === call.what?.trim())
    const same = mineAll.filter((p) => p.action === call.assistant).sort((a, b) => a.id - b.id)
    const named = same.find((p) => names(call, p))
    if (named) return named
    const calls = assistantCalls(call.assistant)
    const unnamed = same.filter((p) => !calls.some((c) => names(c, p)))
    const others = calls.filter((c) => !same.some((p) => names(c, p)))
    const at = others.findIndex((c) => c === call || (c.at === call.at && c.what === call.what))
    return at >= 0 ? unnamed[at] : undefined
  }
  /** A reminder longer than this folds, a click shows it whole. */
  const REMINDER_LINES = 6
  const LIVE_SHOWN = 3

  function toBottom() {
    if (!pane || !laidOut()) return
    pane.scrollTop = pane.scrollHeight
    // Said at once: content drawn meanwhile may have scrolled it, its event read as yours.
    staying = leftAtEnd = false
    atBottom = true
  }
  // The terminal's lines under it come and go: at the bottom, it stays there.
  $effect(() => {
    if (!pane) return
    const seen = new ResizeObserver(() => {
      if (!laidOut()) hidden = true
      // Shown again: before it is painted.
      else if (atBottom || hidden) restore()
      laid = laidOut()
    })
    seen.observe(pane)
    return () => seen.disconnect()
  })
  /** Where it was scrolled to, last seen. */
  let top = 0
  /** Hidden since, its scroll lost: put back once. */
  let hidden = false
  function restore() {
    if (!pane || !laidOut()) return
    hidden = false
    if (atBottom) toBottom()
    else pane.scrollTop = anchor !== null ? pane.scrollHeight - anchor : top
  }
  /**
   * Left by a file it names, on a phone: back where you were, even from the bottom, what it said
   * meanwhile under it. Until the first read once back.
   */
  let staying = false
  /** Left so from its end. */
  let leftAtEnd = false
  const laidOut = () => !!pane && pane.clientHeight > 0
  function leave() {
    if (wide || !pane || !laidOut()) return
    top = pane.scrollTop
    staying = true
    leftAtEnd = atBottom
    atBottom = false
  }
  function settle() {
    if (!laidOut()) return
    staying = leftAtEnd = false
    onscroll()
  }
  function onscroll() {
    if (!pane || !laidOut()) return
    top = pane.scrollTop
    atBottom = !staying && pane.scrollHeight - pane.scrollTop - pane.clientHeight < 40
    noted()
    lineSeen()
    if (pane.scrollTop < NEAR_TOP) earlier()
  }
  /**
   * Earlier turns, read as you scroll up near the top: 30 more each time, until its session's
   * first. The view stays where it was (`anchor`: its distance from the bottom), and while the
   * top is still in sight, the next ones follow.
   */
  const NEAR_TOP = 400
  let older = $state(false)
  let anchor: number | null = null
  const more = $derived(!!convo && (convo.total > convo.turns.length || convo.partial) && turns < ALL)
  function earlier() {
    if (older || !more || !pane || !laidOut()) return
    older = true
    anchor = pane.scrollHeight - pane.scrollTop
    turns = Math.min(ALL, turns + PAGE)
  }
  function landed() {
    // Hidden meanwhile: once back.
    if (!laidOut()) return
    if (pane && anchor !== null) pane.scrollTop = pane.scrollHeight - anchor
    anchor = null
    older = false
    if (pane && pane.scrollTop < NEAR_TOP) earlier()
  }

  type Row = { type: 'entry'; entry: ConversationEntry; key: string } | { type: 'reads'; tools: ConversationTool[]; key: string }
  /** A turn's entries (from its `from`th), the files read (searched) in a row as one line. */
  function rows(n: number, entries: ConversationEntry[], from = 0): Row[] {
    const out: Row[] = []
    entries.forEach((e, i) => {
      const key = `${n}:${from + i}`
      const last = out[out.length - 1]
      if (e.type === 'tool' && e.kind === 'read' && e.state !== 'failed') {
        if (last?.type === 'reads') last.tools.push(e)
        else out.push({ type: 'reads', tools: [e], key })
      } else out.push({ type: 'entry', entry: e, key })
    })
    return out.map((r) => (r.type === 'reads' && r.tools.length === 1 ? { type: 'entry', entry: { type: 'tool', ...r.tools[0] }, key: r.key } : r))
  }

  const BG_ICONS: Record<BackgroundTask['kind'], IconName> = { command: 'terminal', agent: 'group', monitor: 'activity' }
  const BG_LABEL: Record<BackgroundTask['kind'], string> = { command: tr('Command'), agent: tr('Subagent'), monitor: tr('Monitor') }
  const BG_STATE: Record<BackgroundTask['state'], string> = { running: tr('running'), completed: tr('done'), failed: tr('failed'), stopped: tc('chat', 'stopped') }
  const BG_TONE: Record<BackgroundTask['state'], string> = { running: 'info', completed: 'ok', failed: 'ko', stopped: '' }
  /** How long it has run, or ran. */
  const ran = (b: BackgroundTask) => (b.at ? dur(Math.max(0, (b.ended ? Date.parse(b.ended) : now) - Date.parse(b.at))) : '')
  const ICONS: Record<ConversationTool['kind'], IconName> = { read: 'files', write: 'edit', command: 'terminal', web: 'web', agent: 'group', other: 'code' }
  const time = (iso: string | null) => (iso ? new Date(iso).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) : '')
  const toggle = (key: string) => (open[key] = !open[key])
  /** Which of the runs starting at `starts` holds the `at`th entry (-1: none). */
  const holding = (starts: number[], at: number | null) => (at === null ? -1 : starts.findLastIndex((s) => s <= at))
  /** A call's detail is open: as you left it, else an edit's diff (as Claude Desktop shows it). */
  const isOpen = (key: string, t: ConversationTool) => open[key] ?? shownEdit({ type: 'tool', ...t })
  const toggleCall = (key: string, t: ConversationTool) => (open[key] = !isOpen(key, t))
  /** A prompt of yours back in its box (what was typed there goes after it), to change and send. */
  function again(text: string) {
    const typed = draftOf(id).trim()
    setDraft(id, typed && typed !== text ? `${text}\n\n${typed}` : text)
    toastInfo(tr('In the box: change it, then send'))
  }
  /** A diff longer than this shows its first lines, the rest on a click. */
  const DIFF_SHOWN = 14
  const detailed = (t: ConversationTool) => !!t.output || t.diff.length > 0 || !!t.sub || (remindersMode === 'shown' && !!t.reminders?.length)
  /** A subagent still at work: its call under way, or its task in the background. */
  const busy = (t: ConversationTool) => t.state === 'running' || !!t.sub?.running
  /** A subagent's task in the background (Claude Code launches them so), found by its description. */
  const taskOf = (t: ConversationTool) => (t.what ? background.findLast((b) => b.kind === 'agent' && b.what === t.what) : undefined)
  /** How long a subagent has worked, or worked: its task's time when it ran in the background. */
  function worked(t: ConversationTool): string {
    const b = taskOf(t)
    if (b) return ran(b)
    if (t.state === 'running') return since(t.at)
    return t.ms !== null && t.ms >= 1000 ? dur(t.ms) : ''
  }
  /** A time: tenths under 10 s. */
  const dur = (ms: number) => (ms < 10_000 ? `${(ms / 1000).toFixed(1)}s` : span(ms))
  const since = (at: string | null) => (at ? dur(Math.max(0, now - Date.parse(at))) : '')
  const tokens = (n: number) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${Math.round(n / 1e3)}k` : `${n}`)
  /** A folded run's counts, the failed ones apart. */
  function counts(entries: ConversationEntry[]): { text: string; steps: number; failed: number; added: number; removed: number } {
    const s = sumSteps(entries)
    const parts = [
      s.read ? (s.read < 2 ? tr('{n} read', { n: s.read }) : tc('plural', '{n} read', { n: s.read })) : null,
      s.edited ? (s.edited < 2 ? tr('{n} edited', { n: s.edited }) : tc('plural', '{n} edited', { n: s.edited })) : null,
      s.commands ? tn(s.commands, '{n} command', '{n} commands') : null,
      s.others ? tn(s.others, '{n} other', '{n} others') : null,
    ]
    return { text: parts.filter(Boolean).join(' · '), steps: s.steps, failed: s.failed, added: s.added, removed: s.removed }
  }
  /**
   * A prompt's bubble: its words, and its images (those Prism attached, named by their path in
   * them; those pasted in its CLI, whose `[Image #n]` marks go).
   */
  function bubble(text: string, pasted?: PastedImages): { text: string; images: PromptImage[] } {
    const p = promptImages(text)
    const images: PromptImage[] = p.images.map((path) => ({ key: path, name: base(path), load: () => agentAttachment(id, path) }))
    if (!pasted) return { text: p.text, images }
    for (let n = 0; n < pasted.count; n++) images.push({ key: `#${n}`, name: tr('Image #{n}', { n: n + 1 }), load: () => agentPastedImage(id, pasted.line, n, pasted.part ?? 0) })
    return { text: p.text.replace(/\[Image #\d+\] ?/g, '').trim(), images }
  }
  /** What a turn took, once over, and the model that answered it. */
  function took(turn: { at: string | null; last: string | null; tokens: number; cost: number | null; model: string | null }): string {
    const ms = turn.at && turn.last ? Date.parse(turn.last) - Date.parse(turn.at) : null
    return [ms !== null && ms >= 0 ? span(ms) : null, turn.tokens ? tr('{n} tokens', { n: tokens(turn.tokens) }) : null, turn.cost !== null ? `$${turn.cost.toFixed(2)}` : null, turn.model ? modelName(turn.model) : null].filter(Boolean).join(' · ')
  }
</script>


<!-- Your prompt as a bubble, the images it attaches shown in it. -->
{#snippet newLine()}<div class="newline" role="separator" aria-label={tr('New since you last read it')}>{tr('New')}</div>{/snippet}
{#snippet prompt(cls: string, text: string, pasted?: PastedImages)}
  {@const p = bubble(text, pasted)}
  {#if cls === 'me' && p.text.trim()}
    <!-- Your prompt, its actions on hover as in Claude Desktop: copy it, or put it back in the box to change and send again. -->
    <div class="mine">
      <div class={cls}>{#if p.images.length}<PromptImages images={p.images} />{/if}{p.text}</div>
      <div class="acts">
        <button onclick={() => copy(p.text, tr('Copied'))} title={tr('Copy your prompt')} aria-label={tr('Copy your prompt')}><Icon name="copy" size={12} /></button>
        {#if wide && typing}<button onclick={() => again(p.text)} title={tr('Put it back in the box, to change and send again')} aria-label={tr('Put it back in the box, to change and send again')}><Icon name="edit" size={12} /></button>{/if}
      </div>
    </div>
  {:else}
    <div class={cls}>{#if p.images.length}<PromptImages images={p.images} />{/if}{p.text}</div>
  {/if}
{/snippet}

<!-- A reminder: what sent it, then its text, folded past a few lines. -->
{#snippet reminder(r: Told, key: string)}
  {@const long = r.text.split('\n').length > REMINDER_LINES || r.text.length > 600}
  <div class="rm">
    <span class="rh"><b>{r.what}</b>{#if r.label}<bdi>{r.label}</bdi>{/if}</span>
    {#if long}<button class="rtx" class:clamp={!open[key]} onclick={() => toggle(key)} aria-expanded={!!open[key]} title={open[key] ? undefined : tr('Show it whole')}>{r.text}</button>
    {:else}<pre class="rtx">{r.text}</pre>{/if}
  </div>
{/snippet}

{#snippet entryRow(row: Row)}
  {#if row.type === 'reads'}
    <button class="tool" onclick={() => toggle(row.key)} aria-expanded={!!open[row.key]}>
      <Icon name="files" /><b>{tc('chat', 'Read')}</b><span class="what">{tn(row.tools.length, '{n} file', '{n} files')}</span>
      <span class="st ok"><Icon name="check" /></span>
    </button>
    {#if open[row.key]}
      <div class="reads">{#each row.tools as t, i (i)}{@const f = fileOf(t)}<div><b>{t.tool}</b> {#if f}<FileName host={{ id, open: openFiles }} file={f} text={t.what ?? ''} />{:else}{t.what ?? ''}{/if}</div>{/each}</div>
      {#if remindersMode === 'shown'}{#each remindersOf(row.tools.map((t) => ({ type: 'tool' as const, ...t }))) as r, i (i)}{@render reminder(r, `${row.key}:r${i}`)}{/each}{/if}
    {/if}
  {:else if row.entry.type === 'text'}
    {@const said = row.entry.text}
    <div class="said-box">
      {#if commentAnswers && acts && commentable(said)}
        <div class="ai"><CommentedAnswer {id} text={said} {acts} {typing} /></div>
      {:else}
        <div class="ai"><Markdown text={said} reading mrs scope={mrScope} /></div>
      {/if}
      <!-- Its words copied as written (Markdown), as Claude Desktop's copy under an answer. -->
      <button class="cp" onclick={() => copy(said, tr('Copied'))} title={tr('Copy its answer (Markdown)')} aria-label={tr('Copy its answer (Markdown)')}><Icon name="copy" size={12} /></button>
    </div>
  {:else if row.entry.type === 'note'}
    <div class="note">{row.entry.text}</div>
  {:else if row.entry.type === 'error'}
    <!-- An API error that ended its turn (« API Error: 529 Overloaded »): an error, not its words. -->
    <div class="apierr" role="alert"><Icon name="warning" /><span>{row.entry.text}</span></div>
  {:else if row.entry.type === 'reminder'}
    {@render reminder(remindersOf([row.entry])[0], `${row.key}:r`)}
  {:else if row.entry.type === 'thinking'}
    {@const th = row.entry}
    <button class="think" class:open={!!open[row.key]} onclick={() => th.text && toggle(row.key)} aria-expanded={th.text ? !!open[row.key] : undefined} disabled={!th.text}>
      <span class="tt">{tr('Thought')}{#if th.ms !== null && th.ms >= 1000}{` · ${dur(th.ms)}`}{/if}</span>
      {#if th.text}<span class="tx">{th.text}</span>{/if}
    </button>
  {:else if row.entry.proposal}
    {@const p = row.entry.proposal}
    <PlanCard {id} plan={p} previous={before(p.call)} latest={p.call === lastPlan} {acts} {typing} onwide={onplan} />
  {:else if proposalCard(row.entry)}
    <ProposalCard call={row.entry} proposal={proposalOf(row.entry)} old={!lastEntries.includes(row.entry)} />
  {:else if row.entry.ask}
    <QuestionCard {id} ask={row.entry.ask} status={row.entry.state} {acts} {typing} {passkey} />
  {:else if row.entry.assistant === 'tell'}
    <!-- A line the assistant said on its own (assistant_tell): as the phone and its push show it. -->
    <div class="note told"><Icon name="sparkles" /> {row.entry.what ?? ''}</div>
  {:else if row.entry.assistant}
    <AssistantCard call={row.entry} proposal={assistantProposalOf(row.entry)} {acts} />
  {:else if row.entry.aside}
    <!-- A task flagged in passing (suggest_task): its card, where the agent saw it; done in its session (done_task): one line under it, not its card again; withdrawn (dismiss_task): struck out. -->
    {@const call = row.entry}
    {@const line = asideOfCall(call)}
    {#if isDoneCall(call)}<div class="note"><Icon name="check" /> {tr('Done in passing')}: {line?.title ?? call.what ?? ''}{line?.why ? ` — ${line.why}` : ''}{call.state === 'failed' && call.output ? ` — ${call.output}` : ''}</div>
    {:else if line && isSuggest(call)}<AsideCard a={line} chat />
    {:else if line}<AsideCard a={line} chat withdrawn />
    {:else}<div class="note"><Icon name="aside" /> {isSuggest(call) ? tr('In passing') : tr('Withdrawn')}: {call.what ?? ''}{call.state === 'failed' && call.output ? ` — ${call.output}` : ''}</div>{/if}
  {:else if pubCards.has(row.entry)}
    <!-- What it published to claude.ai: its card, as Claude Desktop's (claude.ai cannot be framed: Prism shows its page from its files, a Doc as created). -->
    {@const p = pubCards.get(row.entry)!}
    {@const pk = `pub:${row.key}`}
    {@const doc = p.kind === 'doc'}
    <div class="pub" class:failed={row.entry.state === 'failed'}>
      <div class="ph">
        <Icon name={doc ? 'logs' : 'web'} />
        <span class="pk">{doc ? tr('Claude Doc') : tr('Artifact')}</span>
        {#if p.url && !isDesktop()}
          <!-- On the phone, the whole card opens it on claude.ai (the browser, or the Claude app). -->
          <a class="pt" href={p.url} target="_blank" rel="noopener" onclick={linkOnly}>{p.title ?? (doc ? tr('Untitled Doc') : tr('Untitled artifact'))}</a>
        {:else}
          <b title={p.title ?? ''}>{p.title ?? (doc ? tr('Untitled Doc') : tr('Untitled artifact'))}</b>
        {/if}
        {#if row.entry.state === 'running'}<span class="dot warn pulse"></span>{:else if row.entry.state === 'failed'}<span class="st ko"><Icon name="fail" /></span>{/if}
        <span class="grow"></span>
        {#if !doc && p.page && onweb}<button class="btn sm" onclick={() => onweb(p.page!)} title={tr('Its page in the Web tab, from the files it was published from')}>{tr('Show')}</button>{/if}
        {#if doc && p.markdown}<button class="btn sm" onclick={() => toggle(pk)} aria-expanded={!!open[pk]}>{open[pk] ? tr('Hide') : tr('Show')}</button>{/if}
        {#if p.url && isDesktop()}<button class="btn sm" onclick={() => invoke('claude_open', { url: p.url }).catch((e) => toastError(String(e)))} title={tr('Live, in a claude.ai window of Prism (sign in once)')}>{tr('Live')}</button>{/if}
        {#if p.url}<button class="btn sm ghost" onclick={() => openLink(p.url!)} title={p.url}>claude.ai <Icon name="external" size={11} /></button>{/if}
      </div>
      {#if p.changes}
        <div class="pn">{doc && !p.markdown ? tn(p.changes, 'Changed once in this session (created in another).', 'Changed {n} times in this session (created in another).') : doc ? tn(p.changes, 'Changed once on claude.ai since it was created: shown here as created.', 'Changed {n} times on claude.ai since it was created: shown here as created.') : tn(p.changes, 'Changed once on claude.ai since it was published from its files: its page here is behind.', 'Changed {n} times on claude.ai since it was published from its files: its page here is behind.')}</div>
      {/if}
      {#if doc && p.markdown && open[pk]}<div class="pmd"><Markdown text={p.markdown} reading mrs scope={mrScope} /></div>{/if}
    </div>
  {:else if row.entry.todos?.length && shownPlans.has(row.entry)}
    <!-- Its plan where it changed, as Claude Desktop's checklist: a turn's last plan call. -->
    {@const steps = row.entry.todos}
    {@const done = steps.filter((p) => p.status === 'completed').length}
    <div class="todo">
      <div class="th"><Icon name="queue" size={12} /><b>{tr('Its tasks')}</b><span>{tr('{done} of {total} done', { done, total: steps.length })}</span></div>
      <ul class="steps">
        {#each steps as p, i (i)}<li class={p.status}><span class="ck"><Icon name={p.status === 'completed' ? 'check' : p.status === 'in_progress' ? 'running' : 'pending'} size={11} /></span>{p.text}</li>{/each}
      </ul>
    </div>
  {:else if row.entry.kind === 'agent'}
    {@const t = row.entry}
    {@const b = busy(t)}
    {@const shown = !!t.sub && (open[row.key] || b)}
    <div class="subagent" class:run={b} class:failed={t.state === 'failed'}>
      <button class="sh" onclick={() => t.sub && toggle(row.key)} aria-expanded={t.sub ? shown : undefined} title={t.sub ? (shown ? tr('Hide its calls') : tr('Show its calls')) : undefined}>
        <Icon name="group" /><b>{t.agent ?? tr('Subagent')}</b><span class="w">{t.what ?? ''}</span>
        {#if t.sub}<span class="n">{tn(t.sub.count, '{n} call', '{n} calls')}</span>{/if}
        {#if worked(t)}<span class="dur">{worked(t)}</span>{/if}
        {#if b}<span class="pill info st running"><span class="dot info pulse"></span>{tr('running')}</span>{:else if t.state === 'failed' || taskOf(t)?.state === 'failed'}<span class="st ko"><Icon name="fail" /></span>{:else}<span class="st ok"><Icon name="check" /></span>{/if}
      </button>
      {#if shown && t.sub}
        <div class="sub">
          {#if t.sub.count > t.sub.steps.length}<div class="more">{tr('{n} earlier calls', { n: t.sub.count - t.sub.steps.length })}</div>{/if}
          {#each t.sub.steps as s, i (i)}
            <div><b>{s.tool}</b><span class="m">{s.what ?? ''}</span>{#if s.state === 'running'}<span class="dot warn pulse"></span>{:else if s.state === 'failed'}<span class="st ko"><Icon name="fail" /></span>{:else}<span class="st ok"><Icon name="check" /></span>{/if}</div>
          {/each}
          {#if t.sub.said}<div class="said">{t.sub.said}</div>{/if}
        </div>
      {:else if t.sub?.said}
        <div class="said1">{t.sub.said}</div>
      {/if}
    </div>
  {:else}
    {@const t = row.entry}
    {@const f = fileOf(t)}
    <div class="tr" class:named={f} class:joined={t.diff.length > 0 && isOpen(row.key, t)}>
    <button class="tool" class:failed={t.state === 'failed'} class:edit={t.diff.length > 0} class:opened={detailed(t) && isOpen(row.key, t)} onclick={() => detailed(t) && toggleCall(row.key, t)} aria-expanded={detailed(t) ? isOpen(row.key, t) : undefined}>
      <Icon name={ICONS[t.kind]} /><b>{t.tool}</b><span class="what" class:path={t.kind === 'write' || t.kind === 'read'}><bdi>{t.what ?? ''}</bdi></span>
      {#if t.added || t.removed}<span class="n"><i class="add">+{t.added}</i> <i class="del">−{t.removed}</i></span>{/if}
      {#if t.sub}<span class="n">{tn(t.sub.count, '{n} call', '{n} calls')}</span>{/if}
      {#if t.state === 'running' && t.at}<span class="dur">{since(t.at)}</span>{:else if t.ms !== null && t.ms >= 1000}<span class="dur">{dur(t.ms)}</span>{/if}
      {#if t.state === 'running'}<span class="st run"><span class="dot warn pulse"></span></span>{:else if t.state === 'failed'}<span class="st ko"><Icon name="fail" /></span>{:else}<span class="st ok"><Icon name="check" /></span>{/if}
    </button>
    {#if f}<button class="go" onclick={() => openNamed({ id, open: openFiles }, f)} title={tr('Open {file} in Files', { file: t.what ?? f.path })} aria-label={tr('Open {file} in Files', { file: t.what ?? f.path })}><Icon name="files" size={12} /></button>{/if}
    </div>
    {#if t === running && live?.output.length}
      <pre class="out">{live.output.join('\n')}</pre>
    {/if}
    {#if t.sub && (open[row.key] || t.state === 'running')}
      <div class="sub">
        {#if t.sub.count > t.sub.steps.length}<div class="more">{tr('{n} earlier calls', { n: t.sub.count - t.sub.steps.length })}</div>{/if}
        {#each t.sub.steps as s, i (i)}
          <div><b>{s.tool}</b><span class="m">{s.what ?? ''}</span>{#if s.state === 'running'}<span class="dot warn pulse"></span>{:else if s.state === 'failed'}<span class="st ko"><Icon name="fail" /></span>{:else}<span class="st ok"><Icon name="check" /></span>{/if}</div>
        {/each}
        {#if t.sub.said}<div class="said">{t.sub.said}</div>{/if}
      </div>
    {/if}
    {#if isOpen(row.key, t)}
      {#if t.diff.length}
        {@const whole = !!open[`${row.key}:all`] || t.diff.length <= DIFF_SHOWN + 2}
        <div class="diff">
          {#each whole ? t.diff : t.diff.slice(0, DIFF_SHOWN) as l, i (i)}<div class:add={l[0] === '+'} class:del={l[0] === '-'}>{l}</div>{/each}
          {#if !whole}<button class="all" onclick={() => (open[`${row.key}:all`] = true)}>{tr('{n} more lines', { n: t.diff.length - DIFF_SHOWN })}</button>{/if}
        </div>
      {/if}
      {#if t.output}<pre class="out">{t.output}</pre>{/if}
      {#if remindersMode === 'shown' && t.reminders?.length}
        {#each remindersOf([row.entry]) as r, i (i)}{@render reminder(r, `${row.key}:r${i}`)}{/each}
      {/if}
    {/if}
  {/if}
  <!-- A card's (plan, proposal, question, in passing, subagent): under it; a plain call's are in its detail. -->
  {#if remindersMode === 'shown' && row.type === 'entry' && row.entry.type === 'tool' && row.entry.reminders?.length && !plainCall(row.entry)}
    {#each remindersOf([row.entry]) as r, i (i)}{@render reminder(r, `${row.key}:r${i}`)}{/each}
  {/if}
{/snippet}

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions : the links' clicks (Enter on a link clicks it too) -->
<div class="chat" class:wide onclick={onlink}>
  {#if planShown || (background.length && bgShown) || chain || (convo && convo.turns.length > 0)}
    <div class="rail" role="toolbar" aria-label={tr('Its plan, background tasks, chain and turns')}>
      {#if planShown}
        <button class="rc" class:open={drop === 'plan'} onclick={() => show('plan')} aria-expanded={drop === 'plan'} title="{tr('Its plan')}{planNow ? `: ${planNow.text}` : ''}">
          <Icon name="queue" /><b>{planDone}/{plan.length}</b><span class="prog"><i style:width="{(planDone / plan.length) * 100}%"></i></span><span class="c">{planNow?.text ?? ''}</span>
        </button>
      {/if}
      {#if background.length && bgShown}
        {@const last = background.at(-1)}
        <button class="rc" class:open={bgOpen} onclick={() => show('bg')} aria-expanded={bgOpen} title={tr('Its background tasks: commands, subagents, monitors')}>
          {#if bgRunning.length}<span class="dot info pulse"></span><b>{bgRunning.length}</b> {tr('in the background')}{:else}<Icon name="running" />{tr('Background')}{#if last}<span class="pill st {BG_TONE[last.state]}">{BG_STATE[last.state]}</span>{/if}{/if}
        </button>
      {/if}
      {#if chain}
        <button class="rc" class:open={drop === 'chain'} class:held={chainHeld} onclick={() => show('chain')} aria-expanded={drop === 'chain'} title={tr('Its chain: the steps after its work')}>
          ⛓ {chainHeld ? tr('Then: your go') : chainActive(chain) ? `${tr('Then')} ${chainDone}/${chain.steps.length}` : tr('Then: over')}
        </button>
      {/if}
      <span class="grow"></span>
      {#if convo?.turns.length}
        <span class="views" role="radiogroup" aria-label={tr('Its view')}>
          {#each VIEWS as [v, label, hint] (v)}
            <button role="radio" aria-checked={view === v} class:on={view === v} onclick={() => (chosenViews[id] = v)} title={hint}>{label}</button>
          {/each}
        </span>
      {/if}
      {#if convo && convo.total > 1}
        <button class="rc" class:open={drop === 'turns'} onclick={() => show('turns')} aria-expanded={drop === 'turns'} title={tr('Its turns, searched')}><Icon name="search" /><b>{convo.total}</b> {tr('turns')}</button>
      {/if}
    </div>
  {/if}
  {#if drop}
    <button class="scrim" onclick={() => (drop = null)} aria-label={tr('Close')} tabindex="-1"></button>
    <div class="drop" class:sheet={!wide} class:right={drop === 'turns'} role="dialog">
      {#if !wide}<div class="grab"></div>{/if}
      {#if drop === 'plan'}
        <div class="dh"><b>{tr('Plan')}</b><span>{tr('{done} of {total} done', { done: planDone, total: plan.length })}</span></div>
        <ul class="steps">
          {#each plan as p, i (i)}<li class={p.status}><span class="ck"><Icon name={p.status === 'completed' ? 'check' : p.status === 'in_progress' ? 'running' : 'pending'} size={11} /></span>{p.text}</li>{/each}
        </ul>
      {:else if drop === 'bg'}
        <div class="dh"><b>{tr('Background')}</b><span>{bgRunning.length ? tr('{n} running', { n: bgRunning.length }) : tr('none running')}</span></div>
        <ul class="tasks">
          {#each background as b, i (i)}
            <li class={b.state}>
              <span class="row">
                <Icon name={BG_ICONS[b.kind]} title={BG_LABEL[b.kind]} />
                <span class="w" title={b.what ?? ''}>{b.what ?? BG_LABEL[b.kind]}</span>
                {#if b.kind === 'monitor' && b.events}<span class="meta">{tn(b.events, '{n} event', '{n} events')}</span>{/if}
                <span class="meta">{ran(b)}</span>
                <span class="pill st {BG_TONE[b.state]}">{#if b.state === 'running'}<span class="dot info pulse"></span>{/if}{BG_STATE[b.state]}</span>
              </span>
              {#if b.summary}<span class="sum">{b.summary}</span>{/if}
            </li>
          {/each}
        </ul>
      {:else if drop === 'chain' && agent}
        <div class="dh"><b>{tr('Then')}</b><span>{tr('the steps after its work')}</span></div>
        <AgentChain {agent} />
      {:else if drop === 'turns' && convo}
        <!-- svelte-ignore a11y_autofocus : opened to search -->
        <input type="search" bind:value={query} placeholder={tr('Search the conversation')} enterkeyhint="search" autofocus={wide} />
        <div class="list">
          {#each [...found].reverse() as turn (turn.n)}
            {@const s = summarize(turn)}
            <button class="card" class:cur={turn === convo.turns[convo.turns.length - 1] && working} onclick={() => jump(turn.n)}>
              <span class="top"><b>#{turn.n}</b> {time(turn.at)}{#if s.ms !== null}{` · ${span(s.ms)}`}{/if}</span>
              <span class="p">{turn.prompt || tr('(its start not read)')}</span>
              {#if s.files.length || s.commands}
                <span class="chips">
                  {#each s.files.slice(0, 4) as f (f.path)}<i>{base(f.path)} <em class="add">+{f.added}</em> <em class="del">−{f.removed}</em></i>{/each}
                  {#if s.files.length > 4}<i>{tr('+{n} files', { n: s.files.length - 4 })}</i>{/if}
                  {#if s.commands}<i class:ko={s.failed > 0}>{tn(s.commands, '{n} command', '{n} commands')}{#if s.failed}{` · ${s.failed} `}<Icon name="fail" size={10} />{/if}</i>{/if}
                </span>
              {/if}
              {#if s.last}<span class="sum">{s.last}</span>{/if}
            </button>
          {:else}
            <p class="muted">{tr('No turn says “{query}”.', { query })}</p>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
  <!-- On the computer, its text size (`[agents] chat_font_size`, 13.5 the base): the conversation scaled. -->
  <div class="pane" bind:this={pane} {onscroll} style:zoom={wide && chatFontSize() !== 13.5 ? chatFontSize() / 13.5 : undefined}>
    <div class="tonew">{#if lineAbove}<button onclick={() => newLineEl()?.scrollIntoView({ block: 'start' })} title={tr('To what came since you last read it')}><Icon name="up" size={11} /> {tr('New')}</button>{/if}</div>
    {#if convo === undefined && !error}
      <State kind="loading" lines={4} />
    {:else if convo === null}
      {#if agent?.legs?.length}<ChatLegs {agent} />{/if}
      <p class="muted">{tr('No conversation to read yet: its CLI keeps none, or it has not started. The Terminal tab shows it.')}</p>
    {:else if convo}
      <!-- Earlier turns come as you scroll up (`earlier`); above them, the CLIs it ran before (Continue with…). -->
      {#if !more && agent?.legs?.length}<ChatLegs {agent} />{/if}
      {#if more}
        <p class="muted earlier">{older ? tr('Loading earlier turns…') : tr('↑ Earlier turns')}</p>
      {:else if convo.partial}
        <p class="muted">{tr('Its oldest turns are beyond what Prism reads.')}</p>
      {/if}
      {#each convo.turns as turn (turn.n)}
        {@const under = working && turn === convo.turns[convo.turns.length - 1]}
        {@const prism = assistantChat && fromPrism(turn)}
        {#if !(unsaid(turn) && !under)}
        {@const fresh = newAt?.n === turn.n ? newAt : null}
        {@const freshAt = fresh && fresh.from !== null ? told(turn.entries.slice(0, fresh.from)).length : null}
        {#if fresh && freshAt === null}{@render newLine()}{/if}
        <!-- A turn, its header quiet as in Claude Desktop: shown on hover (always on a phone, and while it runs). -->
        <div class="turn" class:under>
        <div class="turnh" id="turn-{turn.n}"><b>#{turn.n}</b> {time(turn.at)}{#if prism}<span class="from">{tr('from Prism')}</span>{/if}<span class="ln"></span>{#if under}<span>{tr('under way')}</span>{:else if took(turn)}<span>{took(turn)}</span>{/if}</div>
        {#if turn.prompt}{@render prompt('me', turn.prompt, turn.pasted)}{/if}
        {#if view === 'summary'}
          <!-- Its words and cards, not its steps nor its edits: what it did, one line (a click: the normal view). -->
          {@const said = segments(told(turn.entries), pubOwn).filter((s) => s.type === 'one' && !shownEdit(s.entry))}
          {@const newSaid = freshAt === null ? -1 : said.findIndex((s) => s.type === 'one' && s.at >= freshAt)}
          {#each said as seg, i (seg.type === 'one' ? seg.at : -1)}
            {#if i === newSaid}{@render newLine()}{/if}
            {#if seg.type === 'one'}{@render entryRow({ type: 'entry', entry: seg.entry, key: `${turn.n}:${seg.at}` })}{/if}
          {/each}
          {#if freshAt !== null && newSaid < 0}{@render newLine()}{/if}
          {@const did = under ? null : didLine(turn)}
          {#if did}
            <button class="did" onclick={() => (chosenViews[id] = 'normal')} title={tr('Show its steps (the normal view)')}>
              <Icon name="edit" size={11} /><span>{did.text}</span>
              {#if did.added || did.removed}<i class="add">+{did.added}</i> <i class="del">−{did.removed}</i>{/if}
              {#if did.failed}<i class="ko">{did.failed} <Icon name="fail" size={10} /></i>{/if}
            </button>
          {/if}
        {:else if !fold}
          {@const all = rows(turn.n, told(turn.entries))}
          {@const newRow = holding(all.map((r) => Number(r.key.split(':')[1])), freshAt)}
          {#each all as row, i (row.key)}{#if i === newRow}{@render newLine()}{/if}{@render entryRow(row)}{/each}
        {:else}
          {@const segs = segments(told(turn.entries), pubOwn)}
          {@const newSeg = holding(segs.map((s) => (s.type === 'steps' ? s.from : s.at)), freshAt)}
          {#each segs as seg, si (seg.type === 'steps' ? `s${seg.from}` : `o${seg.at}`)}
            {#if si === newSeg}{@render newLine()}{/if}
            {#if seg.type === 'one'}
              {@render entryRow({ type: 'entry', entry: seg.entry, key: `${turn.n}:${seg.at}` })}
            {:else}
              {@const rs = rows(turn.n, seg.entries, seg.from)}
              {#if rs.length === 1}
                {@render entryRow(rs[0])}
              {:else}
                {@const gk = `g${turn.n}:${seg.from}`}
                {@const isLive = under && si === segs.length - 1}
                {@const c = counts(seg.entries)}
                {@const shown = isLive ? (open[gk] ? rs : rs.slice(-LIVE_SHOWN)) : open[gk] ? rs : []}
                <div class="work" class:live={isLive} class:open={shown.length > 0}>
                  <button class="wh" onclick={() => toggle(gk)} aria-expanded={!!open[gk]} title={open[gk] ? tr('Fold its steps') : tr('Show each of its steps')}>
                    <b>{tn(c.steps, '{n} step', '{n} steps')}</b>
                    <span class="bits">{c.text}{#if c.added || c.removed}{' '}<i class="add">+{c.added}</i> <i class="del">−{c.removed}</i>{/if}{#if c.failed}{' '}<i class="ko">{c.failed} <Icon name="fail" size={10} /></i>{/if}</span>
                    {#if isLive}<span class="dot warn pulse"></span>{/if}
                    <Icon name={open[gk] ? 'up' : 'down'} />
                  </button>
                  {#if shown.length}
                    <div class="in">
                      {#if isLive && !open[gk] && rs.length > LIVE_SHOWN}<button class="more" onclick={() => toggle(gk)}>{tr('{n} earlier', { n: rs.length - LIVE_SHOWN })}</button>{/if}
                      {#each shown as row (row.key)}{@render entryRow(row)}{/each}
                    </div>
                  {/if}
                </div>
              {/if}
            {/if}
          {/each}
        {/if}
        {#if remindersMode === 'marker' && !prism}
          {@const rm = remindersOf(turn.entries)}
          {#if rm.length}
            {@const rk = `rm${turn.n}`}
            <button class="rmk" class:open={!!open[rk]} onclick={() => toggle(rk)} aria-expanded={!!open[rk]} title={tr('What Claude Code sent it besides your words: its reminders, a hook’s context')}>ⓘ {tn(rm.length, '{n} reminder', '{n} reminders')}</button>
            {#if open[rk]}<div class="rms">{#each rm as r, i (i)}{@render reminder(r, `${rk}:${i}`)}{/each}</div>{/if}
          {/if}
        {/if}
        </div>
        {/if}
      {/each}
      {#if pending}{@render prompt('me pending', pending)}{/if}
    {/if}
    {#if error}<p class="err">{error}</p>{/if}
  </div>
  {#if !atBottom}<button class="down" onclick={toBottom} aria-label={tr('To the latest')}><Icon name="down" /></button>{/if}
  {#if working && convo !== undefined}
    <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events : the terminal's lines also have the Terminal tab -->
    <div class="status" class:peekable={tail.length > 0} onclick={(e) => tail.length && !(e.target as HTMLElement).closest('button') && (peek = !peek)}>
      <span class="dot warn pulse"></span>
      <b>{live?.verb ?? tr('Working…')}</b>
      {#if live?.detail.length}<span class="meta">{live.detail.join(' · ')}</span>{/if}
      {#if convo?.model}<span class="meta" title={tr('The model answering')}>{modelName(convo.model)}</span>{/if}
      <span class="act">{#if running}<b>{running.tool}</b> <bdi>{running.what ?? ''}</bdi>{/if}</span>
      {#if tail.length}<span class="meta" aria-hidden="true">{peek ? '▾' : '▴'}</span>{/if}
      {#if acts}<button class="btn sm esc" class:busy={stopping} onclick={stop} disabled={stopping} title={tr('Interrupt its turn: the agent stays, its prompt waits for you (Esc)')}>{#if stopping}<span class="spinner"></span>{tr('Interrupting…')}{:else}<Icon name="pause" size={11} />{tr('Interrupt')}<kbd>Esc</kbd>{/if}</button>{/if}
    </div>
    {#if peek && tail.length}
      <button class="live" onclick={onterminal} title={tr('The terminal: its menus')}>
        <span class="lbl"><span>{tr('Terminal · live')}</span><Icon name="expand" /></span>
        {#each tail as l, i (i)}<div class="tl">{l || ' '}</div>{/each}
      </button>
    {/if}
  {/if}
</div>

<style>
  /* Its glass (`--chat-blur`) on a layer behind it, as a block's (app.css). */
  .chat::before { content: ''; position: absolute; inset: 0; z-index: -1; backdrop-filter: var(--chat-blur); -webkit-backdrop-filter: var(--chat-blur); pointer-events: none; }
  .chat { flex: 1; min-height: 0; display: flex; flex-direction: column; position: relative; background: var(--chat-bg); color: var(--text); }
  .pane { flex: 1; min-height: 0; overflow-y: auto; -webkit-overflow-scrolling: touch; overscroll-behavior: contain; padding: 10px 12px 14px; display: flex; flex-direction: column; gap: 8px; }
  /* Scrolled, never squeezed. */
  .pane > :global(*) { flex-shrink: 0; }
  .card { display: flex; flex-direction: column; gap: 4px; width: 100%; text-align: left; font: inherit; color: var(--text); background: var(--chat-card); border: 1px solid var(--border); border-radius: var(--r12); padding: 9px 11px; }
  .card.cur { border-color: var(--warn); }
  .card .top { font-size: var(--fs-meta); color: var(--text-muted); }
  .card .top b { color: var(--text); }
  .card .p { font-size: var(--fs-head); font-weight: 600; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .card .chips { display: flex; flex-wrap: wrap; gap: 4px; }
  .card .chips i { font-style: normal; font-size: var(--fs-meta); padding: 1px 7px; border-radius: var(--r7); background: var(--surface-muted); border: 1px solid var(--border); color: var(--text-muted); }
  .card .chips i.ko { color: var(--ko); }
  .card em { font-style: normal; }
  .card .add { color: var(--ok); } .card .del { color: var(--ko); }
  .card .sum { font-size: var(--fs-title); color: var(--text-muted); display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .muted, .pane > .err { margin: 12px 4px; font-size: var(--fs-title); color: var(--text-muted); }
  .pane > .err { color: var(--ko); }
  .earlier { align-self: center; margin: 0; font-size: var(--fs-body); }
  .mine { align-self: flex-end; display: flex; flex-direction: column; align-items: flex-end; max-width: 85%; gap: 2px; }
  .mine .me { max-width: 100%; }
  .mine .acts { display: flex; gap: 2px; opacity: 0; transition: opacity 0.12s; }
  .mine:hover .acts, .mine .acts:focus-within { opacity: 1; }
  .mine .acts button { display: inline-flex; padding: 2px 4px; border: 0; border-radius: var(--r4); background: none; color: var(--text-muted); cursor: pointer; }
  .mine .acts button:hover { color: var(--accent); background: var(--chat-card); }
  :global(html.remote) .mine .acts { opacity: 1; }
  .me { align-self: flex-end; max-width: 85%; background: var(--accent); color: var(--on-accent); padding: 7px 12px; border-radius: var(--r14) var(--r14) var(--r4) var(--r14); font-size: var(--fs-head); line-height: 1.4; white-space: pre-wrap; overflow-wrap: anywhere; }
  .me.pending { opacity: 0.6; }
  .ai { font-size: var(--fs-head); line-height: 1.5; overflow-wrap: anywhere; }
  .ai :global(p:first-child) { margin-top: 0; }
  .ai :global(p:last-child) { margin-bottom: 0; }
  .ai :global(pre) { overflow-x: auto; font-size: var(--fs-body); }
  .rmk { align-self: flex-start; border: none; background: none; padding: 0 2px; font: inherit; font-size: var(--fs-meta); color: var(--text-muted); opacity: 0.75; }
  .rmk:hover, .rmk.open { opacity: 1; color: var(--text); }
  .rms { display: flex; flex-direction: column; gap: 6px; padding-left: 10px; border-left: 2px solid var(--border); }
  .rm { display: flex; flex-direction: column; gap: 2px; }
  .rh { display: flex; gap: 6px; font-size: var(--fs-meta); color: var(--text-muted); min-width: 0; }
  .rh bdi { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .rtx { text-align: left; border: none; margin: 0; padding: 6px 8px; border-radius: var(--r8); background: var(--chat-code); color: var(--text-muted); font: 11px/1.45 ui-monospace, 'SF Mono', Menlo, monospace; white-space: pre-wrap; overflow-wrap: anywhere; }
  .rtx.clamp { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 6; line-clamp: 6; overflow: hidden; cursor: pointer; }
  .apierr { display: flex; align-items: flex-start; gap: 7px; padding: 7px 11px; border: 1px solid color-mix(in srgb, var(--ko) 40%, var(--border)); border-radius: var(--r8); background: var(--ko-bg); color: var(--ko); font-family: var(--mono); font-size: var(--fs-mono); overflow-wrap: anywhere; }
  .apierr :global(svg) { margin-top: 2px; }
  .note { align-self: center; font-size: var(--fs-body); color: var(--text-muted); font-style: italic; }
  .note.told { align-self: flex-start; color: var(--text); font-style: normal; padding: 4px 10px; border-left: 2px solid var(--info); }
  .tool { display: flex; align-items: center; gap: 7px; width: 100%; text-align: left; font: inherit; font-size: var(--fs-title); color: var(--text-muted); background: var(--chat-card); border: 1px solid var(--border); border-radius: var(--r10); padding: 6px 10px; min-width: 0; }
  .tool b { color: var(--text); font-weight: 600; flex: none; }
  .tool .what { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-family: ui-monospace, 'SF Mono', Menlo, monospace; font-size: var(--fs-body); }
  /* A path cut at its start: its file name shows. */
  .tool .what.path { direction: rtl; text-align: left; }
  .tool .n { flex: none; font-size: var(--fs-body); }
  .tool i { font-style: normal; }
  .tool .add { color: var(--ok); } .tool .del { color: var(--ko); }
  .tool .st { flex: none; font-weight: 700; }
  .st.ok { color: var(--ok); } .st.ko { color: var(--ko); }
  .tool.failed { border-color: color-mix(in srgb, var(--ko) 45%, var(--border)); }
  .reads { margin: -4px 0 0 30px; font: 12px/1.5 ui-monospace, 'SF Mono', Menlo, monospace; color: var(--text-muted); overflow-wrap: anywhere; }
  .reads b { color: var(--text); font-weight: 600; font-family: var(--sans); }
  /* A call on a file: its row, and at its end the file in Files. */
  .tr { position: relative; }
  .tr.named .tool { padding-right: 34px; }
  .go { position: absolute; top: 0; right: 4px; bottom: 0; display: inline-flex; align-items: center; margin: auto 0; height: 24px; padding: 0 6px; border: 0; border-radius: var(--r6); background: none; color: var(--text-muted); cursor: pointer; }
  .go:hover { color: var(--accent); background: var(--surface-muted); }
  :global(html.remote) .tr.named .tool { padding-right: 44px; }
  :global(html.remote) .go { height: 32px; padding: 0 11px; }
  .tool.opened.edit { border-bottom-left-radius: 0; border-bottom-right-radius: 0; }
  .tr.joined + .diff { margin-top: -9px; border-top: 0; border-top-left-radius: 0; border-top-right-radius: 0; }
  .diff .all { display: block; width: 100%; padding: 3px 10px; border: 0; border-top: 1px solid var(--border); background: none; color: var(--text-muted); font: inherit; text-align: left; cursor: pointer; }
  .diff .all:hover { color: var(--accent); }
  .said-box { position: relative; }
  .said-box .cp { position: absolute; right: -4px; bottom: -18px; display: inline-flex; align-items: center; padding: 2px 4px; border: 0; border-radius: var(--r4); background: none; color: var(--text-muted); cursor: pointer; opacity: 0; transition: opacity 0.12s; }
  .said-box:hover .cp, .said-box .cp:focus-visible { opacity: 1; }
  .said-box .cp:hover { color: var(--accent); background: var(--chat-card); }
  .diff { margin-top: -4px; border: 1px solid var(--border); border-radius: var(--r10); overflow: hidden; background: var(--chat-card); font: 11.5px/1.45 ui-monospace, 'SF Mono', Menlo, monospace; }
  .diff div { padding: 0 10px; white-space: pre-wrap; overflow-wrap: anywhere; color: var(--text-muted); }
  .diff .add { background: var(--ok-bg); color: var(--ok); }
  .diff .del { background: color-mix(in srgb, var(--ko) 14%, transparent); color: var(--ko); }
  .out { margin: -4px 0 0; padding: 8px 10px; border-radius: var(--r10); background: var(--chat-code); color: var(--text); font: 11.5px/1.45 ui-monospace, 'SF Mono', Menlo, monospace; white-space: pre-wrap; overflow-wrap: anywhere; }
  .tool .dur { flex: none; font: 11px ui-monospace, 'SF Mono', Menlo, monospace; color: var(--text-muted); }
  .think { display: flex; flex-direction: column; gap: 2px; width: 100%; text-align: left; font: inherit; border: none; border-left: 2px solid var(--violet, #7b68ee); background: none; color: var(--text-muted); padding: 1px 0 1px 10px; }
  .think:disabled { cursor: default; }
  .think .tt { font-size: var(--fs-meta); font-weight: 600; color: var(--violet, #7b68ee); }
  .think .tx { font-size: var(--fs-title); font-style: italic; line-height: 1.45; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .think.open .tx { white-space: pre-wrap; overflow-wrap: anywhere; }
  .subagent { border: 1px solid var(--border); border-left: 3px solid color-mix(in srgb, var(--accent) 55%, var(--border)); border-radius: var(--r10); background: var(--chat-card); overflow: hidden; }
  .subagent.run { border-left-color: var(--info); }
  .subagent.failed { border-left-color: var(--ko); }
  .subagent .sh { display: flex; align-items: center; gap: 7px; width: 100%; text-align: left; font: inherit; font-size: var(--fs-title); color: var(--text-muted); background: none; border: none; padding: 6px 10px; min-width: 0; }
  .subagent .sh b { color: var(--text); font-weight: 600; flex: none; }
  .subagent .sh .w { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .subagent .sh .n { flex: none; font-size: var(--fs-body); }
  .subagent .sh .dur { flex: none; font: 11px ui-monospace, 'SF Mono', Menlo, monospace; }
  .subagent .sh .st { flex: none; font-weight: 700; }
  .subagent .sh .st.running { display: inline-flex; align-items: center; gap: 4px; font-size: var(--fs-meta); font-weight: 500; }
  .subagent .sub { margin: 0 10px 6px 18px; }
  .subagent .said1 { padding: 0 10px 7px 31px; font-size: var(--fs-body); font-style: italic; color: var(--text-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub { margin: -4px 0 0 18px; padding: 4px 10px 6px; border-left: 1px dashed var(--border); font-size: var(--fs-body); color: var(--text-muted); display: flex; flex-direction: column; gap: 1px; }
  .sub > div { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .sub b { color: var(--text); font-weight: 600; flex: none; }
  .sub .m { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font: 11.5px ui-monospace, 'SF Mono', Menlo, monospace; }
  .sub .more { font-size: var(--fs-meta); }
  .sub .said { display: block; font-style: italic; padding-top: 3px; overflow-wrap: anywhere; }
  .tasks li { display: flex; flex-direction: column; gap: 1px; padding: 3px 0; color: var(--text); }
  .tasks .row { display: flex; align-items: center; gap: 7px; min-width: 0; }
  .tasks .row :global(svg) { flex: none; color: var(--text-muted); }
  .tasks .w { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tasks .meta { flex: none; font-size: var(--fs-meta); color: var(--text-muted); font-variant-numeric: tabular-nums; }
  .tasks .sum { padding-left: 21px; font-size: var(--fs-meta); color: var(--text-muted); overflow-wrap: anywhere; }
  .tasks li.completed .w, .tasks li.stopped .w { color: var(--text-muted); }
  /* The rail: its plan, background tasks, chain and turns, one chip each. */
  .rail { flex: none; display: flex; align-items: center; gap: 6px; padding: 5px 12px; background: var(--chat-bar); border-bottom: 1px solid var(--border); min-width: 0; overflow-x: auto; scrollbar-width: none; }
  .rail::-webkit-scrollbar { display: none; }
  .rail::-webkit-scrollbar { display: none; }
  .rc { flex: none; display: inline-flex; align-items: center; gap: 6px; height: 24px; max-width: 280px; padding: 0 10px; border: 1px solid var(--border); border-radius: var(--r12); background: var(--chat-card); color: var(--text-muted); font: inherit; font-size: var(--fs-meta); white-space: nowrap; cursor: pointer; }
  .rc b { color: var(--text); font-weight: 600; }
  .views { flex: none; display: inline-flex; height: 24px; padding: 2px; gap: 2px; border: 1px solid var(--border); border-radius: var(--r12); background: var(--chat-card); }
  .views button { padding: 0 8px; border: 0; border-radius: var(--r10); background: none; color: var(--text-muted); font: inherit; font-size: var(--fs-tag); cursor: pointer; }
  .views button:hover { color: var(--text); }
  .views button.on { background: color-mix(in srgb, var(--accent) 16%, transparent); color: var(--text); font-weight: 600; }
  .did { align-self: flex-start; display: inline-flex; align-items: center; gap: 6px; max-width: 100%; padding: 2px 8px; border: 1px dashed var(--border); border-radius: var(--r10); background: none; color: var(--text-muted); font: inherit; font-size: var(--fs-meta); cursor: pointer; }
  .did span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .did:hover { border-color: var(--accent); color: var(--text); }
  .did i { font-style: normal; } .did .add { color: var(--ok); } .did .del { color: var(--ko); } .did .ko { color: var(--ko); }
  .rc .c { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .rc.open { border-color: var(--accent); color: var(--text); }
  .rc.held { border-color: var(--warn); color: var(--warn); }
  .rc :global(svg) { flex: none; }
  .rc .prog { flex: none; width: 36px; height: 4px; border-radius: var(--r2); background: var(--surface-muted); overflow: hidden; }
  .rc .prog i { display: block; height: 100%; background: var(--ok); transition: width 0.4s; }
  .grow { flex: 1; }
  .rc .st, .tasks .st { flex: none; display: inline-flex; align-items: center; gap: 4px; font-size: var(--fs-meta); }
  /* A chip's popover (a sheet on a phone), over the conversation: a click aside or Esc closes it. */
  .scrim { position: absolute; inset: 0; z-index: 4; border: none; padding: 0; background: transparent; cursor: default; }
  .drop { position: absolute; z-index: 5; top: 34px; left: max(12px, calc((100% - 820px) / 2)); width: 380px; max-width: calc(100% - 24px); max-height: 60%; display: flex; flex-direction: column; gap: 6px; overflow: hidden; padding: 9px 11px; background: var(--surface); border: 1px solid var(--border); border-radius: var(--r10); box-shadow: 0 10px 30px rgba(0, 0, 0, 0.18); font-size: var(--fs-title); }
  .drop.right { left: auto; right: max(12px, calc((100% - 820px) / 2)); }
  .drop.sheet { top: auto; left: 0; right: 0; bottom: 0; width: auto; max-width: none; max-height: 75%; border-radius: var(--r14) var(--r14) 0 0; border-bottom: none; padding: 8px 14px calc(14px + env(safe-area-inset-bottom)); font-size: var(--fs-head); box-shadow: 0 -8px 30px rgba(0, 0, 0, 0.25); }
  .chat:not(.wide) .scrim { background: rgba(0, 0, 0, 0.3); }
  .grab { flex: none; width: 38px; height: 5px; border-radius: var(--r3); background: var(--border); margin: 0 auto 4px; }
  .dh { flex: none; display: flex; justify-content: space-between; align-items: baseline; gap: 10px; }
  .dh span { color: var(--text-muted); font-size: var(--fs-meta); }
  .drop ul { list-style: none; margin: 0; padding: 0; overflow-y: auto; }
  .pub { align-self: stretch; padding: 7px 11px; border: 1px solid color-mix(in srgb, var(--accent) 35%, var(--border)); border-radius: var(--r10); background: var(--chat-card); min-width: 0; }
  .pub.failed { border-color: color-mix(in srgb, var(--ko) 45%, var(--border)); }
  .pub .ph { display: flex; align-items: center; gap: 7px; min-width: 0; font-size: var(--fs-title); }
  .pub .ph :global(svg) { flex: none; color: var(--accent); }
  .pub .pk { flex: none; color: var(--text-muted); font-size: var(--fs-meta); }
  .pub { position: relative; }
  .pub .pt { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; color: inherit; text-decoration: none; }
  .pub .pt::after { content: ''; position: absolute; inset: 0; border-radius: inherit; }
  .pub .ph .btn, .pub .pmd { position: relative; z-index: 1; }
  .pub .ph b { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; }
  .pub .grow { flex: 1; }
  .pub .ph .btn { flex: none; }
  .pub .pn { margin-top: 4px; color: var(--text-muted); font-size: var(--fs-meta); }
  .pub .pmd { margin-top: 8px; padding-top: 8px; border-top: 1px solid var(--border); font-size: var(--fs-head); }
  .todo { align-self: stretch; padding: 7px 11px; border: 1px solid var(--border); border-radius: var(--r10); background: var(--chat-card); }
  .todo .th { display: flex; align-items: center; gap: 6px; margin-bottom: 3px; color: var(--text-muted); font-size: var(--fs-meta); }
  .todo .th b { color: var(--text); font-weight: 600; }
  .todo .steps { margin: 0; padding: 0; list-style: none; font-size: var(--fs-title); }
  .steps li { display: flex; gap: 7px; padding: 2px 0; color: var(--text-muted); }
  .steps li.completed { text-decoration: line-through; opacity: 0.7; }
  .steps li.in_progress { color: var(--text); font-weight: 600; }
  .steps .ck { flex: none; width: 14px; text-align: center; }
  .drop input { flex: none; width: 100%; border: 1px solid var(--border); background: var(--surface-muted); color: var(--text); border-radius: var(--r8); padding: 5px 10px; font: inherit; }
  .sheet input { font-size: var(--fs-head); padding: 8px 12px; border-radius: var(--r8); }
  .list { flex: 1; min-height: 0; overflow-y: auto; overscroll-behavior: contain; display: flex; flex-direction: column; gap: 6px; }
  .list > :global(*) { flex-shrink: 0; }
  .drop :global(.chain) { padding: 0; }
  /* A turn's line: its number and time, what it took. */
  .turn { display: flex; flex-direction: column; gap: 8px; }
  .turn > :global(*) { flex-shrink: 0; }
  .wide .turn:not(.under) > .turnh { opacity: 0; transition: opacity 0.15s; }
  .wide .turn:not(.under):is(:hover, :focus-within) > .turnh, .wide .turn > .turnh:target { opacity: 1; }
  .newline { display: flex; align-items: center; gap: 8px; margin: 4px 0; font-size: var(--fs-meta); font-weight: 600; color: var(--accent); scroll-margin-top: 8px; }
  .newline::before, .newline::after { content: ''; flex: 1; height: 1px; background: color-mix(in srgb, var(--accent) 55%, transparent); }
  /* Over the conversation, taking no room of it (the pane's gap given back). */
  .tonew { position: sticky; top: 0; z-index: 2; height: 0; margin-bottom: -8px; display: flex; justify-content: center; align-items: flex-start; }
  .tonew button { display: inline-flex; align-items: center; gap: 4px; padding: 5px 12px; border: 1px solid var(--accent); border-radius: var(--r14); background: var(--surface); color: var(--accent); font: 600 var(--fs-meta) var(--sans); box-shadow: 0 2px 8px rgba(0, 0, 0, 0.25); cursor: pointer; }
  .turnh { display: flex; align-items: center; gap: 7px; margin-top: 6px; font-size: var(--fs-meta); color: var(--text-muted); }
  .turnh b { color: var(--text); font-weight: 600; }
  .turnh .from { padding: 0 6px; border-radius: var(--r9); background: var(--surface-muted); font-size: var(--fs-tag); }
  .turnh .ln { flex: 1; height: 1px; background: var(--border); }
  /* Its steps between two answers, folded. */
  .work { border: 1px solid var(--border); border-radius: var(--r10); background: var(--chat-card); overflow: hidden; }
  .work.live { border-color: color-mix(in srgb, var(--warn) 40%, var(--border)); }
  .wh { display: flex; align-items: center; gap: 8px; width: 100%; min-height: 30px; padding: 5px 10px; border: none; background: none; color: var(--text-muted); font: inherit; font-size: var(--fs-title); text-align: left; cursor: pointer; }
  .wh b { flex: none; color: var(--text); font-weight: 600; }
  .wh .bits { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .wh i { font-style: normal; }
  .wh .add { color: var(--ok); } .wh .del, .wh .ko { color: var(--ko); }
  .wh :global(svg) { flex: none; }
  .work .in { display: flex; flex-direction: column; gap: 6px; padding: 7px 8px 8px; border-top: 1px solid var(--border); background: var(--chat-code); }
  .work .in > :global(*) { flex-shrink: 0; }
  .work .more { align-self: flex-start; border: none; background: none; padding: 0 2px; color: var(--info); font: inherit; font-size: var(--fs-meta); cursor: pointer; }
  .chat:not(.wide) .wh { min-height: 40px; font-size: var(--fs-title); }
  /* A phone: every chip in its width. */
  .chat:not(.wide) .rail { gap: 5px; padding: 5px 8px; }
  .chat:not(.wide) .rc { padding: 0 8px; }
  .chat:not(.wide) .rc .c { max-width: 90px; }
  .status.peekable { cursor: pointer; }
  .status { flex: none; display: flex; align-items: center; gap: 8px; padding: 6px 12px; background: var(--chat-bar); border-top: 1px solid var(--border); font-size: var(--fs-title); min-width: 0; }
  .status .meta { flex: none; color: var(--text-muted); font: 11.5px ui-monospace, 'SF Mono', Menlo, monospace; }
  .status .act { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--text-muted); font-size: var(--fs-body); }
  .status .act b { color: var(--text); font-weight: 600; }
  /* A button, not a key hint: framed, a pointer, warned on hover; its key beside its word. */
  .status .esc:hover:not(:disabled) { border-color: var(--warn); color: var(--warn); }
  .status .esc kbd { padding: 0 4px; border-radius: var(--r3); background: var(--surface-muted); color: var(--text-muted); font: 10px ui-monospace, 'SF Mono', Menlo, monospace; }
  /* No Esc key on a phone. */
  :global(html.remote) .status .esc kbd { display: none; }
  .chat:not(.wide) .status { flex-wrap: wrap; row-gap: 2px; }
  .chat:not(.wide) .status .act { flex-basis: 100%; order: 9; }
  .down { position: absolute; right: 14px; bottom: 96px; width: 36px; height: 36px; border-radius: 50%; border: 1px solid var(--border); background: var(--surface); color: var(--info); box-shadow: 0 2px 8px rgba(0, 0, 0, 0.25); display: grid; place-items: center; }
  .live { display: block; width: 100%; text-align: left; border: none; border-top: 1px solid var(--border); background: var(--chat-code); color: var(--text); padding: 5px 10px 7px; font: 11px/1.4 ui-monospace, 'SF Mono', Menlo, monospace; }
  .live .lbl { display: flex; justify-content: space-between; align-items: center; font: 600 10px var(--sans); letter-spacing: 0.05em; text-transform: uppercase; color: var(--text-muted); margin-bottom: 2px; }
  /* On the computer: a column to read, in a pane of any width. */
  .wide .pane { padding-left: max(16px, calc((100% - 820px) / 2)); padding-right: max(16px, calc((100% - 820px) / 2)); }
  .wide .me, .wide .ai { font-size: var(--fs-title); }
  .wide .status, .wide .rail { padding-left: max(12px, calc((100% - 820px) / 2)); padding-right: max(12px, calc((100% - 820px) / 2)); }
  .wide .down { bottom: 16px; }
  .tl { white-space: pre; overflow: hidden; text-overflow: ellipsis; }
</style>
