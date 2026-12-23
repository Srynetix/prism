<script lang="ts">
  import { agentsSettings, insertInAgent } from '../agents.svelte'
  import { used } from '../feature-use.svelte'
  import { sendPrompt } from '../agent-inbox.svelte'
  import { answersFor, dismissSuggestion, earlierSuggestionsOf, onPhone, sendFromPhone, sendSuggestion, suggestionOf } from '../quick-answers'
  import { anchored, dismissable, exclusive } from '../popup'
  import { untrack } from 'svelte'
  import { pushLayer } from '../layers.svelte'
  import Icon from './Icon.svelte'
  import { toast, toastError, toastInfo } from '../toast.svelte'
  import type { Agent } from '../types'
  import { t } from '../i18n.svelte'

  /**
   * Quick answers (quick-answers.ts) of an agent at its prompt: a click sends the text (through the
   * inbox: never twice), ⇧-click or an answer with `submit = false` types it into its input, to
   * finish. Nothing while it works or asks for a permission. `compact`: the first three, small
   * (a pane's header, a row, an alert); `bar`: the agent view's line under the terminal. First,
   * the prompt the agent suggests itself (Claude Code's dimmed text in its input), sent as it is;
   * then (not `compact`) « ↳ n », its earlier suggestions kept by the computer: a click sends one,
   * ⇧-click types it to finish, × no longer offers it.
   */
  let { agent, compact = false, bar = false }: { agent: Agent; compact?: boolean; bar?: boolean } = $props()

  const all = $derived(answersFor(agentsSettings().quick_answers, agentsSettings().prompt_language, agent))
  const suggested = $derived(suggestionOf(agent))
  const shown = $derived(compact ? all.slice(0, suggested ? 2 : 3) : all)
  const earlier = $derived(compact ? [] : earlierSuggestionsOf(agent))
  let open = $state(false)
  let button: HTMLButtonElement | undefined = $state()
  let menu: HTMLDivElement | undefined = $state()
  $effect(() => {
    if (!earlier.length) open = false
  })
  // Open, a layer on top: Escape closes it first, not the agent's panel.
  $effect(() => {
    if (!open) return
    return untrack(() => pushLayer({ kind: 'menu', key: 'agent-suggestions', el: () => menu, close: () => (open = false), outside: false })).remove
  })
  function toBody(node: HTMLElement) {
    document.body.appendChild(node)
    return () => node.remove()
  }
  /** An earlier suggestion: sent, or (⇧-click, at the desk) typed into its input to finish. */
  async function pickEarlier(e: MouseEvent, text: string) {
    open = false
    if (e.shiftKey && !onPhone()) {
      e.stopPropagation()
      try {
        await insertInAgent(agent.id, text)
        toast(t('Typed into {agent}: finish it there', { agent: agent.title }))
      } catch (err) {
        toastError(t('Not sent to {agent}: {error}', { agent: agent.title, error: String(err) }))
      }
    } else await suggest(e, text)
  }
  async function dismiss(e: MouseEvent, text: string) {
    e.stopPropagation()
    try {
      await dismissSuggestion(agent, text)
    } catch (err) {
      toastError(String(err))
    }
  }
  /** Clicked: the buttons wait for the agent to leave its prompt (or 4 s). */
  let busy = $state(false)

  async function suggest(e: MouseEvent, text: string) {
    e.stopPropagation()
    if (busy) return
    busy = true
    setTimeout(() => (busy = false), 4000)
    try {
      await sendSuggestion(agent, text)
      toast(t('“{text}” sent to {agent}', { text, agent: agent.title }))
    } catch (err) {
      busy = false
      toastError(t('Not sent to {agent}: {error}', { agent: agent.title, error: String(err) }))
    }
  }

  async function answer(e: MouseEvent, q: (typeof all)[number]) {
    e.stopPropagation()
    if (busy) return
    busy = true
    setTimeout(() => (busy = false), 4000)
    used('quick-answer')
    try {
      if (onPhone()) {
        await sendFromPhone(agent, q)
        toast(q.submit ? t('“{text}” sent to {agent}', { text: q.label, agent: agent.title }) : t('Typed into {agent}: finish it there', { agent: agent.title }))
      } else if (!q.submit || e.shiftKey) {
        await insertInAgent(agent.id, q.sent)
        toast(t('Typed into {agent}: finish it there', { agent: agent.title }))
      } else {
        const r = await sendPrompt(agent.id, q.sent)
        if (r === 'sent') toast(t('“{text}” sent to {agent}', { text: q.label, agent: agent.title }))
        else if (r === 'queued') toastInfo(t('“{text}” goes to {agent} once its menu is answered', { text: q.label, agent: agent.title }))
        else toastInfo(t('Already sent to {agent}', { agent: agent.title }))
      }
    } catch (err) {
      busy = false
      toastError(t('Not sent to {agent}: {error}', { agent: agent.title, error: String(err) }))
    }
  }
