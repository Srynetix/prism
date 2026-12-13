<script lang="ts">
  import Creature from '../../blocks/fun/Creature.svelte'
  import { companionFace, lookOf, moment, talk, working } from '../../companion.svelte'
  import type { Snapshot } from '../../bindings/Snapshot'

  /**
   * The assistant's face, the Pet's body: its stage, form and colour, its expression following
   * what the assistant does (companion.svelte.ts). A turn that ends, a line it tells: it talks a
   * moment. `size` in pixels.
   */
  let { snap, size = 28, label }: { snap: Snapshot | null | undefined; size?: number; label?: string } = $props()

  const look = $derived(lookOf(snap))
  let now = $state(Date.now())
  const shown = $derived(companionFace(snap, moment, now))

  // A turn just ended, a line just told: it talks.
  let wasWorking: boolean | null = null
  let told: number | null = null
  $effect(() => {
    const w = working(snap)
    const n = snap?.assistant?.told?.lines?.length ?? 0
    if ((wasWorking && !w) || (told !== null && n > told)) talk()
    wasWorking = w
    told = n
  })

  // Woken only when a moment ends (talking, pleased, listening): no clock ticking meanwhile.
  $effect(() => {
    const t = Date.now()
    const next = [moment.talkUntil, moment.cheerUntil, moment.listenUntil].filter((u) => u > t)
    if (!next.length) return
    const timer = setTimeout(() => (now = Date.now()), Math.min(...next) - t + 20)
    return () => clearTimeout(timer)
  })
</script>

<span class="companion" style:width="{size}px" style:height="{size}px" title={label}>
  <Creature stage={look.stage} form={look.form} face={shown.face} flag={shown.flag} color={look.color} label={label} />
</span>

<style>
  .companion { display: inline-flex; flex-shrink: 0; }
</style>
