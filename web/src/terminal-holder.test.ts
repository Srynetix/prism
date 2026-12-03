import { describe, expect, it, vi } from 'vitest'

const invoke = vi.fn().mockResolvedValue(undefined)
vi.mock(import('./bridge'), async (original) => ({
  ...(await original()),
  invoke: ((...a: unknown[]) => invoke(...a)) as never,
  Channel: class {
    onmessage: (m: unknown) => void = () => {}
  } as never,
}))

const { attachAgent, detachAgent } = await import('./agents.svelte')
const detached = () => invoke.mock.calls.filter((c) => c[0] === 'agent_detach').map((c) => (c[1] as { id: string }).id)

describe("a terminal's detach", () => {
  it('cuts its own attachment only, not that of a terminal of the same key attached since', async () => {
    const [old, shown] = [{}, {}]
    await attachAgent('shell:a1:1', 80, 24, () => {}, () => {}, old)
    // Shell 1 shown again while the old terminal's attach was in flight: its late detach is dropped.
    await attachAgent('shell:a1:1', 80, 24, () => {}, () => {}, shown)
    detachAgent('shell:a1:1', old)
    expect(detached()).toEqual([])
    detachAgent('shell:a1:1', shown)
    expect(detached()).toEqual(['shell:a1:1'])
    // Once detached, a second detach sends nothing.
    detachAgent('shell:a1:1', shown)
    expect(detached()).toEqual(['shell:a1:1'])
  })
})
