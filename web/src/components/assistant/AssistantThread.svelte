<script lang="ts">
  import Icon from '../Icon.svelte'
  import AgentChat from '../AgentChat.svelte'
  import Terminal from '../Terminal.svelte'
  import Markdown from '../Markdown.svelte'
  import { t } from '../../i18n.svelte'
  import { live } from '../../live.svelte'
  import { keys } from '../../platform'
  import { hit } from '../../shortcuts'
  import { agentConversation } from '../../agents.svelte'
  import { setPending } from '../../chat-drafts.svelte'
  import { toastError } from '../../toast.svelte'
  import { askPrism, assistantView, closeAssistant, currentSession, openAssistant, say, threadOf } from '../../assistant.svelte'
  import type { ConversationTurn } from '../../bindings/ConversationTurn'
  import type { ThreadRotation } from '../../bindings/ThreadRotation'
  import type { ThreadSession } from '../../bindings/ThreadSession'
  import { colorOf, listen, lookOf } from '../../companion.svelte'
  import Companion from './Companion.svelte'
  import AssistantIdentity from './AssistantIdentity.svelte'
  import ChatOrTerminal from './ChatOrTerminal.svelte'
  import { silentReply } from '../chat/turns'

  /**
   * The assistant's main thread: one conversation, made of the sessions Prism takes turns with
   * behind it (a new day, a full context, one that ended: the last words handed over). The earlier
   * sessions read only, folded under their day (their turns read when unfolded); the current one's
   * Chat at the foot, its words through `assistant_say`, which starts the next session when it must.
   * The side threads opened from a session are lines in it.
   */
  const th = $derived(threadOf(live.snapshot))
  const cur = $derived(currentSession(live.snapshot))
  const earlier = $derived(th.sessions.slice(0, -1))
  const current = $derived(th.sessions.at(-1) ?? null)
  const sidesOf = (session: string | null) => th.sides.filter((x) => (x.session ?? null) === session)

  const WHY: Record<ThreadRotation, () => string> = {
    first: () => t('the thread begins'),
    daily: () => t('a new day'),
    context: () => t('the previous one was full'),
    ended: () => t('the previous one had ended'),
  }
  const day = (iso: string) => new Date(iso).toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short' })
  const time = (iso: string) => new Date(iso).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
  const full = $derived(cur?.context?.size ? Math.round((Number(cur.context.used) * 100) / Number(cur.context.size)) : null)

  /** The earlier sessions' turns, read once unfolded. */
  let turns = $state<Record<string, ConversationTurn[] | 'loading' | 'none'>>({})
  async function unfold(s: ThreadSession, open: boolean) {
    if (!open || turns[s.agent]) return
    turns[s.agent] = 'loading'
    try {
      const c = await agentConversation(s.agent, 40)
      turns[s.agent] = c?.turns.length ? c.turns : 'none'
    } catch {
      turns[s.agent] = 'none'
    }
  }
  /** Its words: the text it wrote in the turn, its tools and its « — » (nothing worth a word) left out. */
  const words = (turn: ConversationTurn) =>
    turn.entries
      .filter((e) => e.type === 'text' && !silentReply(e))
      .map((e) => (e as { text: string }).text)
      .join('\n\n')
      .trim()

  async function onsend(text: string): Promise<string> {
    const was = cur?.id
    const id = await say(text)
    if (was && id !== was) {
      setPending(was, null)
      setPending(id, text)
      return t('A new session took it: the thread goes on')
    }
    return t('Sent')
  }

  let draft = $state('')
  async function first() {
    const text = draft.trim()
    if (!text || assistantView.asking) return
    if (await askPrism(text)) draft = ''
  }
  const EXAMPLES = [
    t('Create a ticket for the shop app to export orders as CSV'),
    t('Implement ticket SHOP-214 on the back'),
    t('What awaits me this morning?'),
  ]
</script>

