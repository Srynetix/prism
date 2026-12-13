<script lang="ts">
  import Icon from '../components/Icon.svelte'
  import ChatView from '../components/chat/ChatView.svelte'
  import AssistantQuiet from '../components/assistant/AssistantQuiet.svelte'
  import Companion from '../components/assistant/Companion.svelte'
  import Creature from '../blocks/fun/Creature.svelte'
  import AssistantOrders from '../components/assistant/AssistantOrders.svelte'
  import { colorOf, lookOf } from '../companion.svelte'
  import { t, tn } from '../i18n.svelte'
  import { ago } from '../time'
  import { agentsView, openAgents } from '../agents.svelte'
  import { toastError } from '../toast.svelte'
  import { currentSession, markSeen, proposalsOf, say, threadOf, toldOf, unreadOf } from '../assistant.svelte'
  import type { Snapshot } from '../types'

  /**
   * The assistant on the phone (its tab, `[remote] tabs`): its main thread — the current session's
   * Chat, its cards validated in place — and a box at the foot that writes to it (`assistant_say`,
   * class `act`: no passkey, as an answer to a card). **Said**: the lines it told on its own
   * (`assistant_tell`), the latest first, read once shown. **Side threads**: each opens as an
   * agent. « Do not disturb » in the head. Without `acts` (`[remote] actions` off) it is read only.
   */
  let { snap, acts }: { snap: Snapshot; acts: boolean } = $props()

  type Tab = 'thread' | 'said' | 'sides' | 'orders'
  let tab = $state<Tab>('thread')

  const th = $derived(threadOf(snap))
  const cur = $derived(currentSession(snap))
  const told = $derived(toldOf(snap))
  const look = $derived(lookOf(snap))
  const orders = $derived(snap.assistant?.standing ?? [])
  const fresh = $derived(unreadOf(snap))
  const cards = $derived(proposalsOf(snap).length)
  const sides = $derived([...th.sides].reverse())

  // Shown while the page is in view: its lines are read.
  $effect(() => {
    if (fresh.length && document.visibilityState === 'visible') markSeen(snap)
  })
  const freshAt = $derived(new Set(fresh.map((l) => l.at)))

  let draft = $state('')
  let sending = $state(false)
  /** The words just sent, shown in its Chat until its transcript has them. */
  let pending = $state<string | null>(null)
  async function send() {
    const text = draft.trim()
    if (!text || sending) return
    sending = true
    try {
      await say(text)
      pending = text
      draft = ''
      tab = 'thread'
    } catch (e) {
      toastError(e instanceof Error ? e.message : String(e))
    } finally {
      sending = false
    }
  }
  /** Its sheet, on its Terminal tab: what the Chat does not offer (a menu, a choice). */
  function inTerminal(id: string) {
    agentsView.onTerminal = true
    openAgents(id)
  }
  const time = (iso: string) => new Date(iso).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
</script>

