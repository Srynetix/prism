<script lang="ts">
  import { openNamed, type FileLink, type Host } from '../../chat-files.svelte'
  import { t } from '../../i18n.svelte'

  /**
   * A file named in an agent's Chat: a click opens it in its Files tab. Text rather than a button:
   * a long path wraps with the line, and is copied with it.
   */
  let { host, file, text, code = false }: { host: Host; file: FileLink; text: string; code?: boolean } = $props()

  const where = $derived(`${file.place ? `${file.place.split('/').pop()}/` : ''}${file.path}${file.line ? `:${file.line}` : ''}`)
  function open(e: Event) {
    // Selecting its text is not a click on it.
    if (e.type === 'click' && !getSelection()?.isCollapsed) return
    e.preventDefault()
    e.stopPropagation()
    void openNamed(host, file)
  }
</script>

<span class="file" class:code role="link" tabindex="0" title={t('Open {file} in Files', { file: where })} onclick={open} onkeydown={(e) => e.key === 'Enter' && open(e)}>{text}</span>

<style>
  .file { cursor: pointer; color: var(--info); text-decoration: underline; text-decoration-color: color-mix(in srgb, currentColor 35%, transparent); text-underline-offset: 2px; }
  .file:hover { text-decoration-color: currentColor; }
  .code { padding: 1px 5px; border-radius: var(--r4); background: var(--surface-muted); font-family: var(--mono); font-size: var(--fs-mono); }
  :global(.md.doc) .code { font-size: var(--fs-title); }
</style>
