import { afterEach, describe, expect, it } from 'vitest'
import { unblockedTo } from './tickets'
import { live } from './live.svelte'
import type { Snapshot, StatusOption, Ticket } from './types'

const ticket = (status: string): Ticket => ({
  id: 'ABC-1', task_id: 't1', parent: null, priority: null, task_type: null, task_type_icon: null, list: null, repo: null, description: null,
  time_estimate: null, name: 'Ticket', status, closed: false, assignees: [], url: '', created_at: null, updated_at: null, fields: [], waiting_on: [], blocking: [],
}) as Ticket

const lanes = ['ready', 'To Do', 'in progress', 'complete'].map((status): StatusOption => ({ status, color: null, closed: false }))

/** The rule itself is the core's (`alerts::unblocked`, tested in Rust): here, what the window offers of it. */
describe('unblockedTo', () => {
  afterEach(() => {
    live.snapshot = null
  })
  const said = (unblocked?: Record<string, string>) => {
    live.snapshot = { unblocked } as unknown as Snapshot
  }

  it('offers the status the core says, in its list’s spelling', () => {
    said({ t1: 'To Do' })
    expect(unblockedTo(ticket('ready'), lanes)).toBe('To Do')
  })

  it('finds it in a list that spells it otherwise, and says it as that list does', () => {
    said({ t1: 'to do' })
    expect(unblockedTo(ticket('ready'), lanes)).toBe('To Do')
    expect(unblockedTo(ticket('TO DO'), lanes)).toBeNull()
  })

  it('says nothing of a ticket the core does not name, nor one already there', () => {
    said({ t2: 'To Do' })
    expect(unblockedTo(ticket('ready'), lanes)).toBeNull()
    said({ t1: 'To Do' })
    expect(unblockedTo(ticket('To Do'), lanes)).toBeNull()
  })

  it('needs the status where it is offered, and a snapshot of an older Prism lacks the key', () => {
    said({ t1: 'To Do' })
    expect(unblockedTo(ticket('ready'), lanes.filter((s) => s.status !== 'To Do'))).toBeNull()
    expect(unblockedTo(ticket('ready'), [])).toBeNull()
    said(undefined)
    expect(unblockedTo(ticket('ready'), lanes)).toBeNull()
  })
})
