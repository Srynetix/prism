import { t, tn } from './i18n.svelte'
import { locale } from './locale'
import type { StandingTrigger } from './bindings/StandingTrigger'
import type { StandingAction } from './bindings/StandingAction'
import type { StandingEnd } from './bindings/StandingEnd'

/**
 * A standing order of the assistant, in words: what sets it off (read by Prism on the snapshot),
 * what it does alone (only what can be undone), when it ends.
 */

const DAYS = () => [t('Mon'), t('Tue'), t('Wed'), t('Thu'), t('Fri'), t('Sat'), t('Sun')]

export function triggerText(tr: StandingTrigger): string {
  switch (tr.kind) {
    case 'mr_merged':
      return t('MR !{iid} merged', { iid: tr.iid }) + (tr.repo ? ` · ${tr.repo}` : '')
    case 'pipeline_failed': {
      const on = tr.iid != null ? t('MR !{iid}', { iid: tr.iid }) : (tr.branch ?? '')
      const what = t('a pipeline of {on} fails', { on }) + (tr.repo ? ` · ${tr.repo}` : '')
      return tr.jobs.length ? `${what} (${tr.jobs.join(', ')})` : what
    }
    case 'agent_done':
      return t('agent {id} done', { id: tr.agent })
    case 'schedule':
      return tr.days.length ? t('{days} at {time}', { days: tr.days.map((d) => DAYS()[d - 1] ?? d).join(', '), time: tr.time }) : t('every day at {time}', { time: tr.time })
  }
}

export function actionText(a: StandingAction): string {
  switch (a.kind) {
    case 'tell':
      return t('tell you: {text}', { text: a.text })
    case 'retry_pipeline':
      return t('retry the pipeline')
    case 'launch':
      return t('launch « {title} » in a new worktree of {repo}', { title: a.launch.title, repo: a.launch.worktree?.repo ?? '' })
    case 'ask':
      return t('wake its thread: {text}', { text: a.text })
  }
}

/** Its end; `once`, Prism's word (a merge, an agent done: `StandingSpec.once`). */
export function endText(e: StandingEnd, once: boolean): string {
  const parts: string[] = []
  if (once) parts.push(t('once'))
  else if (e.times != null) parts.push(tn(e.times, '{n} time at most', '{n} times at most'))
  if (e.until) parts.push(t('until {date}', { date: new Date(e.until).toLocaleDateString(locale(), { day: 'numeric', month: 'short' }) }))
  return parts.length ? parts.join(', ') : t('until you delete it')
}