<div class="ra" style:--assistant={colorOf(snap)}>
  <div class="head">
    <span class="who"><Companion {snap} size={30} /><b>{look.name}</b></span>
    <div class="tabs" role="tablist">
      <button role="tab" aria-selected={tab === 'thread'} class:on={tab === 'thread'} onclick={() => (tab = 'thread')}>{t('Thread')}{#if cards}<b class="n">{cards}</b>{/if}</button>
      <button role="tab" aria-selected={tab === 'said'} class:on={tab === 'said'} onclick={() => (tab = 'said')}>{t('Said')}{#if fresh.length}<b class="n">{fresh.length}</b>{/if}</button>
      {#if orders.length}<button role="tab" aria-selected={tab === 'orders'} class:on={tab === 'orders'} onclick={() => (tab = 'orders')}>{t('Orders')}</button>{/if}
      {#if sides.length}<button role="tab" aria-selected={tab === 'sides'} class:on={tab === 'sides'} onclick={() => (tab = 'sides')}>{t('Side threads')}</button>{/if}
    </div>
    <span class="grow"></span>
    {#if tab === 'thread' && cur}<button class="btn sm ghost" onclick={() => inTerminal(cur.id)} title={t('Its CLI’s own screen: menus, choices, commands the Chat does not offer')}>{t('Terminal')}</button>{/if}
    <AssistantQuiet {acts} />
  </div>

  {#if tab === 'said'}
    <div class="list">
      {#each told as l (l.at + l.text)}
        <div class="said" class:notice={l.level === 'notice'} class:fresh={freshAt.has(l.at)}>
          <span class="mini"><Creature stage={look.stage} form={look.form} face="happy" color={look.color} /></span>
          <span class="txt"><span>{l.text}</span><small>{[l.source, `${time(l.at)} · ${ago(l.at)}`].filter(Boolean).join(' · ')}</small></span>
        </div>
      {:else}
        <p class="none">{t('Nothing said on its own yet: it speaks when Prism’s events deserve it, and twice a day for its briefs.')}</p>
      {/each}
    </div>
  {:else if tab === 'orders'}
    <div class="list"><AssistantOrders {snap} {acts} /></div>
  {:else if tab === 'sides'}
    <div class="list">
      {#each sides as x (x.agent)}
        <button class="side" onclick={() => openAgents(x.agent)}>
          <Icon name="branch" size={14} /><span class="txt"><span>{x.title}</span><small>{ago(x.at)}</small></span><Icon name="next" />
        </button>
      {/each}
    </div>
  {:else if cur}
    {#key cur.id}
      <div class="chat"><ChatView id={cur.id} agent={cur} working={cur.status === 'running'} {acts} typing={false} passkey {pending} onlanded={() => (pending = null)} onterminal={() => inTerminal(cur.id)} /></div>
    {/key}
  {:else}
    <div class="blank">
      <Companion {snap} size={56} />
      <p>{th.sessions.length ? t('Its last session has ended: your next words start a new one, the thread goes on.') : t('One thread, always the same: ask it anything about your work, from here or from the computer. Nothing is created nor launched without your click.')}</p>
    </div>
  {/if}

  {#if acts}
    <form class="dock" onsubmit={(e) => { e.preventDefault(); void send() }}>
      <textarea bind:value={draft} rows="1" placeholder={t('Write to the assistant…')} aria-label={t('Write to the assistant…')} enterkeyhint="send"
        onkeydown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); void send() } }}></textarea>
      <button class="btn primary" type="submit" disabled={!draft.trim() || sending} aria-label={t('Send')}><Icon name="send" /></button>
    </form>
  {:else}
    <p class="ro">{t('Read only: the phone’s actions are off on the computer (Settings › Remote).')}</p>
  {/if}
</div>

<style>
  .ra { flex: 1 1 auto !important; min-height: 0; display: flex; flex-direction: column; gap: 8px; }
  .head { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .who { display: inline-flex; align-items: center; gap: 6px; }
  .mini { display: inline-flex; flex: none; width: 18px; height: 18px; }
  .tabs { display: flex; gap: 4px; }
  .tabs button { position: relative; padding: 6px 12px; border: 1px solid var(--border); border-radius: var(--r12); background: var(--surface); color: var(--text-muted); font: inherit; font-size: var(--fs-meta); }
  .tabs button.on { color: var(--text); border-color: var(--info); }
  .n { margin-left: 6px; padding: 0 5px; border-radius: var(--r8); background: var(--info); color: var(--surface); font-size: var(--fs-micro); }
  .grow { flex: 1; }
  .chat { position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column; border: 1px solid var(--border); border-radius: var(--r12); overflow: hidden; background: var(--surface); }
  .list { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 6px; }
  .said, .side { display: flex; align-items: flex-start; gap: 10px; padding: 10px 12px; border: 1px solid var(--border); border-radius: var(--r12); background: var(--surface); color: var(--text); font: inherit; text-align: left; }
  .said :global(svg) { flex: none; margin-top: 2px; color: var(--text-muted); }
  .said.notice :global(svg) { color: var(--info); }
  .said.fresh { border-color: var(--info); }
  .side { align-items: center; width: 100%; }
  .txt { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .txt small { color: var(--text-muted); font-size: var(--fs-meta); }
  .none, .ro { margin: 8px 2px; color: var(--text-muted); font-size: var(--fs-meta); }
  .blank { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 10px; padding: 20px; text-align: center; color: var(--text-muted); }
  .blank :global(svg) { color: var(--info); }
  .dock { display: flex; align-items: flex-end; gap: 8px; }
  .dock textarea { flex: 1; min-height: 40px; max-height: 30dvh; padding: 9px 12px; border: 1px solid var(--border); border-radius: var(--r12); background: var(--bg); color: var(--text); font: inherit; font-size: var(--fs-head); resize: none; field-sizing: content; }
  .dock .btn { height: 40px; }
</style>
