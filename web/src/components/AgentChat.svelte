<script lang="ts">
  import { baseName } from '../platform'
  import Icon from './Icon.svelte'
  import ChatView from './chat/ChatView.svelte'
  import TrustCard from './TrustCard.svelte'
  import SlashMenu from './SlashMenu.svelte'
  import QuickAnswers from './QuickAnswers.svelte'
  import ContextDetail from './ContextDetail.svelte'
  import AgentUsageChip from './AgentUsage.svelte'
  import AttachButton from './chat/AttachButton.svelte'
  import AttachStrip from './chat/AttachStrip.svelte'
  import DictateButton from './chat/DictateButton.svelte'
  import DictationBar from './chat/DictationBar.svelte'
  import { filesOfAgent } from '../dictation.svelte'
  import { sendPrompt } from '../agent-inbox.svelte'
  import { agentsSettings, allowAgent, attachToDraft, filesOf, stopAgent } from '../agents.svelte'
  import { asideNote } from '../asides.svelte'
  import { hit } from '../shortcuts'
  import { assistantView, closeAssistant, isAssistant } from '../assistant.svelte'
  import { cliOf, nameOf } from '../agent-cli'
  import { earlierSuggestionsOf, suggestionOf } from '../quick-answers'
  import { draftOf, pendingOf, setDraft, setPending } from '../chat-drafts.svelte'
  import type { Agent } from '../types'
  import { t } from '../i18n.svelte'

  /**
   * An agent's Chat on the computer, in place of its terminal (which stays attached under it): its
   * conversation from its transcript, its questions answered as cards, and a box to write to it.
   * The text goes through the inbox, as a quick answer: at once, even while it works or once
   * interrupted (its CLI reads it when its turn is over); held only while a menu of its waits. Enter sends, ⇧Enter adds a line, `/` offers its CLI's commands, Tab takes the
   * prompt it suggests (the box's ghost text), Tab again its earlier suggestions; images attached (the button, or pasted) go with the
   * words as their `@path`, shown over the box. ⌥Enter (or the « In passing » button) notes the
   * text as a subject in passing instead: a line of its own in the list, sent to this session to be
   * done after the current turn, followed as the ones it flags. Its menus and its permissions' other choices stay
   * the terminal's.
   * One dock under the conversation: what it does (ChatView's line), its permission as a card,
   * the box with its quick answers while it waits for you, then its context, its usage and Stop.
   */
  let {
    agent,
    onterminal,
    onplan,
    onweb,
    onfiles,
    onsend,
  }: {
    agent: Agent
    onterminal: () => void
    onplan?: () => void
    /** Shows a page in its Web tab (an artifact it published). */
    onweb?: (address: string) => void
    /** Shows its Files tab: the files named in its Chat open there. */
    onfiles?: () => void
    /**
     * Takes the words instead of the inbox (the assistant's main thread: a new session may take
     * them), even when the agent is not running; what to say once sent.
     */
    onsend?: (text: string) => Promise<string>
  } = $props()

  /** Its draft: kept when you leave it, until sent. */
  const text = $derived(draftOf(agent.id))
  const write = (v: string) => setDraft(agent.id, v)
  let busy = $state(false)
  let note = $state<{ ok: boolean; text: string } | null>(null)
  /** Sent, not yet in its transcript: shown in the conversation meanwhile, kept while you look at its terminal. */
  const pending = $derived(pendingOf(agent.id))
  let field = $state<HTMLTextAreaElement>()
  let slash = $state<SlashMenu>()
  const running = $derived(agent.state === 'running')
  /** The box takes words: the agent runs, or someone else takes them (`onsend`). */
  const writable = $derived(running || !!onsend)
  const suggested = $derived(suggestionOf(agent))
  /** Tab's round: the suggestion on its screen, then its earlier ones. */
  const suggestions = $derived([...new Set([...(suggested ? [suggested] : []), ...earlierSuggestionsOf(agent)])])
  let error = $state<string | null>(null)
  /** Words its dictation expects: its folder's, branch's, ticket's, and the files it read or wrote. */
  const hints = () => [baseName(agent.cwd), agent.branch ?? '', agent.ticket ?? '', ...filesOfAgent(agent.id)]
  /** The box grows with its lines, up to its max-height (WebKit without `field-sizing` too). */
  $effect(() => {
    void text
    if (!field) return
    field.style.height = 'auto'
    field.style.height = `${field.scrollHeight}px`
  })

  async function send() {
    const typed = text.trim()
    if (!typed || busy || !writable) return
    busy = true
    note = null
    const id = agent.id
    setPending(id, typed)
    setDraft(id, '')
    try {
      if (onsend) {
        note = { ok: true, text: await onsend(typed) }
        setTimeout(() => note?.ok && (note = null), 4000)
        return
      }
      const r = await sendPrompt(agent.id, typed)
      note = { ok: true, text: r === 'sent' ? (agent.status === 'running' ? t('Sent: it reads it once its turn is over') : t('Sent')) : r === 'queued' ? t('Sent once its menu is answered') : t('Already sent') }
      setTimeout(() => note?.ok && (note = null), 4000)
    } catch (e) {
      setPending(id, null)
      if (!draftOf(id)) setDraft(id, typed)
      note = { ok: false, text: t('Not sent: {error}', { error: String(e) }) }
    } finally {
      busy = false
    }
  }
  /** « In passing » is on: the box can note a subject for this session. */
  const asides = $derived(agentsSettings().aside.enabled !== false)
  /** The text as a subject in passing: a line in the list, sent to this session after its turn. */
  async function aside() {
    const typed = text.trim()
    if (!typed || busy || !running || !asides) return
    busy = true
    note = null
    setDraft(agent.id, '')
    try {
      await asideNote(agent.id, typed)
      note = { ok: true, text: t('Noted in passing: done after its turn') }
      setTimeout(() => note?.ok && (note = null), 4000)
    } catch (e) {
      if (!draftOf(agent.id)) setDraft(agent.id, typed)
      note = { ok: false, text: t('Not noted: {error}', { error: String(e) }) }
    } finally {
      busy = false
    }
  }
  function onkeydown(e: KeyboardEvent) {
    if (slash?.keydown(e)) return
    if (e.key === 'Tab' && !e.shiftKey && suggestions.length && (!text || suggestions.includes(text))) {
      // Empty, its suggestion; one of them untouched, the next (back to the first after the last).
      e.preventDefault()
      write(suggestions[(suggestions.indexOf(text) + 1) % suggestions.length])
    } else if (assistantView.open && isAssistant(agent) && hit('assistant', e)) {
      // The Assistant's conversation, in its panel: ⌥↵ closes the panel, as everywhere else (In passing: its button).
      e.preventDefault()
      closeAssistant()
    } else if (e.key === 'Enter' && e.altKey && !e.shiftKey && !e.isComposing) {
      e.preventDefault()
      void aside()
    } else if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault()
      void send()
    }
  }
  /** Images pasted in the box (⌘V): attached as the button does. */
  function onpaste(e: ClipboardEvent) {
    const files = filesOf(e.clipboardData?.files).filter((f) => f.type.startsWith('image/'))
    if (!files.length || !running) return
    e.preventDefault()
    error = null
    attachToDraft(agent.id, files, text, write).catch((err) => (error = t('Not attached: {error}', { error: String(err) })))
  }
  async function act(f: () => Promise<unknown>) {
    error = null
    try {
      await f()
    } catch (e) {
      error = String(e)
    }
  }
