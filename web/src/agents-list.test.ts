import { describe, expect, it } from 'vitest'
import { agentEntry, FAVORITES, groupEntries, groupLabel, shortOf, taskOf } from './agents-list'
import type { Agent } from './types'

const agent = (id: string, status: Agent['status'], extra: Partial<Agent> = {}) =>
  agentEntry({ id, status, title: id, last_activity: `2026-10-19T10:0${id.length}:00Z`, created_at: null, cwd: '/x', tags: [], ...extra } as unknown as Agent)

describe('groupEntries', () => {
  const list = [agent('a', 'running'), agent('bb', 'needs_you', { category: 'Review', tags: ['api'] }), agent('ccc', 'completed', { category: 'Gone', tags: ['api', 'ui'] })]
  const base = { sortBy: 'activity' as const, categories: ['Review'], tags: ['api', 'ui'] }

  it('puts what waits for me first, by status', () => {
    expect(groupEntries(list, { ...base, groupBy: 'status' }).map((g) => [g.name, g.items.map((e) => e.id)])).toEqual([
      ['Waiting for you', ['bb']],
      ['Running', ['a']],
      ['Finished', ['ccc']],
    ])
  })

  it('keeps a kind no longer configured, after the configured ones', () => {
    expect(groupEntries(list, { ...base, groupBy: 'category' }).map((g) => g.name)).toEqual(['Review', 'Gone', 'No kind'])
  })

  it('shows an agent in each of its tags', () => {
    expect(groupEntries(list, { ...base, groupBy: 'tag' }).map((g) => [g.name, g.items.map((e) => e.id)])).toEqual([
      ['#api', ['bb', 'ccc']],
      ['#ui', ['ccc']],
      ['No tag', ['a']],
    ])
  })

  it('groups by repository, the configured ones first, then those outside them', () => {
    const repoOf = (e: { id: string }) => ({ a: 'infra', bb: 'app' })[e.id] ?? null
    expect(groupEntries(list, { ...base, groupBy: 'repo', repos: ['app', 'docs'], repoOf }).map((g) => [g.name, g.items.map((e) => e.id)])).toEqual([
      ['app', ['bb']],
      ['infra', ['a']],
      ['Outside a project', ['ccc']],
    ])
  })

  it('puts the favorites in a group of their own at the head, whatever the grouping and their state', () => {
    const favorite = (e: { id: string }) => e.id === 'a' || e.id === 'ccc'
    expect(groupEntries(list, { ...base, groupBy: 'status', favorite }).map((g) => [g.name, g.items.map((e) => e.id)])).toEqual([
      [FAVORITES, ['a', 'ccc']],
      ['Waiting for you', ['bb']],
    ])
    expect(groupEntries(list, { ...base, groupBy: 'tag', favorite }).map((g) => [g.name, g.items.map((e) => e.id)])).toEqual([
      [FAVORITES, ['a', 'ccc']],
      ['#api', ['bb']],
    ])
  })
  it('puts what waits for me first among the favorites, and has no group without any', () => {
    expect(groupEntries(list, { ...base, groupBy: 'category', favorite: () => true })[0].items.map((e) => e.id)).toEqual(['bb', 'a', 'ccc'])
    expect(groupEntries(list, { ...base, groupBy: 'status', favorite: () => false }).map((g) => g.name)).not.toContain(FAVORITES)
  })
  it('keys the favorites so that a group named Favorites stays another one', () => {
    const repoOf = (e: { id: string }) => ({ bb: 'Favorites' })[e.id] ?? null
    const names = groupEntries(list, { ...base, groupBy: 'repo', repos: ['Favorites'], repoOf, favorite: (e) => e.id === 'a' }).map((g) => g.name)
    expect(new Set(names).size).toBe(names.length)
    expect(groupLabel(FAVORITES)).toBe('Favorites')
  })
})

describe('an entry in the rail', () => {
  it('reads its task and its number', () => {
    const e = agent('x', 'running', { title: 'Review !1621', ticket: null })
    expect([taskOf(e), shortOf(e)]).toEqual(['review', '!1621'])
  })
})
