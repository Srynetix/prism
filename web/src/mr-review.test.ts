import { describe, expect, it, vi } from 'vitest'

vi.mock('./bridge', () => ({ invoke: vi.fn(), hasCore: () => true, isDesktop: () => false }))

const { loadDetail, refreshMr, review } = await import('./mr-review.svelte')
const { invoke } = await import('./bridge')
const mocked = vi.mocked(invoke)

/** A reply the test sends when it wants: what `invoke` answers with. */
function deferred<T>() {
  let resolve!: (v: T) => void
  const promise = new Promise<T>((r) => (resolve = r))
  return { promise, resolve }
}

describe('MR review reads', () => {
  it('reads again after a read under way when forced, and the second one wins', async () => {
    const mr = { iid: 1, repo: null }
    const first = deferred<unknown>()
    const second = deferred<unknown>()
    mocked.mockReset()
    mocked.mockReturnValueOnce(first.promise as never).mockReturnValueOnce(second.promise as never)
    const opening = loadDetail(mr, 't1')
    // Refresh while the drawer's first read is under way: not dropped, queued after it.
    const forced = loadDetail(mr, 't2', true)
    first.resolve({ title: 'old' })
    await opening
    second.resolve({ title: 'new' })
    await forced
    expect(mocked).toHaveBeenCalledTimes(2)
    expect(review.detail['!1']?.data).toEqual({ title: 'new' })
    expect(review.detail['!1']?.at).toBe('t2')
  })

  it('refreshes the forge first, then reads the MR as the snapshot has it, and throws a failed read', async () => {
    const mr = { iid: 2, repo: null }
    const calls: string[] = []
    mocked.mockReset()
    mocked.mockImplementation(((command: string) => {
      calls.push(command)
      return command === 'mr_detail' ? Promise.reject(new Error('offline')) : Promise.resolve(true)
    }) as never)
    await expect(refreshMr(mr, () => ({ at: 't9', head: 'abc' }))).rejects.toThrow('offline')
    expect(calls).toEqual(['refresh_forge', 'mr_detail'])
    expect(review.detail['!2']?.at).toBe('t9')
  })
})
