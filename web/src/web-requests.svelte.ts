/**
 * A page asked of an agent's Web view from elsewhere (its Chat: an artifact it published): the
 * Web view, open or opened then, goes to it. By agent, numbered so the same page can be asked again.
 */
const asked = $state<Record<string, { address: string; n: number }>>({})
let next = 0

export function askWeb(id: string, address: string) {
  asked[id] = { address, n: ++next }
}
export const webAskedOf = (id: string) => asked[id] ?? null
