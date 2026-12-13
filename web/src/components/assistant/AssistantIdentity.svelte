<script lang="ts">
  import { onMount } from 'svelte'
  import Creature from '../../blocks/fun/Creature.svelte'
  import { invoke } from '../../bridge'
  import { t } from '../../i18n.svelte'
  import { live } from '../../live.svelte'
  import { agentsSettings } from '../../agents.svelte'
  import { saveEdits } from '../../settings.svelte'
  import { petStore, savePet } from '../../blocks/fun/pet-store.svelte'
  import { lookOf } from '../../companion.svelte'
  import { toastError } from '../../toast.svelte'
  import type { Face } from '../../blocks/fun/growth'

  /**
   * Who the assistant is: the Pet, now able to talk. `meeting`: its first meeting, at the first
   * opening of its thread — it introduces itself and has you choose its name (the Pet's), its
   * colour (`[pet] color`), its voice (`tone`), « tu » or « vous » (`address`) and its briefs, then
   * says what it follows. `settings`: the same choices in Settings › Agents › Assistant, with a preview.
   */
  let { mode = 'meeting' }: { mode?: 'meeting' | 'settings' } = $props()

  type Tone = 'sober' | 'warm' | 'playful'
  const look = $derived(lookOf(live.snapshot))
  const cfg = $derived(agentsSettings().assistant)

  /** Its colours: Prism's (empty), then a few of its own. */
  const COLORS = ['', '#3b82f6', '#22a06b', '#8b5cf6', '#e5484d', '#f5a524', '#14b8a6', '#ec4899']
  const TONES: { id: Tone; label: string; sample: () => string }[] = [
    { id: 'sober', label: t('Sober'), sample: () => t('MR !142 merged.') },
    { id: 'warm', label: t('Warm'), sample: () => t('Your MR !142 is merged. Nice work.') },
    { id: 'playful', label: t('Playful'), sample: () => t('!142 is merged 🎉 On to the next one!') },
  ]
  const FOLLOWS: Record<string, () => string> = { agents: () => t('your agents'), mrs: () => t('your merge requests'), pipelines: () => t('your pipelines'), tickets: () => t('your tickets'), meetings: () => t('your meetings') }

  // What you choose, from what is set.
  let name = $state(lookOf(live.snapshot).name)
  let color = $state(lookOf(live.snapshot).color ?? '')
  let tone = $state<Tone>((agentsSettings().assistant?.tone as Tone) ?? 'warm')
  let address = $state<'tu' | 'vous'>(agentsSettings().assistant?.address === 'tu' ? 'tu' : 'vous')
  let morning = $state(!!(agentsSettings().assistant?.brief_morning ?? '08:45'))
  let evening = $state(!!(agentsSettings().assistant?.brief_evening ?? '18:00'))
  let saving = $state(false)

  /** It talks while it introduces itself, then at each choice. */
  let face = $state<Face>('talk')
  let quiet: ReturnType<typeof setTimeout> | undefined
  function speak() {
    face = 'talk'
    clearTimeout(quiet)
    quiet = setTimeout(() => (face = 'happy'), 1800)
  }
  onMount(() => {
    speak()
    return () => clearTimeout(quiet)
  })

  const sample = $derived(TONES.find((x) => x.id === tone)!.sample())
  const follows = $derived((cfg?.follow ?? []).map((f) => FOLLOWS[f]?.() ?? f).join(', '))

  async function done() {
    if (saving) return
    saving = true
    try {
      const a = ['agents', 'assistant']
      const edits: { path: string[]; value: unknown }[] = [
        { path: [...a, 'tone'], value: tone },
        { path: [...a, 'address'], value: address },
        { path: ['pet', 'color'], value: color },
      ]
      if (mode === 'meeting') {
        edits.push({ path: [...a, 'brief_morning'], value: morning ? cfg?.brief_morning || '08:45' : '' })
        edits.push({ path: [...a, 'brief_evening'], value: evening ? cfg?.brief_evening || '18:00' : '' })
      }
      await saveEdits(edits)
      const n = name.trim().slice(0, 20)
      if (n && n !== look.name) savePet({ ...(petStore.value ?? {}), name: n })
      if (mode === 'meeting') await invoke('assistant_met')
      speak()
    } catch (e) {
      toastError(String(e))
    } finally {
      saving = false
    }
  }
  const later = () => invoke('assistant_met').catch((e) => toastError(String(e)))
</script>

