import { mrForge, mrNumber } from './forge'
import type { ForgeProvider } from './bindings/ForgeProvider'
/**
 * An MR is designated by its repository and its number: the primary repository (`repo` absent) and
 * each repository of `[[repos]] merge_requests` have their own numbering (`!214` exists in both).
 * `!1621` for the primary repository, `helm!214` for another (`#1621`, `helm#214` on GitHub, each
 * repository as its own forge writes it): the key, and what the interface shows.
 */
export interface MrRef {
  iid: number
  repo?: string | null
  /** Its forge when not the profile's; absent: its repository's. */
  forge?: ForgeProvider | null
}

export const mrKey = (r: MrRef) => `${r.repo ?? ''}${mrNumber(r.iid, mrForge(r))}`
export const sameMr = (a: MrRef, b: MrRef) => a.iid === b.iid && (a.repo ?? null) === (b.repo ?? null)
/** The arguments of a Tauri command on an MR. */
export const mrArgs = (r: MrRef) => ({ iid: r.iid, repo: r.repo ?? null })

/**
 * In conflict with its target: as the forge says, or as Prism's check in the local clone found it
 * (`conflict_files`), which the forge only says once asked (GitLab: once a rebase failed).
 */
export const inConflict = (m: { conflicts: boolean; conflict_files?: string[] }) => m.conflicts || !!m.conflict_files?.length
/** The files the local clone found in conflict, one per line after a first one, for a title; nothing otherwise. */
export const conflictFiles = (m: { conflict_files?: string[] }) => (m.conflict_files?.length ? `\n${m.conflict_files.join('\n')}` : '')