{#snippet sides(session: string | null)}
  {#each sidesOf(session) as x (x.agent)}
    <button class="side" onclick={() => openAssistant(x.agent, 'conversations')} title={t('Open this side thread')}>
      <Icon name="branch" size={12} /><span>{t('Side thread')} · <b>{x.title}</b></span><span class="grow"></span><small>{time(x.at)}</small>
    </button>
  {/each}
{/snippet}

<div class="thread" style:--assistant={colorOf(live.snapshot)}>
  {#if !th.met}
    <!-- Its first meeting: it introduces itself, you choose its name, colour, voice and briefs. -->
    <div class="meet"><AssistantIdentity mode="meeting" /></div>
  {:else}
  {#if earlier.length || (current && !cur)}
    <div class="past">
      {@render sides(null)}
      {#each current && !cur ? th.sessions : earlier as s (s.agent)}
        <details ontoggle={(e) => unfold(s, (e.currentTarget as HTMLDetailsElement).open)}>
          <summary><span class="sep">{day(s.started_at)} · {time(s.started_at)} · {WHY[s.reason]()}</span></summary>
          {#if turns[s.agent] === 'loading'}
            <p class="none">{t('Reading…')}</p>
          {:else if turns[s.agent] === 'none'}
            <p class="none">{t('Nothing to read of this session any more.')}</p>
          {:else if Array.isArray(turns[s.agent])}
            {#each turns[s.agent] as ConversationTurn[] as turn (turn.n)}
              {#if turn.prompt.trim()}<div class="me">{turn.prompt}</div>{/if}
              {#if words(turn)}<div class="it"><Markdown text={words(turn)} /></div>{/if}
            {/each}
          {/if}
          {@render sides(s.agent)}
        </details>
      {/each}
    </div>
  {/if}

  {#if cur && current}
    <div class="sep now">
      <Companion snap={live.snapshot} size={22} /><b class="who">{lookOf(live.snapshot).name}</b> · {day(current.started_at)} · {time(current.started_at)} · {WHY[current.reason]()}{#if full !== null} · {t('{n}% of its context', { n: full })}{/if}
      <ChatOrTerminal />
    </div>
    {@render sides(current.agent)}
    {#key cur.id}
      {#if assistantView.terminal}
        <div class="host term"><Terminal id={cur.id} /></div>
      {:else}
        <div class="host"><AgentChat agent={cur} {onsend} onterminal={() => (assistantView.terminal = true)} /></div>
      {/if}
    {/key}
  {:else}
    <div class="ask">
      {#if !th.sessions.length}
        <h2><Companion snap={live.snapshot} size={44} />{lookOf(live.snapshot).name}</h2>
        <p class="lead">{t('One thread, always the same: it remembers what you said yesterday. It finds the repository, reads the tickets and the code, and proposes a ticket or an agent to launch. Nothing is created nor launched without your click.')}</p>
      {/if}
      <!-- svelte-ignore a11y_autofocus -->
      <textarea bind:value={draft} rows="3" autofocus oninput={listen} placeholder={t('Create a ticket for…, Implement…, Where are we on…?')}
        onkeydown={(e) => { if (hit('assistant', e)) { e.preventDefault(); closeAssistant() } else if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); void first().catch((err) => toastError(String(err))) } }}></textarea>
      <div class="row">
        <button class="btn primary" style:--btn-c="var(--info)" style:--btn-on="var(--surface)" onclick={first} disabled={!draft.trim() || assistantView.asking}>{assistantView.asking ? t('Starting…') : t('Ask')}</button>
        <span class="hint">{keys('↵')} {t('asks')} · {keys('⇧↵')} {t('a new line')}</span>
      </div>
      {#if !th.sessions.length}
        <div class="ex">
          {#each EXAMPLES as e (e)}<button class="chip" onclick={() => (draft = e)}>{e}</button>{/each}
        </div>
      {/if}
    </div>
  {/if}
  {/if}
</div>

<style>
  .thread { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .past { flex: 0 1 auto; max-height: 45%; overflow: auto; padding: 4px 12px; border-bottom: 1px solid var(--border); }
  details { margin: 2px 0; }
  summary { cursor: pointer; list-style: none; }
  summary::-webkit-details-marker { display: none; }
  .sep { display: flex; align-items: center; gap: 8px; color: var(--text-muted); font-size: var(--fs-tag); }
  .sep::before, .sep::after { content: ''; flex: 1; height: 1px; background: var(--border); }
  .sep.now { padding: 6px 12px 2px; }
  .sep.now::after { display: none; }
  details[open] summary .sep { color: var(--text); }
  .me { margin: 6px 0 4px auto; max-width: 80%; width: fit-content; padding: 5px 10px; border-radius: var(--r12) var(--r6) var(--r12) var(--r12); background: var(--surface-muted); white-space: pre-wrap; }
  .it { margin: 4px 0 8px; max-width: 92%; padding: 5px 10px; border-radius: var(--r6) var(--r12) var(--r12) var(--r12); background: color-mix(in srgb, var(--assistant) 12%, var(--surface)); }
  .meet { flex: 1; min-height: 0; overflow: auto; }
  .who { color: var(--text); font-weight: 600; }
  .none { margin: 6px 0; color: var(--text-muted); font-size: var(--fs-meta); }
  .side { display: flex; align-items: center; gap: 8px; width: 100%; margin: 4px 0; padding: 5px 10px; border: 1px dashed var(--border); border-radius: var(--r8, 8px); background: none; color: var(--text-muted); font: inherit; font-size: var(--fs-meta); text-align: left; cursor: pointer; }
  .side:hover { border-color: var(--info); color: var(--text); }
  .side b { color: var(--text); font-weight: 600; }
  .side small { font-size: var(--fs-tag); }
  .grow { flex: 1; }
  :global(.thread > .side) { margin: 2px 12px; width: auto; }
  /* The Chat fills its host (`.achat` is absolute): positioned, or it would cover the whole drawer. */
  .host { position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .host.term { padding: 4px 8px 8px; }
  .ask { max-width: 620px; width: 100%; margin: 6vh auto 0; padding: 0 20px; box-sizing: border-box; }
  .ask h2 { display: flex; align-items: center; gap: 8px; margin: 0 0 6px; font-size: var(--fs-big); }
  .lead { margin: 0 0 12px; color: var(--text-muted); }
  .ask textarea { width: 100%; box-sizing: border-box; padding: 8px 10px; border: 1px solid var(--border); border-radius: var(--r8, 8px); background: var(--bg); color: var(--text); font: inherit; font-size: var(--fs-title); resize: vertical; }
  .row { display: flex; align-items: center; gap: 10px; margin-top: 8px; }
  .hint { color: var(--text-muted); font-size: var(--fs-tag); }
  .ex { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 16px; }
  .chip { padding: 3px 9px; border: 1px solid var(--border); border-radius: var(--r12); background: var(--surface); color: var(--text-muted); font: inherit; font-size: var(--fs-meta); cursor: pointer; }
  .chip:hover { border-color: var(--info); color: var(--text); }
</style>