</script>

<div class="achat">
  <ChatView id={agent.id} {agent} working={agent.status === 'running'} acts={running} typing={running} wide {pending} onlanded={() => setPending(agent.id, null)} {onterminal} {onplan} {onweb} {onfiles} />
  <div class="dock" class:under={agent.status === 'running'}>
    {#if agent.gate}
      <TrustCard {agent} {onterminal} />
    {:else if agent.status === 'waiting_tool'}
      <div class="perm" role="group" aria-label={t('Its permission prompt')}>
        <b><Icon name="warning" /> {t('{name} asks', { name: nameOf(agent) })}</b>
        {#if agent.needs_action}<code>{agent.needs_action}</code>{/if}
        <div class="pr">
          <button class="btn primary allow" onclick={() => act(() => allowAgent(agent.id))} title={t('Answers {key}', { key: cliOf(agent.provider).allow })}><Icon name="check" />{t('Allow once')}</button>
          <button class="btn" onclick={onterminal} title={t('Its other choices (don’t ask again…), in its terminal')}>{t('Its other choices…')}</button>
        </div>
      </div>
    {/if}
    <form class="box" onsubmit={(e) => { e.preventDefault(); void send() }}>
      <AttachStrip id={agent.id} {text} {write} />
      <div class="field">
        <SlashMenu bind:this={slash} id={agent.id} bind:text={() => text, write} {field} />
        <textarea bind:this={field} bind:value={() => text, write} rows="2" {onkeydown} {onpaste} oninput={() => (note = null)} disabled={!writable} placeholder={!writable ? t('It is not running: Resume it first') : !running ? t('Write to {name}…', { name: agent.title }) : suggestions.length ? `${suggestions[0]}   ⇥ Tab${suggestions.length > 1 ? ` (${t('{n} suggestions', { n: suggestions.length })})` : ''}` : t('Write to {name}…', { name: agent.title })} spellcheck="true" writingsuggestions="false"></textarea>
      </div>
      <DictationBar key="chat:{agent.id}" />
      <div class="foot">
        <AttachButton id={agent.id} {text} {write} disabled={!running} onerror={(e) => (error = e)} />
        <DictateButton key="chat:{agent.id}" field={() => field} text={() => text} {write} {hints} disabled={!writable} />
        <QuickAnswers {agent} />
        <span class="grow"></span>
        <span class="hint">{asides ? t('⇧↵ a line · ⌥↵ in passing · / its commands') : t('⇧↵ a line · / its commands')}</span>
        {#if asides}<button type="button" class="pass" disabled={busy || !running || !text.trim()} onclick={() => void aside()} aria-label={t('In passing')} title={t('In passing: a subject of its own, done in this session once its current turn is over, followed in the « In passing » list (⌥Enter)')}><Icon name="aside" /></button>{/if}
        <button type="submit" class="send" disabled={busy || !writable || !text.trim()} aria-label={t('Send')} title={t('Sent at once, even while it works: it reads it once its turn is over (Enter)')}><Icon name="send" /></button>
      </div>
    </form>
    <div class="meta">
      {#if agent.context || agent.usage}<ContextDetail {agent} />{/if}
      {#if agent.usage}<AgentUsageChip usage={agent.usage} provider={agent.provider} />{/if}
      <span class="grow"></span>
      {#if error}<span class="ko">{error}</span>{:else if note}<span class:ok={note.ok} class:ko={!note.ok}>{#if note.ok}<Icon name="check" />{' '}{/if}{note.text}</span>{/if}
      {#if running}<button class="btn sm stop" onclick={() => act(() => stopAgent(agent.id))} title={t('Ctrl-C twice: {name} exits, its last screen stays', { name: nameOf(agent) })}><Icon name="stop" />{t('Stop')}</button>{/if}
    </div>
  </div>
</div>

<style>
  .achat { position: absolute; inset: 0; display: flex; flex-direction: column; min-height: 0; }
  .dock { flex: none; display: flex; flex-direction: column; gap: 6px; padding: 7px max(12px, calc((100% - 820px) / 2)) 5px; border-top: 1px solid var(--border); background: var(--chat-dock); position: relative; }
  .dock::before { content: ''; position: absolute; inset: 0; z-index: -1; backdrop-filter: var(--chat-blur); -webkit-backdrop-filter: var(--chat-blur); pointer-events: none; }
  /* Under what it does: one block with it. */
  .dock.under { border-top: none; padding-top: 2px; }
  .perm { display: flex; flex-direction: column; gap: 6px; padding: 8px 10px; border-radius: var(--r9); background: var(--warn-bg, var(--surface-muted)); color: var(--warn); font-size: var(--fs-meta); }
  .perm b { display: inline-flex; align-items: center; gap: 6px; }
  .perm code { display: block; padding: 4px 8px; border-radius: var(--r6); background: var(--surface); color: var(--text); font: 11.5px ui-monospace, 'SF Mono', Menlo, monospace; white-space: pre-wrap; overflow-wrap: anywhere; }
  .pr { display: flex; gap: 6px; }
  .box { display: flex; flex-direction: column; gap: 4px; border: 1px solid var(--border); border-radius: var(--r10); background: var(--chat-field); padding: 5px 7px 5px 10px; }
  .box:focus-within { border-color: var(--accent); }
  .field { position: relative; display: flex; min-width: 0; }
  textarea { flex: 1; min-width: 0; resize: none; border: none; background: none; color: var(--text); padding: 2px 0; font: inherit; font-size: var(--fs-title); line-height: 1.4; field-sizing: content; min-height: 2.8em; max-height: 14em; }
  textarea:focus { outline: none; }
  .foot { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .grow { flex: 1; }
  .hint { flex: none; font-size: var(--fs-tag); color: var(--text-muted); }
  .send { flex: none; display: grid; place-items: center; width: 26px; height: 26px; padding: 0; border: none; border-radius: 50%; background: var(--accent); color: var(--on-accent); cursor: pointer; }
  .send:disabled { opacity: 0.35; cursor: default; }
  .pass { flex: none; display: grid; place-items: center; width: 26px; height: 26px; padding: 0; border: 1px solid var(--border); border-radius: 50%; background: none; color: var(--info); cursor: pointer; }
  .pass:disabled { opacity: 0.35; cursor: default; }
  .meta { display: flex; flex-wrap: wrap; align-items: center; gap: 2px 12px; min-height: 22px; font-size: var(--fs-tag); color: var(--text-muted); }
  /* Stop quits the agent: red on hover. */
  .meta .stop:hover { border-color: var(--ko); color: var(--ko); }
  .pr .allow { --btn-c: var(--warn); --btn-on: var(--surface); }
  .ok { color: var(--ok); }
  .ko { color: var(--ko); }
</style>
