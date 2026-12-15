import { describe, expect, it } from 'vitest'
import { isArchived, setArchived, GONE_MS } from './agent-archive.svelte'
import { favoritesGone, isFavorite, setFavorite } from './agent-favorites.svelte'

const agent = (id: string, last_activity = '2026-12-15T10:00:00Z') => ({ id, status: 'running' as const, last_activity })

describe('favorite sessions', () => {
  it('are added and removed', () => {
    setFavorite(agent('f1'), true)
    expect(isFavorite(agent('f1'))).toBe(true)
    setFavorite(agent('f1'), false)
    expect(isFavorite(agent('f1'))).toBe(false)
  })
  it('come out of the archive when made favorites', () => {
    setArchived(agent('f2'), true)
    expect(isArchived(agent('f2'))).toBe(true)
    setFavorite(agent('f2'), true)
    expect(isArchived(agent('f2'))).toBe(false)
    expect(isFavorite(agent('f2'))).toBe(true)
  })
  it('stop being favorites once archived', () => {
    setFavorite(agent('f3'), true)
    setArchived(agent('f3'), true)
    expect(isFavorite(agent('f3'))).toBe(false)
    expect(isArchived(agent('f3'))).toBe(true)
  })
})

describe('favorite sessions gone', () => {
  const snap = (answered: string[], errors: Record<string, string> = {}) => ({ agents: [agent('here')], sessions: [], answered, errors }) as never
  it('are forgotten once gone from both lists for a while, the others kept', () => {
    expect(favoritesGone(snap(['sessions']), ['gone', 'here'], 0)).toEqual([])
    expect(favoritesGone(snap(['sessions']), ['gone', 'here'], GONE_MS)).toEqual(['gone'])
  })
  it('are kept while the sessions are not read', () => {
    expect(favoritesGone(snap(['sessions']), ['g2'], 0)).toEqual([])
    expect(favoritesGone(snap([]), ['g2'], GONE_MS)).toEqual([])
    expect(favoritesGone(snap(['sessions'], { sessions: 'boom' }), ['g2'], GONE_MS)).toEqual([])
    expect(favoritesGone(snap(['sessions']), ['g2'], GONE_MS + 1)).toEqual([])
  })
})
