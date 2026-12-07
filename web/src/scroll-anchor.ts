/**
 * Scroll anchoring, done by hand. The engine's (`overflow-anchor`) is missing (older WebKit) or
 * wrong over sticky headers (WebKit's, see `holdScroll`): without it, a block above the visible area that changes height (a file of a diff drawn as it nears, highlighted, an image
 * loaded, a thread opened) moves everything under it, and the view seems to scroll by itself.
 * Each block's height is known (a `ResizeObserver`); noted at each scroll, the first one visible
 * (the anchor), and the line of it at the top. A block above it that changes height: the scroll
 * moves as much. The anchor itself: as much as its line moved within it (a change above that line,
 * out of sight). One under it: nothing moves. What Chrome's `overflow-anchor` does.
 * By heights and not by the anchor's position on screen: a block may be drawn before the scroll is
 * noted (a note reads the layout as it is then), its change would be missed.
 */

/** What scrolls: its offset only, so that it can be faked. */
export interface Scroller {
  scrollTop: number
}

export interface AnchorHooks<E> {
  /** The block at the top of the visible area. */
  find: () => E | null
  /** `a` comes before `b` in the page, and is not it. */
  above: (a: E, b: E) => boolean
  /** Still in the page (a block removed is no anchor). */
  alive?: (el: E) => boolean
  /**
   * In the anchor, the line at the top: a function giving where it is within the anchor (from its
   * top), `NaN` once it is gone; none if the anchor has no lines.
   */
  line?: (anchor: E) => (() => number) | null
}

export class ScrollAnchor<E> {
  /** The block at the top when last noted, its line, and where that line was within it. */
  private anchor: E | null = null
  private line: (() => number) | null = null
  private lineAt = NaN
  /** Each block's last height. */
  private heights = new Map<E, number>()

  constructor(
    private scroller: Scroller,
    private hooks: AnchorHooks<E>,
  ) {}

  /** Notes the block at the top, and its line. */
  note() {
    this.anchor = this.hooks.find()
    this.line = this.anchor && this.hooks.line ? this.hooks.line(this.anchor) : null
    this.lineAt = this.line ? this.line() : NaN
  }

  /** Blocks resized (their new heights): those above the anchor scroll as much. Returns by how much. */
  hold(sizes: readonly { el: E; height: number }[]): number {
    const alive = this.hooks.alive ?? (() => true)
    if (this.anchor && !alive(this.anchor)) this.note()
    const anchor = this.anchor ?? this.hooks.find()
    let moved = 0
    for (const { el, height } of sizes) {
      const was = this.heights.get(el)
      this.heights.set(el, height)
      if (was === undefined || !anchor) continue
      if (el === anchor) {
        // Its line moved within it: something above that line, out of sight, changed.
        const now = this.line ? this.line() : NaN
        if (Number.isFinite(now) && Number.isFinite(this.lineAt)) moved += now - this.lineAt
      } else if (this.hooks.above(el, anchor)) moved += height - was
    }
    if (Math.abs(moved) >= 0.5) this.scroller.scrollTop += moved
    else moved = 0
    this.note()
    return moved
  }

  /** A block gone: its height forgotten, and it is no anchor any more. */
  forget(el: E) {
    this.heights.delete(el)
    if (this.anchor === el) {
      this.anchor = null
      this.line = null
    }
  }
}

/**
 * The first of `items` (in order down the page) whose bottom is past `edge`: by halves. A live
 * list (a table's `rows`) as well: read where it is, never copied.
 */
export function firstBelow<T>(items: ArrayLike<T>, bottomOf: (t: T) => number, edge: number): T | null {
  let lo = 0
  let hi = items.length
  while (lo < hi) {
    const mid = (lo + hi) >> 1
    if (bottomOf(items[mid]) > edge) hi = mid
    else lo = mid + 1
  }
  return items[lo] ?? null
}

/**
 * What `find` finds from a key (a file's table body from its section), kept: found again only once
 * `valid` says it no longer holds (gone from the page) or it was dropped (the file resized).
 */
export function keptBy<K extends object, V>(find: (key: K) => V | null, valid: (value: V) => boolean) {
  const kept = new WeakMap<K, V>()
  return {
    get(key: K): V | null {
      const was = kept.get(key)
      if (was !== undefined && valid(was)) return was
      const now = find(key)
      if (now === null) kept.delete(key)
      else kept.set(key, now)
      return now
    },
    drop: (key: K) => kept.delete(key),
  }
}

/**
 * `f`, run at most once per frame however often it is asked (`frame`: the next animation frame),
 * or at once (`now`); `cancel` drops the one asked.
 */
export function perFrame(f: () => void, frame: (run: () => void) => number = requestAnimationFrame, drop: (id: number) => void = cancelAnimationFrame) {
  let asked = 0
  const run = () => {
    asked = 0
    f()
  }
  return {
    ask() {
      if (!asked) asked = frame(run)
    },
    now() {
      this.cancel()
      f()
    },
    cancel() {
      if (asked) drop(asked)
      asked = 0
    },
  }
}

/**
 * Holds `area`'s scroll (a scrolling element, or the page's) over the blocks observed: notes at
 * each scroll, holds at each change of their size. Always by hand, the engine's own anchoring
 * (`overflow-anchor`) turned off in the area: WebKit has one now, but over sticky headers (a diff's
 * file headers) it picks one stuck at the top as its anchor, and any layout below moves the scroll
 * by that header's offset: a scroll up pulled back down at each file drawn.
 * A scroll is noted once per frame, before the frame's layout and its observer (scroll events,
 * then animation frames, then resize observers): one note for the many scroll events of a frame.
 * `above`, when the blocks' order is known (an index), spares a walk of the page for each one.
 */
export function holdScroll(area: HTMLElement, hooks: Omit<AnchorHooks<HTMLElement>, 'above' | 'alive'> & Partial<Pick<AnchorHooks<HTMLElement>, 'above'>>, onresize?: (entries: ResizeObserverEntry[]) => void) {
  const page = area === document.scrollingElement
  const anchor = new ScrollAnchor<HTMLElement>(area, {
    above: (a, b) => a.isConnected && b.isConnected && !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) && !a.contains(b),
    ...hooks,
    alive: (el) => el.isConnected,
  })
  const target: EventTarget = page ? window : area
  const noting = perFrame(() => anchor.note())
  const onscroll = () => noting.ask()
  target.addEventListener('scroll', onscroll, { passive: true })
  const anchoring = area.style.overflowAnchor
  area.style.overflowAnchor = 'none'
  const sizes = new ResizeObserver((entries) => {
    onresize?.(entries)
    anchor.hold(entries.map((e) => ({ el: e.target as HTMLElement, height: e.borderBoxSize?.[0]?.blockSize ?? e.contentRect.height })))
  })
  anchor.note()
  return {
    observe: (el: HTMLElement) => sizes.observe(el),
    unobserve: (el: HTMLElement) => {
      sizes.unobserve(el)
      anchor.forget(el)
    },
    note: () => noting.now(),
    destroy() {
      noting.cancel()
      sizes.disconnect()
      target.removeEventListener('scroll', onscroll)
      area.style.overflowAnchor = anchoring
    },
  }
}
