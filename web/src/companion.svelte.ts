import { petStore } from './blocks/fun/pet-store.svelte'
import { levelOf, stageOf, type Face, type Form, type Stage } from './blocks/fun/growth'
import { stateOf } from './blocks/block'
import { currentSession, proposalsOf, quietOf } from './assistant.svelte'
import type { Snapshot } from './bindings/Snapshot'

/**
 * The assistant's face: the Pet (the virtual companion), now able to talk. Its name, its stage and
 * its form stay the Pet's (they keep growing with your work); its colour is `[pet] color`. Its
 * expressions follow what the assistant does (`companionFace`), never the Pet's needs: those stay
 * in the Pet block.
 */

export interface Look {
  name: string
  stage: Stage
  form: Form | null
  /** `[pet] color`; absent: Prism's. */
  color: string | undefined
}

type PetSettings = { forms?: boolean; color?: string }

/** The Pet as the assistant wears it: its name, stage and form (the Pet's state), its colour. */
export function lookOf(s: Snapshot | null | undefined): Look {
  const p = (petStore.value ?? {}) as { name?: string; xp?: number; growth?: { form?: Form | null } }
  const cfg = stateOf<PetSettings>({ id: 'pet' }, s)
  const stage = stageOf(levelOf(Number(p.xp) || 0))
  const grown = stage === 'grown-up' || stage === 'legend'
  return {
    name: typeof p.name === 'string' && p.name.trim() ? p.name : 'Pixel',
    stage,
    form: cfg?.forms !== false && grown ? (p.growth?.form ?? null) : null,
    color: cfg?.color?.trim() || undefined,
  }
}

/** Its colour as CSS: `[pet] color`, else Prism's own. */
export const colorOf = (s: Snapshot | null | undefined) => lookOf(s).color ?? 'var(--src-claude)'

/** Its current session at a turn. */
export function working(s: Snapshot | null | undefined) {
  const cur = currentSession(s)
  return cur?.state === 'running' && (cur.status === 'running' || cur.status === 'background' || cur.status === 'waiting_tool')
}

/** What it shows for a moment: a message just arrived, a card applied, you typing. */
export const moment = $state({ talkUntil: 0, cheerUntil: 0, listenUntil: 0 })

/** A card applied: it is pleased, a moment. */
export const cheer = () => (moment.cheerUntil = Date.now() + 3500)
/** You type or dictate to it: it listens, a moment. */
export const listen = () => (moment.listenUntil = Date.now() + 1500)
/** It just said something: it talks, a moment. */
export const talk = () => (moment.talkUntil = Date.now() + 2500)

/**
 * Its face, the most telling first: asleep (« Do not disturb »), waiting for your click (a card,
 * with its « ! »), thinking (a turn at work), worried (its session failed), pleased (a card just
 * applied), talking (a message just arrived), listening (you are typing), else at rest.
 */
export function companionFace(s: Snapshot | null | undefined, m: { talkUntil: number; cheerUntil: number; listenUntil: number }, now = Date.now()): { face: Face; flag: boolean } {
  if (quietOf(s)) return { face: 'sleep', flag: false }
  if (proposalsOf(s).length) return { face: 'wow', flag: true }
  if (working(s)) return { face: 'think', flag: false }
  const cur = currentSession(s)
  if (cur?.status === 'failed' || cur?.failure) return { face: 'sad', flag: false }
  if (m.cheerUntil > now) return { face: 'party', flag: false }
  if (m.talkUntil > now) return { face: 'talk', flag: false }
  if (m.listenUntil > now) return { face: 'wow', flag: false }
  return { face: 'happy', flag: false }
}
