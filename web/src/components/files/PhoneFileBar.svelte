<script lang="ts">
  import type { Snippet } from 'svelte'
  import Icon from '../Icon.svelte'
  import Sheet from '../ui/Sheet.svelte'
  import { PHONE_SIZES, phoneSize, phoneText, setPhoneText } from '../../files-editor.svelte'
  import type { IconName } from '../../icons'
  import { t } from '../../i18n.svelte'

  /**
   * The header of a file on the phone: ‹ back to the list, its name over its folder, its one
   * main action (Edit, then Save or Done) and, behind ⋯, a sheet with the others and
   * how its text shows on this phone.
   */
  let { path, text, actions, onback, main }: {
    path: string
    /** It shows as text: its size and its long lines are offered. */
    text: boolean
    actions: { icon: IconName; label: string; run: () => void }[]
    /** Absent: the list is beside it. */
    onback?: () => void
    main: Snippet
  } = $props()

  const cut = $derived(path.lastIndexOf('/') + 1)
  let more = $state(false)
</script>

<header class="bar">
  {#if onback}<button class="btn ghost icon" onclick={onback} aria-label={t('Back to the files')}><Icon name="chevronLeft" size={20} /></button>{/if}
  <span class="file"><b>{path.slice(cut)}</b>{#if cut}<small>{path.slice(0, cut - 1)}</small>{/if}</span>
  {@render main()}
  <button class="btn ghost icon" onclick={() => (more = true)} aria-expanded={more} aria-label={t('What to do with this file')}><Icon name="more" size={18} /></button>
</header>
{#if more}
  <Sheet key="file-actions" label={t('What to do with this file')} onclose={() => (more = false)}>
    <p class="path">{path}</p>
    <div class="group">
      {#each actions as a (a.label)}<button onclick={() => { more = false; a.run() }}><Icon name={a.icon} size={16} />{a.label}</button>{/each}
    </div>
    {#if text}
      <div class="group">
        <button onclick={() => setPhoneText({ wrap: !phoneText.wrap })} role="switch" aria-checked={phoneText.wrap}>{t('Wrap long lines')}<span class="end">{#if phoneText.wrap}<Icon name="check" size={16} />{/if}</span></button>
        <div class="size">
          <span>{t('Text size')}</span>
          <button class="btn icon" onclick={() => setPhoneText({ size: phoneSize() - 1 })} disabled={phoneSize() <= PHONE_SIZES[0]} aria-label={t('Smaller text')}><Icon name="none" /></button>
          <b>{phoneSize()}</b>
          <button class="btn icon" onclick={() => setPhoneText({ size: phoneSize() + 1 })} disabled={phoneSize() >= PHONE_SIZES[1]} aria-label={t('Larger text')}><Icon name="plus" /></button>
        </div>
      </div>
    {/if}
  </Sheet>
{/if}

<style>
  .bar { display: flex; align-items: center; gap: 6px; min-height: 48px; padding: 0 4px; }
  .bar .btn.icon { width: 40px; height: 40px; flex: none; }
  .file { flex: 1; min-width: 0; display: flex; flex-direction: column; line-height: 1.25; }
  .file:first-child { padding-left: 8px; }
  .file b, .file small { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .file b { font-size: var(--fs-title); }
  /* Too long, its end stays: the nearest folders. */
  .file small { direction: rtl; text-align: left; font: var(--fs-tag) var(--mono); color: var(--text-muted); unicode-bidi: plaintext; }
  .path { margin: 0 4px 8px; color: var(--text-muted); font: var(--fs-meta) var(--mono); overflow-wrap: anywhere; }
  .group { flex: none; display: flex; flex-direction: column; margin-bottom: 8px; border: 1px solid var(--border); border-radius: var(--r-layer); overflow: hidden; }
  .group > * { display: flex; align-items: center; gap: 10px; min-height: 48px; padding: 0 14px; border: none; border-bottom: 1px solid var(--border); background: none; color: var(--text); font: inherit; font-size: var(--fs-head); text-align: left; }
  .group > :last-child { border-bottom: none; }
  .end { margin-left: auto; color: var(--accent); }
  .size span { flex: 1; }
  .size b { min-width: 24px; text-align: center; font-variant-numeric: tabular-nums; }
  .size .btn { width: 40px; height: 36px; }
</style>
