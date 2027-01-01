<script lang="ts">
  import type { Agent, ContextUse } from '../types'
  import { clock } from '../clock.svelte'
  import { fullness, idleMinutes } from '../compaction'
  import { t } from '../i18n.svelte'

  /**
   * How much of an agent's context window its conversation fills, at its last reply: under its
   * terminal, a bar, the tokens used and what remains; `compact`, in the list, the percentage
   * only. The point where Claude Code compacts it on its own is marked on the bar, and what
   * remains is counted up to it: 70 % of the way there, then 85 %, warned, then alarming. `agent`:
   * left at its prompt, the minutes before it is compacted for being idle. Window unknown (a
   * Command Code model other than its default one): the tokens alone, no bar. `fill`, on a phone:
   * the bar takes the width left, the percentage and what remains beside it (the tokens used in
   * its title).
   */
  let { context, agent, compact = false, fill = false }: { context: ContextUse; agent?: Agent; compact?: boolean; fill?: boolean } = $props()

  /** The idle compaction is told from this many minutes before it. */
  const SOON = 20
  const size = $derived(context.size)
  const full = $derived(fullness(context))
  const pct = $derived(Math.round(full.share * 100))
  const waits = $derived(agent?.context?.compaction?.idle_at ? idleMinutes(agent, clock(20_000).now) : null)
  const idle = $derived(waits !== null && waits <= SOON ? waits : null)
  const level = $derived(full.level === 'ok' && idle !== null ? 'warn' : full.level)
  const tokens = (n: number) => (n >= 1_000_000 ? `${+(n / 1_000_000).toFixed(1)}M` : `${Math.round(n / 1000)}k`)
  const remains = $derived(full.at ? t('{n} before compaction', { n: tokens(full.left) }) : t('{n} left', { n: tokens(full.left) }))
  const title = $derived(
    [
      !size
        ? t('Context: {used} tokens at the last reply; the window of this model is not known', { used: tokens(context.used) })
        : full.at
          ? t('Context window: {used} of {size} tokens used at the last reply; compacted on its own near {at}, {left} from there', { used: tokens(context.used), size: tokens(size), at: tokens(full.at), left: tokens(full.left) })
          : t('Context window: {used} of {size} tokens used at the last reply, {left} left', { used: tokens(context.used), size: tokens(size), left: tokens(full.left) }),
      waits !== null && t('Left idle, compacted in about {n} min', { n: waits }),
    ]
      .filter(Boolean)
      .join(' · '),
  )
</script>

{#if size}
  <span class="ctx {level}" class:compact class:fill class:said={fill && full.at} {title} aria-label={title}>
    <span class="bar"><i style:width="{full.share * 100}%"></i>{#if full.mark}<em style:left="{full.mark * 100}%"></em>{/if}</span>
    {#if compact}{pct}%{:else}<b>{pct}%</b>{#if !fill}<span>{t('{used} / {size} tokens', { used: tokens(context.used), size: tokens(size) })}</span><span>·</span>{/if}<span class="rest">{idle === null ? remains : fill ? t('compacted in {n} min', { n: idle }) : t('idle: compacted in {n} min', { n: idle })}</span>{/if}
  </span>
{:else}
  <span class="ctx" class:compact {title} aria-label={title}>{#if compact}{tokens(context.used)}{:else}<span>{t('{n} tokens', { n: tokens(context.used) })}</span>{/if}</span>
{/if}

<style>
  .ctx { display: inline-flex; align-items: center; gap: 5px; font-size: var(--fs-meta); color: var(--text-muted); white-space: nowrap; font-variant-numeric: tabular-nums; }
  .ctx:not(.compact) { gap: 8px; }
  /* On a phone, the words say it is the context: the room goes to them. */
  .ctx:not(.compact, .said)::before { content: 'Context'; }
  b { font-weight: 600; }
  .bar { position: relative; width: 160px; height: 4px; border-radius: var(--r2); background: var(--surface-muted); overflow: hidden; }
  .compact .bar { width: 22px; }
  .fill { flex: 1; min-width: 0; }
  .fill .rest { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .fill .bar { flex: 1; width: auto; min-width: 32px; }
  .bar i { display: block; height: 100%; border-radius: var(--r2); background: var(--k); }
  .bar em { position: absolute; top: 0; bottom: 0; width: 2px; margin-left: -1px; background: var(--text); }
  .ok { --k: var(--ok); }
  .warn { --k: var(--warn); color: var(--warn); }
  .ko { --k: var(--ko); color: var(--ko); }
</style>