<div class="identity" class:meeting={mode === 'meeting'}>
  <div class="face" style:--body={color || undefined}>
    <Creature stage={look.stage} form={look.form} {face} color={color || undefined} label={name} />
  </div>
  <div class="talk">
    {#if mode === 'meeting'}
      <p class="bubble">{t('It’s me, {name}! Now I can talk to you.', { name: look.name })} {t('I’ll be your assistant: one thread, always the same, here and on your phone.')}</p>
      {#if follows}<p class="lead">{t('I’ll follow {what}, and tell you what deserves it. Nothing is created nor launched without your click.', { what: follows })}</p>{/if}
    {:else}
      <p class="bubble">{sample}</p>
    {/if}

    <label class="row"><span>{t('My name')}</span><input class="t" bind:value={name} maxlength="20" oninput={speak} aria-label={t('My name')} /></label>
    <div class="row">
      <span>{t('My colour')}</span>
      <span class="swatches">
        {#each COLORS as c (c)}
          <button class="sw" class:on={color === c} style:--c={c || 'var(--src-claude)'} onclick={() => ((color = c), speak())} title={c ? c : t('Prism’s')} aria-label={c ? c : t('Prism’s')}></button>
        {/each}
      </span>
    </div>
    <div class="row">
      <span>{t('My voice')}</span>
      <span class="seg">
        {#each TONES as x (x.id)}<button class:on={tone === x.id} onclick={() => ((tone = x.id), speak())} title={x.sample()}>{x.label}</button>{/each}
      </span>
    </div>
    {#if mode === 'meeting'}<p class="sample">« {sample} »</p>{/if}
    <div class="row">
      <span>{t('In French, I say')}</span>
      <span class="seg">
        <button class:on={address === 'tu'} onclick={() => ((address = 'tu'), speak())}>tu</button>
        <button class:on={address === 'vous'} onclick={() => ((address = 'vous'), speak())}>vous</button>
      </span>
    </div>
    {#if mode === 'meeting'}
      <div class="row">
        <span>{t('My briefs')}</span>
        <label class="check"><input type="checkbox" bind:checked={morning} />{t('the morning, at {time}', { time: cfg?.brief_morning || '08:45' })}</label>
        <label class="check"><input type="checkbox" bind:checked={evening} />{t('the evening, at {time}', { time: cfg?.brief_evening || '18:00' })}</label>
      </div>
    {/if}
    <div class="row end">
      {#if mode === 'meeting'}<button class="btn sm ghost" onclick={later}>{t('Later')}</button>{/if}
      <button class="btn primary" style:--btn-c="var(--info)" style:--btn-on="var(--surface)" onclick={done} disabled={saving}>{mode === 'meeting' ? t('Let’s go') : t('Save')}</button>
    </div>
    {#if mode === 'meeting'}<p class="lead small">{t('All of it changes later in Settings › Agents › Assistant.')}</p>{/if}
  </div>
</div>

<style>
  .identity { display: flex; gap: 18px; align-items: flex-start; }
  .identity.meeting { max-width: 640px; width: 100%; margin: 5vh auto 0; padding: 0 20px; box-sizing: border-box; }
  .face { width: 110px; height: 110px; flex-shrink: 0; }
  .talk { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 8px; }
  .bubble { position: relative; margin: 0 0 4px; padding: 8px 12px; border-radius: var(--r12); background: color-mix(in srgb, var(--body, var(--src-claude)) 14%, var(--surface)); font-size: var(--fs-title); }
  .lead { margin: 0; color: var(--text-muted); font-size: var(--fs-meta); }
  .lead.small { font-size: var(--fs-tag); }
  .row { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
  .row > span:first-child { min-width: 120px; color: var(--text-muted); font-size: var(--fs-meta); }
  .row.end { justify-content: flex-end; margin-top: 6px; }
  .t { padding: 3px 8px; border: 1px solid var(--border); border-radius: var(--r6); background: var(--bg); color: var(--text); font: inherit; }
  .swatches { display: flex; gap: 6px; }
  .sw { width: 20px; height: 20px; padding: 0; border: 2px solid transparent; border-radius: 50%; background: var(--c); cursor: pointer; box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.15); }
  .sw.on { border-color: var(--text); }
  .sample { margin: 0 0 0 128px; color: var(--text-muted); font-size: var(--fs-meta); font-style: italic; }
  .check { display: inline-flex; align-items: center; gap: 4px; font-size: var(--fs-meta); }
</style>
