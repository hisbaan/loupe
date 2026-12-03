// Where each change goes in the diff column: in a guide's sections, most
// important first, then anything the guide doesn't place, then the minor
// changes, folded: those the guide calls minor and those the pre-pass
// collapsed.

import { alignedHunks, defaultOrder, sliceHunks, splitCollapsed, type CollapsedGroup, type FileSlice } from "@/lib/patch"
import type { AnalyzedFile, Guide, Section } from "@/lib/types"

export type SectionLayout = { section: Section; index: number; slices: FileSlice[] }

export type GuideLayout = {
  sections: SectionLayout[]
  /** Reviewable changes the guide doesn't place, e.g. new since the guide's commit. */
  rest: FileSlice[]
  collapsed: CollapsedGroup[]
}

/**
 * Lays the diff out by the guide's sections. Within a section, a file's
 * hunks share one card, files in the order the section first mentions them. A
 * file whose hunks the client can't split goes whole into the first section
 * that mentions it, and is minor only if all its hunks are.
 */
export function guideLayout(guide: Guide | null, files: AnalyzedFile[]): GuideLayout {
  const { review: reviewable, collapsed } = splitCollapsed(files)
  if (!guide) return { sections: [], rest: defaultOrder(reviewable), collapsed }

  const sliceOf = new Map<string, FileSlice>()
  for (const slice of reviewable) for (const h of sliceHunks(slice)) sliceOf.set(h.id, slice)
  const splittable = (file: AnalyzedFile) => alignedHunks(file) != null

  const placed = new Set<string>()
  const sections = guide.sections.map((section, index) => {
    const byFile = new Map<string, FileSlice>()
    for (const id of section.hunk_ids) {
      const slice = sliceOf.get(id)
      if (!slice || placed.has(id)) continue
      const { file } = slice
      if (!splittable(file)) {
        for (const h of sliceHunks(slice)) placed.add(h.id)
        byFile.set(file.filename, slice)
        continue
      }
      placed.add(id)
      const existing = byFile.get(file.filename)
      byFile.set(file.filename, { file, hunkIds: [...(existing?.hunkIds ?? []), id] })
    }
    return { section, index, slices: [...byFile.values()] }
  })

  const notes = new Map<string, string>()
  const minorByFile = new Map<string, FileSlice>()
  const minorIds = new Set(guide.minor.map((m) => m.hunk_id))
  for (const { hunk_id: id, note } of guide.minor) {
    const slice = sliceOf.get(id)
    if (!slice || placed.has(id)) continue
    const { file } = slice
    if (!splittable(file)) {
      const hunks = sliceHunks(slice)
      if (hunks.every((h) => minorIds.has(h.id) && !placed.has(h.id))) {
        for (const h of hunks) placed.add(h.id)
        minorByFile.set(file.filename, slice)
      }
    } else {
      placed.add(id)
      const existing = minorByFile.get(file.filename)
      minorByFile.set(file.filename, { file, hunkIds: [...(existing?.hunkIds ?? []), id] })
    }
    if (note) notes.set(id, note)
  }
  if (minorByFile.size > 0) {
    collapsed.unshift({ key: "minor", label: "small edits", slices: [...minorByFile.values()], notes })
  }

  const rest: FileSlice[] = []
  for (const slice of reviewable) {
    const hunks = sliceHunks(slice)
    const left = hunks.filter((h) => !placed.has(h.id))
    if (hunks.length === 0 || (!splittable(slice.file) && left.length === hunks.length)) rest.push(slice)
    else if (splittable(slice.file) && left.length > 0) rest.push({ file: slice.file, hunkIds: left.map((h) => h.id) })
  }
  return { sections, rest: defaultOrder(rest), collapsed }
}
