/** The folder each agent's side panel stays on, by agent (`places.ts`); none: it follows the agent. */
import { pref, setPref } from './layout.svelte'

const KEY = 'agents.side.place'
const pins = $state<Record<string, string>>(pref<Record<string, string>>(KEY, {}))

export const pinnedPlace = (id: string): string | null => pins[id] ?? null
export function pinPlace(id: string, path: string | null) {
  if (path === null) delete pins[id]
  else pins[id] = path
  setPref(KEY, $state.snapshot(pins))
}
