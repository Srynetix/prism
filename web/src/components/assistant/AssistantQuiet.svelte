<script lang="ts">
  import Icon from '../Icon.svelte'
  import { t, tn } from '../../i18n.svelte'
  import { live } from '../../live.svelte'
  import { heldOf, quietOf, setQuiet, type QuietMode } from '../../assistant.svelte'

  /**
   * « Do not disturb » (the Assistant panel's head, the phone's Assistant tab): what Prism tells it
   * on its own held, a brief too, until it is lifted. While it holds, until when and the events
   * held, and Resume; otherwise the choice of how long. `acts` off (a phone that only reads): shown,
   * not changed.
   */
  let { acts = true }: { acts?: boolean } = $props()

  const quiet = $derived(quietOf(live.snapshot))
  const held = $derived(heldOf(live.snapshot))
  const label = $derived(
    !quiet ? '' : quiet.until ? t('Quiet until {time}', { time: quiet.until.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) }) : t('Quiet'),
  )
  let pick = $state('')
  function picked() {
    const mode = pick as QuietMode
    pick = ''
    if (mode) void setQuiet(mode)
  }
</script>

{#if quiet}
  <span class="quiet" title={held ? tn(held, '{n} event held, told once it is lifted', '{n} events held, told once it is lifted') : t('What Prism tells it on its own waits')}><Icon name="snooze" size={12} />{label}{#if held} · {held}{/if}</span>
  {#if acts}<button class="btn sm" onclick={() => setQuiet('off')}>{t('Resume')}</button>{/if}
{:else if acts}
  <select class="btn sm" bind:value={pick} onchange={picked} aria-label={t('Do not disturb')} title={t('Hold what Prism tells it on its own (events, briefs)')}>
    <option value="">{t('Do not disturb')}</option>
    <option value="hour">{t('For an hour')}</option>
    <option value="tomorrow">{t('Until tomorrow')}</option>
    <option value="on">{t('Until I resume')}</option>
  </select>
{/if}

<style>
  .quiet { display: inline-flex; align-items: center; gap: 4px; font-size: var(--fs-meta); color: var(--text-muted); }
</style>