</script>

{#if shown.length || suggested || earlier.length}
  <span class="qa" class:compact class:bar role="group" aria-label={t('Quick answers to {agent}', { agent: agent.title })}>
    {#if bar}<span class="lbl">{t('Answer')}</span>{/if}
    {#if suggested}<button class="btn sm sugg" disabled={busy} onclick={(e) => suggest(e, suggested)} title={t('Its own suggestion, sent as it is: {text}', { text: suggested })}>↳ <span>{suggested}</span></button>{/if}
    {#if earlier.length}<button bind:this={button} class="btn sm sugg more" class:open disabled={busy} onclick={(e) => { e.stopPropagation(); open = !open }} aria-haspopup="menu" aria-expanded={open} title={t('Its earlier suggestions ({n})', { n: earlier.length })}>↳ {earlier.length}<Icon name="down" size={10} /></button>{/if}
    {#each shown as q, i (i)}
      <button class="btn sm" class:first={i === 0} disabled={busy} onclick={(e) => answer(e, q)} title="{q.sent}{q.submit ? ` · ${t('⇧-click: type it, to finish')}` : ` ${t('(typed, to finish)')}`}">{q.label}</button>
    {/each}
  </span>
{/if}
{#if open && earlier.length}
  <div class="menu popover" role="menu" tabindex="-1" bind:this={menu} {@attach toBody} {@attach anchored(() => button, { align: 'start' })} {@attach exclusive(() => (open = false))} {@attach dismissable(() => (open = false), { trigger: () => button, resize: true, escape: false })}>
    <div class="hd">{t('Its earlier suggestions')}</div>
    {#each earlier as text (text)}
      <div class="row">
        <button class="mi" role="menuitem" disabled={busy} onclick={(e) => pickEarlier(e, text)} title={onPhone() ? t('Sent as it is: {text}', { text }) : `${t('Sent as it is: {text}', { text })} · ${t('⇧-click: type it, to finish')}`}>↳ <span>{text}</span></button>
        <button class="btn sm icon ghost" onclick={(e) => dismiss(e, text)} title={t('No longer offer it')} aria-label={t('No longer offer it')}><Icon name="close" size={10} /></button>
      </div>
    {/each}
  </div>
{/if}

<style>
  .qa { display: inline-flex; align-items: center; gap: 5px; flex-wrap: wrap; min-width: 0; }
  .qa.bar { display: flex; padding: 6px 10px; border-top: 1px solid var(--border); background: var(--surface); }
  .lbl { margin-right: 2px; color: var(--text-muted); font-size: var(--fs-tag); }
  .qa .first { border-color: var(--accent); }
  .qa .btn:hover:not(:disabled) { border-color: var(--accent); color: var(--accent); }
  .qa .sugg { max-width: 280px; border-style: dashed; border-color: var(--accent); color: var(--accent); }
  .sugg span { overflow: hidden; text-overflow: ellipsis; }
  .compact .sugg { max-width: 150px; }
  .qa .more { display: inline-flex; align-items: center; gap: 3px; }
  .qa .more.open { background: color-mix(in srgb, var(--accent) 12%, transparent); }
  .menu { position: fixed; min-width: 260px; max-width: min(480px, 90vw); max-height: 380px; overflow: auto; }
  .row { display: flex; align-items: center; gap: 4px; padding-right: 4px; }
  .row .mi { flex: 1; min-width: 0; }
  .row .mi span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .compact { flex-wrap: nowrap; gap: 3px; }
  .compact .btn { height: 18px; padding: 0 8px; font-size: var(--fs-tag); }
</style>
