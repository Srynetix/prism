<script lang="ts">
  import { onMount, tick } from 'svelte'
  import Icon from '../Icon.svelte'
  import Markdown from '../Markdown.svelte'
  import AssistantCard from './AssistantCard.svelte'
  import Companion from './Companion.svelte'
  import { colorOf, listen, lookOf } from '../../companion.svelte'
  import DictateButton from '../chat/DictateButton.svelte'
  import DictationBar from '../chat/DictationBar.svelte'
  import { invoke, localListen } from '../../bridge'
  import { connect, live, resync } from '../../live.svelte'
  import { agentConversation, type AgentConversation } from '../../agents.svelte'
  import { currentSession, dotOf, proposalsOf, quietOf, say } from '../../assistant.svelte'
  import { t } from '../../i18n.svelte'
  import { keys } from '../../platform'
  import type { ConversationTool } from '../../bindings/ConversationTool'

  /**
   * The assistant's floating window (`ask`), over any app: the global shortcut
   * (`[agents.assistant] hotkey`) or `prism ask`. A field, its thread's last three messages, the
   * card that waits for a click. Enter sends to the main thread, Esc closes, ⌘↵ opens the whole
   * thread in Prism. Dictation works in its field (Fn on macOS). It hides once it loses the focus.
   */

  const snap = $derived(live.snapshot)
  const cur = $derived(currentSession(snap))
  const card = $derived(proposalsOf(snap)[0])
  const more = $derived(Math.max(0, proposalsOf(snap).length - 1))
  const dot = $derived(dotOf(snap))
  const quiet = $derived(quietOf(snap))

  let field = $state<HTMLTextAreaElement>()
  let text = $state('')
  let sending = $state(false)
  let error = $state('')
  /** The words just sent, shown until its transcript has them. */
  let pending = $state<string | null>(null)
  let convo = $state<AgentConversation | null>(null)

  type Message = { who: 'you' | 'it'; text: string; key: string }
  /** Prism's own words to it (`<system-reminder>`: events, briefs, a handoff): not shown. */
  const yours = (prompt: string) => prompt.replace(/<system-reminder>[\s\S]*?<\/system-reminder>/g, '').trim()
  const messages = $derived.by((): Message[] => {
    const out: Message[] = []
    for (const turn of convo?.turns ?? []) {
      const said = yours(turn.prompt)
      if (said) out.push({ who: 'you', text: said, key: `${turn.n}:you` })
      const last = [...turn.entries].reverse().find((e) => e.type === 'text')
      if (last && last.type === 'text' && last.text.trim()) out.push({ who: 'it', text: last.text, key: `${turn.n}:it` })
    }
    if (pending && !out.some((m) => m.who === 'you' && m.text === pending)) out.push({ who: 'you', text: pending, key: 'pending' })
    return out.slice(-3)
  })

  async function load() {
    const id = cur?.id
    if (!id) return void (convo = null)
    try {
      const c = await agentConversation(id, 3)
      if (cur?.id === id) convo = c
      if (pending && c?.turns.some((x) => yours(x.prompt) === pending)) pending = null
    } catch {
      // Read again at its next change.
    }
  }

  // Read again when its session changes, starts or ends a turn; every few seconds while it works.
  $effect(() => {
    void cur?.id
    void cur?.status
    void cur?.last_activity
    void load()
  })
  /** On screen: hidden, it reads nothing (its snapshot stops too, its dot would stay `working`). */
  let shown = $state(true)
  $effect(() => {
    if (dot !== 'working' || !shown) return
    const timer = setInterval(() => void load(), 3000)
    return () => clearInterval(timer)
  })

  async function send() {
    const said = text.trim()
    if (!said || sending) return
    sending = true
    error = ''
    try {
      await say(said)
      pending = said
      text = ''
    } catch (e) {
      error = e instanceof Error ? e.message : String(e)
    } finally {
      sending = false
    }
  }

  const hide = () => void invoke('ask_hide')
  const thread = () => void invoke('ask_thread')

  function onkeydown(e: KeyboardEvent) {
    if (e.key === 'Escape' && !e.defaultPrevented) {
      e.preventDefault()
      hide()
    } else if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
      e.preventDefault()
      thread()
    }
  }

  function onfield(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey && !e.metaKey && !e.ctrlKey && !e.isComposing) {
      e.preventDefault()
      void send()
    }
  }

  /** A card as its Chat has it: its call under way, the proposal waiting. */
  const callOf = (title: string) => ({ tool: 'assistant_propose', kind: 'other', what: title, state: 'running', output: null, diff: [], added: 0, removed: 0 }) as unknown as ConversationTool

  async function opened() {
    shown = true
    error = ''
    await resync()
    void load()
    await tick()
    field?.focus()
  }

  onMount(() => {
    void connect().then(opened)
    const off = localListen('ask-open', () => void opened())
    const closed = localListen('ask-close', () => (shown = false))
    return () => {
      void off.then((f) => f())
      void closed.then((f) => f())
    }
  })
