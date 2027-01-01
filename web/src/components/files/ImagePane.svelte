<script lang="ts">
  import { tick } from 'svelte'
  import { t } from '../../i18n.svelte'

  /**
   * An image of the Files tab, whole in its pane; a click (a tap) enlarges it there, around that
   * point, another puts it back. On a checkerboard: what is transparent shows.
   */
  let { url, path, onsize }: {
    url: string
    path: string
    /** Its own size in pixels, once read; null: it cannot be shown. */
    onsize: (px: { w: number; h: number } | null) => void
  } = $props()

  let box: HTMLButtonElement | undefined = $state()
  let img: HTMLImageElement | undefined = $state()
  let failed = $state(false)
  /** Its width enlarged, in px; null: whole in the pane. */
  let width = $state<number | null>(null)

  // Another image, or this one made again.
  $effect(() => {
    void url
    failed = false
  })
  $effect(() => {
    void path
    width = null
  })
  // An SVG may have no size of its own.
  const onload = () => img && onsize({ w: img.naturalWidth, h: img.naturalHeight })
  const onerror = () => {
    failed = true
    onsize(null)
  }

  async function toggle(e: MouseEvent) {
    if (!box || !img) return
    if (width !== null) return void (width = null)
    const was = img.getBoundingClientRect()
    // From the keyboard: its middle.
    const at = e.detail ? { x: e.clientX, y: e.clientY } : { x: was.left + was.width / 2, y: was.top + was.height / 2 }
    const part = (p: number, from: number, size: number) => Math.max(0, Math.min(1, (p - from) / (size || 1)))
    const [fx, fy] = [part(at.x, was.left, was.width), part(at.y, was.top, was.height)]
    // Its own size, or at least twice what showed, the pane's width for a small one.
    width = Math.max(img.naturalWidth, was.width * 2, box.clientWidth)
    await tick()
    const now = img.getBoundingClientRect()
    box.scrollBy(now.left + fx * now.width - at.x, now.top + fy * now.height - at.y)
  }
</script>

{#if failed}
  <p class="empty note">{t('This image cannot be shown here: download it.')}</p>
{:else}
  <button class="box" class:big={width !== null} bind:this={box} onclick={toggle} title={width === null ? t('Enlarge') : t('Whole')}>
    <img src={url} alt={path} bind:this={img} {onload} {onerror} style:width={width === null ? null : `${width}px`} draggable="false" />
  </button>
{/if}

<style>
  .note { padding: 12px; font-size: var(--fs-meta); }
  /* Centred by its margins: an image larger than the pane scrolls from its very edges. */
  .box { flex: 1; min-height: 0; min-width: 0; display: flex; padding: 10px; border: none; overflow: auto; cursor: zoom-in; background: repeating-conic-gradient(var(--surface-muted) 0 25%, var(--surface) 0 50%) 0 0 / 16px 16px; }
  .box.big { cursor: zoom-out; }
  .box:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  img { display: block; margin: auto; max-width: 100%; max-height: 100%; object-fit: contain; }
  .big img { flex: none; max-width: none; max-height: none; height: auto; }
</style>
