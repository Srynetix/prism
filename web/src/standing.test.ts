import { describe, expect, it } from 'vitest'
import { actionText, endText, triggerText } from './standing'

describe('a standing order, in words', () => {
  it('says what sets it off, what it does and when it ends', () => {
    expect(triggerText({ kind: 'mr_merged', iid: 12, repo: 'shop' })).toBe('MR !12 merged · shop')
    expect(triggerText({ kind: 'pipeline_failed', iid: 142, jobs: ['unit'] })).toBe('a pipeline of MR !142 fails (unit)')
    expect(triggerText({ kind: 'schedule', time: '09:00', days: [1] })).toBe('Mon at 09:00')
    expect(triggerText({ kind: 'schedule', time: '09:00', days: [] })).toBe('every day at 09:00')
    expect(actionText({ kind: 'retry_pipeline' })).toBe('retry the pipeline')
    expect(endText({ times: 3 }, { kind: 'pipeline_failed', branch: 'main', jobs: [] })).toBe('3 times at most')
    expect(endText({ times: 3 }, { kind: 'mr_merged', iid: 1 })).toBe('once')
    expect(endText({}, { kind: 'schedule', time: '09:00', days: [] })).toBe('until you delete it')
  })
})
