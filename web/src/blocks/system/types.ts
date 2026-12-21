import { t } from '../../i18n.svelte'
import type { Pressure } from '../../bindings/Pressure'
import type { SystemState } from '../../bindings/SystemState'
import type { DiskLimits } from '../../bindings/DiskLimits'
import type { SystemTemps } from '../../bindings/SystemTemps'

/** The System block's state: Rust's types (`crates/blocks/src/system`), generated in `bindings/`. */
export type { Pressure, SystemState, DiskLimits }

/** CPU at 90 % or more this long, in seconds, is an alert; more than this % of handshakes lost, too. */
export const HOT_SECONDS = 5 * 60
export const LOSS = 5
/** A temperature in the red this long, in seconds, is an alert (`[system] temp_alerts`). */
export const HEAT_SECONDS = 2 * 60

export type Tone = 'ok' | 'warn' | 'ko'

/** Prism's defaults, for a state published before the limits were. */
const DISK_LIMITS: DiskLimits = { disk_warn_gb: 25, disk_warn_percent: 10, disk_alert_gb: 10, disk_alert_percent: 5 }

type Disk = SystemState['disks'][number]
/** A disk's free space: red under `[system] disk_alert_percent` or `disk_alert_gb` (5 %, 10 GB), orange under `disk_warn_…` (10 %, 25 GB). */
export function diskTone(d: Disk, limits: DiskLimits = DISK_LIMITS): Tone {
  const pct = d.total ? (d.available / d.total) * 100 : 100
  const under = (gb: number, percent: number) => (percent > 0 && pct < percent) || (gb > 0 && d.available < gb * 2 ** 30)
  if (under(limits.disk_alert_gb, limits.disk_alert_percent)) return 'ko'
  if (under(limits.disk_warn_gb, limits.disk_warn_percent)) return 'warn'
  return 'ok'
}

/** The colour of each figure: CPU by its use, memory by macOS's pressure (by its use elsewhere), the network by loss and latency. */
export function tones(s: SystemState): { cpu: Tone; memory: Tone; network: Tone; disk: Tone } {
  const used = s.memory.total ? s.memory.used / s.memory.total : 0
  const memory: Tone = s.memory.pressure === 'critical' ? 'ko' : s.memory.pressure === 'warn' ? 'warn' : s.memory.pressure === 'normal' ? 'ok' : used > 0.92 ? 'ko' : used > 0.8 ? 'warn' : 'ok'
  const cpu: Tone = s.cpu.hot_seconds >= HOT_SECONDS ? 'ko' : s.cpu.usage >= 80 ? 'warn' : 'ok'
  const ms = s.network.latency_ms
  const network: Tone = s.network.loss > LOSS || (ms === null && s.network.hosts.length > 0) ? 'ko' : s.network.loss > 0 || (ms ?? 0) > 150 ? 'warn' : 'ok'
  const disk: Tone = s.disks?.[0] ? diskTone(s.disks[0], s.disk_limits) : 'ok'
  return { cpu, memory, network, disk }
}

export type TempKind = keyof SystemTemps
/**
 * When a temperature turns orange, then red, in °C: a processor throttles itself towards 100, an
 * SSD slows down past 70, a battery ages fast past 45.
 */
const TEMP_LIMITS: Record<TempKind, [number, number]> = { cpu: [85, 95], gpu: [85, 95], storage: [60, 70], battery: [40, 45] }
export function tempTone(kind: TempKind, c: number): Tone {
  const [warn, ko] = TEMP_LIMITS[kind]
  return c >= ko ? 'ko' : c >= warn ? 'warn' : 'ok'
}

/** The temperatures read, in this order (none from a desktop with no sensor, nor from an older Prism). */
export function temps(s: Pick<SystemState, 'temps'>): { kind: TempKind; c: number }[] {
  const all: TempKind[] = ['cpu', 'gpu', 'storage', 'battery']
  return all.flatMap((kind) => {
    const c = s.temps?.[kind]
    return c === null || c === undefined ? [] : [{ kind, c }]
  })
}

type Battery = NonNullable<SystemState['battery']>
/** The battery's colour: red under 10 %, orange under 20 %, while it runs down. */
export function batteryTone(b: Battery): Tone {
  if (b.charge !== 'discharging') return 'ok'
  return b.percent < 10 ? 'ko' : b.percent < 20 ? 'warn' : 'ok'
}

/** `4 h 33`, `52 min`. */
export function duration(minutes: number): string {
  return minutes >= 60 ? t('{h} h {mm}', { h: Math.floor(minutes / 60), mm: String(minutes % 60).padStart(2, '0') }) : t('{n} min', { n: minutes })
}

/** What the battery does: `4 h 33 left`, `charging · 1 h 05 to full`, `charged`, `on power`. */
export function batteryDetail(b: Battery): string {
  if (b.charge === 'discharging') return b.minutes ? t('{time} left', { time: duration(b.minutes) }) : t('on battery')
  if (b.charge === 'charging') return b.minutes ? t('charging · {time} to full', { time: duration(b.minutes) }) : t('charging')
  if (b.charge === 'full') return t('charged')
  return t('on power, not charging')
}

/** `62 °C`. */
export const celsius = (c: number) => `${Math.round(c)} °C`

/** `29.4 GB`, `840 MB`. */
export function bytes(n: number): string {
  if (n >= 1 << 30) return t('{n} GB', { n: (n / (1 << 30)).toFixed(n >= 100 * (1 << 30) ? 0 : 1) })
  return t('{n} MB', { n: Math.round(n / (1 << 20)) })
}

/** `3.1 MB/s`, `410 kB/s`. */
export function rate(n: number): string {
  return n >= 1e6 ? t('{n} MB/s', { n: (n / 1e6).toFixed(1) }) : t('{n} kB/s', { n: Math.round(n / 1e3) })
}

/** The points of a sparkline in a `w`×`h` box, `max` at the top (absent values skipped). */
export function spark(values: (number | null)[], w: number, h: number, max: number): string {
  if (values.length < 2) return ''
  const step = w / (values.length - 1)
  return values
    .map((v, i) => (v === null ? null : `${(i * step).toFixed(1)},${(h - (Math.min(v, max) / max) * (h - 2) - 1).toFixed(1)}`))
    .filter(Boolean)
    .join(' ')
}
