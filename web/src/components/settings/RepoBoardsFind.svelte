<script lang="ts">
  import { invoke } from '../../bridge'
  import { t } from '../../i18n.svelte'
  import Icon from '../Icon.svelte'

  /**
   * Settings › Work › Tracker › Obsidian › Boards: the Kanban boards found in the repositories' clones
   * (`obsidian_repo_boards`, a Markdown file whose frontmatter has `kanban-plugin`), those not
   * already a board offered, each added in one click as a board read with the code (`in_repo`).
   */
  type Row = Record<string, unknown>
  type Found = { repo: string; path: string }
  let { rows, onchange }: { rows: Row[]; onchange: (rows: Row[]) => void } = $props()

  let found = $state<Found[] | null>(null)
  let busy = $state(false)
  let error = $state<string | null>(null)
  const known = (f: Found) => rows.some((r) => r.in_repo === true && r.repo === f.repo && r.path === f.path)
  const offered = $derived((found ?? []).filter((f) => !known(f)))

  async function find() {
    busy = true
    error = null
    try {
      found = await invoke<Found[]>('obsidian_repo_boards')
    } catch (e) {
      error = String(e)
    } finally {
      busy = false
    }
  }
  const add = (f: Found) => onchange([...rows, { path: f.path, repo: f.repo, in_repo: true }])
</script>

<div class="find">
  <button class="btn sm" onclick={find} disabled={busy} title={t('The Kanban boards in the repositories’ clones (Repositories), to read with the code')}>
    <Icon name="search" />{busy ? t('Looking…') : t('Find in the repositories…')}
  </button>
  {#if error}<p class="none ko">{error}</p>
  {:else if found && !offered.length}<p class="none">{found.length ? t('Every Kanban board of the repositories is already here.') : t('No Kanban board in the repositories’ clones (a Markdown file with kanban-plugin in its frontmatter).')}</p>
  {:else if offered.length}
    <ul>
      {#each offered as f (`${f.repo}:${f.path}`)}
        <li><span><b>{f.repo}</b> <code>{f.path}</code></span><button class="btn sm" onclick={() => add(f)}><Icon name="add" />{t('Add')}</button></li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .find { display: flex; flex-direction: column; gap: 6px; align-items: flex-start; }
  ul { display: flex; flex-direction: column; gap: 4px; width: 100%; margin: 0; padding: 0; list-style: none; }
  li { display: flex; align-items: center; gap: 8px; padding: 4px 8px; border: 1px dashed var(--border); border-radius: var(--r-ctl); font-size: var(--fs-meta); }
  li span { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  code { font: var(--fs-mono) var(--mono); color: var(--text-muted); }
  .none { margin: 0; font-size: var(--fs-meta); color: var(--text-muted); }
  .none.ko { color: var(--ko); }
</style>
