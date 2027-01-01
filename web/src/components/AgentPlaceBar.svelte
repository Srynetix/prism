<script lang="ts">
  import Icon from './Icon.svelte'
  import { drafts } from '../agent-review.svelte'
  import { isDesktop } from '../bridge'
  import { repoAdd } from '../clones.svelte'
  import { folderRef } from '../places'
  import { openSettings } from '../settings.svelte'
  import { tildePath } from '../platform'
  import { t, tn } from '../i18n.svelte'
  import type { Agent } from '../types'
  import type { AgentPlace } from '../bindings/AgentPlace'

  /**
   * Which folder the Files and Diff tabs read, when an agent works in several (`Agent.places`): it
   * follows the agent, or stays on the one picked. One of a repository Prism does not know is
   * named, not read: added to the repositories first.
   */
  let { agent, places, shown, pinned, onpick }: {
    agent: Agent
    places: AgentPlace[]
    /** The folder shown; null: the agent's own. */
    shown: string | null
    pinned: boolean
    /** Another folder picked; null: follow the agent again. */
    onpick: (path: string | null) => void
  } = $props()

  const here = $derived(places.find((p) => p.path === shown) ?? places[0])
  const active = $derived(places.find((p) => p.active) ?? places[0])
  const name = (p: AgentPlace) => `${p.repo}${p.branch ? ` · ${p.branch}` : ''}`
  function label(p: AgentPlace, i: number) {
    const notes = drafts(folderRef(agent.id, i ? p.path : null)).length
    return [name(p), p.active ? t('works here') : '', notes ? tn(notes, '{n} note', '{n} notes') : '', p.known ? '' : t('not in Prism')].filter(Boolean).join(' — ')
  }
  function addRepo() {
    repoAdd.publish = ''
    repoAdd.source = active.root ?? active.path
    openSettings('repos')
  }
</script>

<div class="places">
  <Icon name="folder" size={12} />
  <select value={here.path} onchange={(e) => onpick(e.currentTarget.value)} aria-label={t('The folder shown')} title={tildePath(here.path)}>
    {#each places as p, i (p.path)}<option value={p.path} disabled={!p.known}>{label(p, i)}</option>{/each}
  </select>
  {#if here !== places[0]}<span class="pill" title={t('Out of the agent’s own folder: read here, changed by the agent')}>{t('Read-only')}</span>{/if}
  {#if pinned || (active !== here && active.known)}
    <button class="btn sm" onclick={() => onpick(null)} title={active === here ? t('Stay no more on this folder: follow the agent') : t('The agent works in {name}: show it, and follow the agent', { name: name(active) })}><Icon name="pin" size={11} />{t('Follow')}</button>
  {/if}
</div>
{#if !active.known}
  <p class="unknown">
    <span>{t('It works in {name}, a repository Prism does not know: its files are not read.', { name: name(active) })}</span>
    {#if isDesktop()}<button class="btn sm" onclick={addRepo} title={tildePath(active.root ?? active.path)}>{t('Add the repository…')}</button>{/if}
  </p>
{/if}

<style>
  .places { display: flex; align-items: center; gap: 6px; padding: 5px 8px; border-bottom: 1px solid var(--border); background: var(--surface-muted); color: var(--text-muted); font-size: var(--fs-meta); }
  select { flex: 1; min-width: 0; padding: 2px 4px; border: 1px solid var(--border); border-radius: var(--r6); background: var(--bg); color: var(--text); font: var(--fs-meta) var(--mono); text-overflow: ellipsis; }
  :global(html.remote) select { font-size: var(--fs-head); min-height: 32px; }
  .places .pill, .places .btn { flex-shrink: 0; }
  .unknown { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; margin: 0; padding: 5px 10px; border-bottom: 1px solid var(--border); background: var(--info-bg); color: var(--info); font-size: var(--fs-meta); }
  .unknown span { flex: 1; min-width: 160px; }
</style>
