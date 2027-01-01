import { describe, expect, it } from 'vitest'
import { fullness, idleMinutes } from './compaction'
import type { Agent, Compaction, ContextUse } from './types'

const compaction: Compaction = { at: 367_000, window: 400_000, by: 'auto', idle_from: 200_000, idle_at: '2027-01-01T10:54:00Z' }
const context = (used: number, c?: Compaction): ContextUse => ({ used, size: 1_000_000, ...(c && { compaction: c }) })

describe('fullness', () => {
  it('measures against the compaction, not the window', () => {
    expect(fullness(context(320_000, compaction))).toEqual({ share: 0.32, mark: 0.367, left: 47_000, at: 367_000, level: 'ko' })
    expect(fullness(context(260_000, compaction)).level).toBe('warn')
    expect(fullness(context(400_000, compaction)).left).toBe(0)
  })
  it('falls back on the window when it is off or unknown', () => {
    const plain = { share: 0.32, mark: null, left: 680_000, at: null, level: 'ok' }
    expect(fullness(context(320_000))).toEqual(plain)
    expect(fullness(context(320_000, { ...compaction, at: null, idle_from: null, idle_at: null }))).toEqual(plain)
    expect(fullness({ used: 5000, size: null })).toEqual({ share: 0, mark: null, left: 0, at: null, level: 'ok' })
  })
})

describe('idleMinutes', () => {
  const agent = (over: Partial<Agent> = {}) => ({ context: context(250_000, compaction), state: 'running', status: 'idle', ...over }) as Agent
  const at = (t: string) => Date.parse(`2027-01-01T${t}Z`)
  it('counts down while it is at its prompt', () => {
    expect(idleMinutes(agent(), at('10:42:30'))).toBe(12)
    expect(idleMinutes(agent(), at('10:55:00'))).toBe(1)
    expect(idleMinutes(agent(), at('11:30:00'))).toBeNull()
  })
  it('says nothing while it works, waits on a permission or is over', () => {
    expect(idleMinutes(agent({ status: 'running' }), at('10:42:30'))).toBeNull()
    expect(idleMinutes(agent({ status: 'waiting_tool' }), at('10:42:30'))).toBeNull()
    expect(idleMinutes(agent({ state: 'exited' }), at('10:42:30'))).toBeNull()
    expect(idleMinutes(agent({ context: context(250_000) }), at('10:42:30'))).toBeNull()
  })
})