</script>

<svelte:window {onkeydown} />

<div class="ask" style:--assistant={colorOf(live.snapshot)}>
  <header>
    <Companion snap={live.snapshot} size={30} />
    <b>{lookOf(live.snapshot).name}</b>
    {#if quiet}<span class="state">{t('Do not disturb')}</span>{:else if dot === 'working'}<span class="state">{t('at work…')}</span>{/if}
    <span class="grow"></span>
    <button class="ghost" onclick={thread} title={t('The whole thread, in Prism ({keys})', { keys: keys('⌘↵') })}><Icon name="next" size={14} />{t('Open the thread')}</button>
  </header>

  <div class="msgs">
    {#each messages as m (m.key)}
      <div class="m {m.who}">
        {#if m.who === 'it'}<Markdown text={m.text} />{:else}<p>{m.text}</p>{/if}
      </div>
    {:else}
      <p class="none">{t('One thread, always the same: ask it anything about your work, from here or from the computer. Nothing is created nor launched without your click.')}</p>
    {/each}
  </div>

  {#if card}
    {#key card.id}
      <div class="card"><AssistantCard call={callOf(card.title)} proposal={card} /></div>
    {/key}
    {#if more}<p class="more">{t('{n} more cards in the thread', { n: more })}</p>{/if}
  {/if}

  <form class="box" onsubmit={(e) => { e.preventDefault(); void send() }}>
    <DictationBar key="ask" />
    <div class="row">
      <textarea bind:this={field} bind:value={text} rows="2" onkeydown={onfield} oninput={listen} placeholder={t('Write to the assistant…')} aria-label={t('Write to the assistant…')} spellcheck="true"></textarea>
      <DictateButton key="ask" field={() => field} text={() => text} write={(v) => (text = v)} />
      <button type="submit" class="send" disabled={sending || !text.trim()} aria-label={t('Send')}><Icon name="send" /></button>
    </div>
    {#if error}<p class="err">{error}</p>{/if}
  </form>

  <footer>{t('↵ send · ⇧↵ a line · Esc close · {keys} the whole thread', { keys: keys('⌘↵') })}</footer>
</div>

<style>
  :global(html), :global(body) { height: 100%; margin: 0; overflow: hidden; }
  .ask { height: 100vh; box-sizing: border-box; display: flex; flex-direction: column; gap: 8px; padding: 12px; background: var(--bg); color: var(--text); border: 1px solid var(--border); }
  header { display: flex; align-items: center; gap: 8px; font-size: var(--fs-meta); }
  .state { color: var(--text-muted); }
  .grow { flex: 1; }
  .ghost { display: inline-flex; align-items: center; gap: 4px; padding: 3px 8px; border: 1px solid var(--border); border-radius: var(--r8); background: none; color: var(--text-muted); font: inherit; font-size: var(--fs-meta); }
  .ghost:hover { color: var(--text); }
  .msgs { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 6px; }
  .m { max-width: 92%; padding: 6px 10px; border-radius: var(--r12); background: var(--surface); }
  .m p { margin: 0; white-space: pre-wrap; }
  .m.you { align-self: flex-end; background: var(--info-bg, var(--surface)); }
  .m.it { align-self: flex-start; background: color-mix(in srgb, var(--assistant) 12%, var(--surface)); }
  .none { margin: auto 0; color: var(--text-muted); font-size: var(--fs-meta); }
  .card { max-height: 45%; overflow-y: auto; }
  .more { margin: 0; color: var(--text-muted); font-size: var(--fs-meta); }
  .box { display: flex; flex-direction: column; gap: 4px; }
  .row { display: flex; align-items: flex-end; gap: 6px; }
  textarea { flex: 1; resize: none; padding: 8px 10px; border: 1px solid var(--border); border-radius: var(--r12); background: var(--surface); color: var(--text); font: inherit; }
  textarea:focus { outline: none; border-color: var(--info); }
  .send { display: inline-grid; place-items: center; width: 32px; height: 32px; border: none; border-radius: var(--r8); background: var(--info); color: var(--surface); }
  .send:disabled { opacity: 0.4; }
  footer { color: var(--text-muted); font-size: var(--fs-micro); text-align: center; }
</style>
