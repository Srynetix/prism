import { describe, expect, it, vi } from 'vitest'

const petStore = vi.hoisted(() => ({ value: null as Record<string, unknown> | null }))
vi.mock('./blocks/fun/pet-store.svelte', () => ({ petStore }))

import type { Agent, Snapshot } from './types'

// The modules follow the page's address (filter.svelte.ts): none under Node.
const page = globalThis as { location?: unknown; addEventListener?: unknown }
page.location ??= { hash: '' }
page.addEventListener ??= () => {}
const { companionFace, lookOf } = await import('./companion.svelte')

const thread = { sessions: [{ agent: 's1', started_at: '2026-12-12T09:00:00Z', reason: 'first' }], sides: [] }
const of = (status: string, o: Record<string, unknown> = {}, a: Partial<Agent> = {}) =>
  ({ agents: [{ id: 's1', title: 'Main thread', state: 'running', status, created_at: '2026-12-12T09:00:00Z', launch: { assistant: true }, ...a }], assistant: { proposals: [], thread, ...o } }) as unknown as Snapshot
const none = { talkUntil: 0, cheerUntil: 0, listenUntil: 0 }
const NOW = 1_000_000

describe('the companion, the assistant’s face', () => {
  it('shows the most telling first: asleep, a card, thinking, worried, pleased, talking, listening', () => {
    expect(companionFace(null, none, NOW)).toEqual({ face: 'happy', flag: false })
    expect(companionFace(of('idle', { quiet: { until: null } }), none, NOW).face).toBe('sleep')
    expect(companionFace(of('running', { proposals: [{ id: 1 }] }), none, NOW)).toEqual({ face: 'wow', flag: true })
    expect(companionFace(of('running'), none, NOW).face).toBe('think')
    expect(companionFace(of('failed'), none, NOW).face).toBe('sad')
    expect(companionFace(of('idle'), { ...none, cheerUntil: NOW + 1, talkUntil: NOW + 1 }, NOW).face).toBe('party')
    expect(companionFace(of('idle'), { ...none, talkUntil: NOW + 1, listenUntil: NOW + 1 }, NOW).face).toBe('talk')
    expect(companionFace(of('idle'), { ...none, listenUntil: NOW + 1 }, NOW).face).toBe('wow')
    expect(companionFace(of('idle'), { ...none, talkUntil: NOW - 1 }, NOW).face).toBe('happy')
  })

  it('wears the Pet’s name, stage, form and colour', () => {
    petStore.value = null
    expect(lookOf(null)).toEqual({ name: 'Pixel', stage: 'baby', form: null, color: undefined })
    petStore.value = { name: 'Bip', xp: 1000, growth: { form: 'reviewer' } }
    const s = { blocks: { pet: { forms: true, color: '#3b82f6' } } } as unknown as Snapshot
    expect(lookOf(s)).toEqual({ name: 'Bip', stage: 'legend', form: 'reviewer', color: '#3b82f6' })
    // Not grown up, or forms off: no form.
    petStore.value = { name: 'Bip', xp: 50, growth: { form: 'reviewer' } }
    expect(lookOf(s).form).toBeNull()
    petStore.value = { name: 'Bip', xp: 1000, growth: { form: 'reviewer' } }
    expect(lookOf({ blocks: { pet: { forms: false } } } as unknown as Snapshot).form).toBeNull()
    petStore.value = null
  })
})
