import { describe, expect, it } from 'vitest'
import { agentOf, at, elsewhere, folderRef, otherPlaces, pathIn, placeName, placeOf, placesHere, shownPlace } from './places'
import { composePrompt } from './agent-review.svelte'
import type { AgentPlace } from './bindings/AgentPlace'
import type { Agent, Snapshot } from './types'

const place = (path: string, over: Partial<AgentPlace> = {}): AgentPlace => ({ path, repo: path.split('/').pop()!, branch: 'main', active: false, known: true, ...over })

describe('folder refs', () => {
  it('names an agent’s folder, its own by its id alone', () => {
    expect(folderRef('a1', null)).toBe('a1')
    const ref = folderRef('a1', '/w/me@work/next')
    expect([agentOf(ref), placeOf(ref)]).toEqual(['a1', '/w/me@work/next'])
    expect(at(ref)).toEqual({ id: 'a1', place: '/w/me@work/next' })
    expect(at('a1')).toEqual({ id: 'a1' })
    expect([pathIn('a1', 'src/a.ts'), pathIn(ref, 'src/a.ts')]).toEqual(['src/a.ts', '/w/me@work/next/src/a.ts'])
  })
})

describe('the folder shown', () => {
  const own = place('/w/own')
  it('follows the agent, unless one is pinned', () => {
    expect(shownPlace([], null)).toBeNull()
    expect(shownPlace([{ ...own, active: true }, place('/w/b')], null)).toBeNull()
    const moved = [own, place('/w/b', { active: true }), place('/w/c')]
    expect(shownPlace(moved, null)).toBe('/w/b')
    expect(shownPlace(moved, '/w/c')).toBe('/w/c')
    expect(shownPlace(moved, '/w/own')).toBeNull()
    expect(shownPlace(moved, '/w/gone')).toBe('/w/b')
  })
  it('stays on its own folder when Prism does not know the other', () => {
    const places = [own, place('/w/b', { active: true, known: false })]
    expect(shownPlace(places, null)).toBeNull()
    expect(shownPlace(places, '/w/b')).toBeNull()
    expect(elsewhere({ places } as Agent)?.path).toBe('/w/b')
    expect(elsewhere({} as Agent)).toBeNull()
  })
})

describe('the other folders Prism follows', () => {
  const snap = {
    repos: [{ name: 'app', path: '/w/app' }, { name: 'next', path: '/w/next' }],
    worktrees: [
      { path: '/w/app', repo: 'app', branch: 'main', prunable: false },
      { path: '/w/app.worktrees/x', repo: 'app', branch: 'feat/x', prunable: false },
      { path: '/w/next.worktrees/y', repo: 'next', branch: 'feat/y', prunable: false },
      { path: '/w/next.worktrees/gone', repo: 'next', branch: 'old', prunable: true },
    ],
  } as unknown as Snapshot
  const agent = { cwd: '/w/next', worktree: null, branch: 'main' } as unknown as Agent
  it('offers them all, its repositories first, each once', () => {
    const own = placesHere(agent, snap)
    expect(own.map((p) => [p.path, p.repo, p.active])).toEqual([['/w/next', 'next', true]])
    const others = otherPlaces(own, snap)
    expect(others.map(placeName)).toEqual(['next · feat/y', 'app · main', 'app · feat/x'])
    expect(shownPlace(own, '/w/app', others)).toBe('/w/app')
    expect(shownPlace(own, '/w/app')).toBeNull()
  })
})

describe('review notes of another folder', () => {
  it('tells the agent which folder', () => {
    const note = { id: 'n', path: 'a.ts', side: 'new' as const, from: 2, to: 2, quote: ['x'], body: 'Why?', status: 'draft' as const, head: '' }
    expect(composePrompt([note], ['a.ts'])).toContain('Review of your changes (1 note).')
    const there = composePrompt([note], ['a.ts'], '/w/next')
    expect(there).toContain('Review of your changes in /w/next (1 note).')
    expect(there).toContain('1. a.ts, line 2:')
  })
})
