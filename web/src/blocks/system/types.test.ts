import { describe, expect, it } from 'vitest'
import { batteryDetail, batteryTone, celsius, temps, tempTone } from './types'

describe('temperatures', () => {
  it('lists those read, in order, and none from an older Prism', () => {
    expect(temps({ temps: { cpu: 62.4, gpu: null, storage: 44, battery: 36 } })).toEqual([
      { kind: 'cpu', c: 62.4 },
      { kind: 'storage', c: 44 },
      { kind: 'battery', c: 36 },
    ])
    expect(temps({} as never)).toEqual([])
  })
  it('colours each kind against its own limits', () => {
    expect([tempTone('cpu', 62), tempTone('cpu', 88), tempTone('cpu', 97)]).toEqual(['ok', 'warn', 'ko'])
    expect([tempTone('battery', 38), tempTone('battery', 42), tempTone('battery', 46)]).toEqual(['ok', 'warn', 'ko'])
    expect(celsius(61.6)).toBe('62 °C')
  })
})

describe('battery', () => {
  const b = (charge: 'discharging' | 'charging' | 'full' | 'held', percent: number, minutes: number | null = null) => ({ percent, charge, minutes, plugged: charge !== 'discharging' })
  it('says what it does and how long', () => {
    expect(batteryDetail(b('discharging', 93, 273))).toBe('4 h 33 left')
    expect(batteryDetail(b('charging', 41, 65))).toBe('charging · 1 h 05 to full')
    expect(batteryDetail(b('charging', 41))).toBe('charging')
    expect(batteryDetail(b('discharging', 50, 52))).toBe('52 min left')
    expect([batteryDetail(b('full', 100)), batteryDetail(b('held', 80))]).toEqual(['charged', 'on power, not charging'])
  })
  it('turns orange then red only while running down', () => {
    expect([batteryTone(b('discharging', 50)), batteryTone(b('discharging', 15)), batteryTone(b('discharging', 8)), batteryTone(b('charging', 5))]).toEqual(['ok', 'warn', 'ko', 'ok'])
  })
})
