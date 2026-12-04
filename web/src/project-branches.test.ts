import { describe, expect, it, vi } from 'vitest'

vi.mock('./bridge', () => ({ invoke: vi.fn(() => Promise.resolve([])), isDesktop: () => true }))

const { invoke } = await import('./bridge')
const mocked = vi.mocked(invoke)
const { prepareTidy, runTidy, tidy, togglePicked, closeTidy, ensureBranches, ensureEvery, FRESH_MS } = await import('./project-branches.svelte')

const branch = (name: string, over: Record<string, unknown> = {}) => ({ name, head: 'abc', last_commit: null, author: 'me', subject: 's', upstream: null, upstream_gone: false, to_push: 0, to_pull: 0, ahead: 1, behind: 0, worktree: null, current: false, locked: null, keep: null, done: [] as string[], safe: false, ...over })

describe('project branches', () => {
  it('a tidy picks those the computer says are safe, then deletes those still picked', async () => {
    mocked.mockResolvedValueOnce([branch('merged', { done: ['MR merged'], safe: true }), branch('wip'), branch('gone', { done: ['gone from origin'], safe: true })])
    await prepareTidy('app')
    expect(mocked).toHaveBeenLastCalledWith('project_tidy_prepare', { repo: 'app' })
    expect(tidy.picked).toEqual(['merged', 'gone'])
    togglePicked('gone')
    mocked.mockResolvedValueOnce({ deleted: ['merged'], kept: [] })
    await runTidy()
    expect(mocked).toHaveBeenCalledWith('project_tidy', { repo: 'app', branches: ['merged'] })
    expect(tidy.report).toEqual({ deleted: ['merged'], kept: [] })
    closeTidy()
    expect(tidy.repo).toBe(null)
  })

  it('a list read less than a minute ago is shown as it is, an older one read again', async () => {
    vi.useFakeTimers()
    try {
      mocked.mockClear()
      mocked.mockResolvedValue([branch('a')])
      await ensureBranches('cached')
      await ensureBranches('cached')
      expect(mocked.mock.calls.filter(([cmd]) => cmd === 'project_branches')).toHaveLength(1)
      vi.advanceTimersByTime(FRESH_MS + 1)
      await ensureBranches('cached')
      expect(mocked.mock.calls.filter(([cmd]) => cmd === 'project_branches')).toHaveLength(2)
    } finally {
      vi.useRealTimers()
      mocked.mockReset()
      mocked.mockImplementation(() => Promise.resolve([]))
    }
  })

  it('every project is read, a few at a time', async () => {
    let running = 0
    let most = 0
    mocked.mockClear()
    mocked.mockImplementation(async () => {
      most = Math.max(most, ++running)
      await new Promise((r) => setTimeout(r, 5))
      running--
      return []
    })
    try {
      await ensureEvery(['p1', 'p2', 'p3', 'p4', 'p5'], 2)
      expect(mocked.mock.calls.map(([, args]) => (args as { repo: string }).repo).sort()).toEqual(['p1', 'p2', 'p3', 'p4', 'p5'])
      expect(most).toBe(2)
    } finally {
      mocked.mockImplementation(() => Promise.resolve([]))
    }
  })
})
