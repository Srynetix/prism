import { describe, expect, it } from 'vitest'
import { celsius, temps, tempTone } from './types'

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
