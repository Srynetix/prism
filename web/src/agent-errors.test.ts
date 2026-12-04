import { describe, expect, it } from 'vitest'
import { errorInfo } from './agent-errors'

describe('errorInfo', () => {
  it('reads the category the core sorted the error into, none or one not known as an unknown error', () => {
    expect(errorInfo('passing').action).toBe('resume')
    expect(errorInfo('limit').action).toBe('resume-at')
    expect(errorInfo('refused').action).toBe('compact')
    expect(errorInfo('account').action).toBe('account')
    expect(errorInfo('unknown').short).toBe('API error')
    expect(errorInfo(undefined).short).toBe('API error')
    expect(errorInfo('teapot' as never).short).toBe('API error')
  })
})
