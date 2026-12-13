<script lang="ts">
  import Icon from '../Icon.svelte'
  import { invoke } from '../../bridge'
  import { t, tn } from '../../i18n.svelte'
  import { ago } from '../../time'
  import { toastError } from '../../toast.svelte'
  import { actionText, endText, triggerText } from '../../standing'
  import type { Snapshot } from '../../bindings/Snapshot'
  import type { StandingOrder } from '../../bindings/StandingOrder'

  /**
   * Its standing orders (`standing.json`): each one's trigger, action and end, its runs and the
   * last one, Pause and Delete. The active first; the ended stay a week, greyed. A new one comes
   * from a card of the assistant, accepted once. `acts` off (a phone that reads): nothing to click.
   */
  let { snap, acts = true }: { snap: Snapshot | null | undefined; acts?: boolean } = $props()

  const orders = $derived([...(snap?.assistant?.standing ?? [])].sort((a, b) => Number(!!a.ended) - Number(!!b.ended) || b.id - a.id))
  let busy = $state<number | null>(null)

  async function run(o: StandingOrder, command: string, args: Record<string, unknown>) {
    busy = o.id
    try {
      await invoke(command, { id: o.id, ...args })
    } catch (e) {
      toastError(String(e))
    } finally {
      busy = null
    }
  }
</script>

<div class="orders">
  {#each orders as o (o.id)}
    <div class="order" class:off={o.paused || !!o.ended}>
      <div class="top">
        <b>#{o.id} · {o.title}</b>
        <span class="grow"></span>
        {#if o.ended}<span class="tag">{t('ended')}</span>{:else if o.paused}<span class="tag">{t('paused')}</span>{/if}
      </div>
      <dl>
        <dt>{t('When')}</dt><dd>{triggerText(o.trigger)}</dd>
        <dt>{t('It does')}</dt><dd>{actionText(o.action)}</dd>
        <dt>{t('Until')}</dt><dd>{endText(o.end, o.once)}</dd>
        <dt>{t('Runs')}</dt><dd>{tn(o.runs, '{n} run', '{n} runs')}{#if o.last_run} · {t('last {ago}', { ago: ago(o.last_run) })}{#if o.last_note}: {o.last_note}{/if}{/if}</dd>
      </dl>
      {#if acts && !o.ended}
        <div class="acts">
          <button class="btn sm" disabled={busy === o.id} onclick={() => run(o, o.paused ? 'assistant_standing_resume' : 'assistant_standing_pause', {})}><Icon name={o.paused ? 'play' : 'pause'} size={12} />{o.paused ? t('Resume') : t('Pause')}</button>
          <button class="btn sm ghost" disabled={busy === o.id} onclick={() => run(o, 'assistant_standing_remove', {})}><Icon name="trash" size={12} />{t('Delete')}</button>
        </div>
      {:else if acts}
        <div class="acts"><button class="btn sm ghost" disabled={busy === o.id} onclick={() => run(o, 'assistant_standing_remove', {})}><Icon name="trash" size={12} />{t('Delete')}</button></div>
      {/if}
    </div>
  {:else}
    <p class="none">{t('No standing order. Give it one in your words in the thread — « tell me when !12 is merged », « retry the pipeline if it breaks on a flaky test », « every Monday, the sprint’s state » — and accept its card: it then acts on its own, only what can be undone.')}</p>
  {/each}
</div>

<style>
  .orders { display: flex; flex-direction: column; gap: 8px; padding: 10px 12px; overflow: auto; }
  .order { padding: 8px 10px; border: 1px solid var(--border); border-radius: var(--r8); background: var(--surface); }
  .order.off { opacity: 0.6; }
  .top { display: flex; align-items: center; gap: 8px; }
  .grow { flex: 1; }
  .tag { padding: 0 6px; border-radius: var(--r6); background: var(--surface-muted); color: var(--text-muted); font-size: var(--fs-tag); }
  dl { display: grid; grid-template-columns: max-content 1fr; gap: 2px 10px; margin: 6px 0 0; font-size: var(--fs-meta); }
  dt { color: var(--text-muted); }
  dd { margin: 0; min-width: 0; overflow-wrap: anywhere; }
  .acts { display: flex; gap: 6px; margin-top: 6px; }
  .none { margin: 12px 0; color: var(--text-muted); font-size: var(--fs-meta); }
</style>
