import type { AnalyzedFile, HunkAnalysis, HunkKind, PullFile } from "@/lib/types"

/**
 * GitHub's per-file `patch` is just the hunks. Add git's file headers so
 * @pierre/diffs can tell which file (and language) it is and whether it was
 * added, removed or renamed. Without the `diff --git` line it keeps the `a/`
 * and `b/` prefixes and shows every file as a rename. `hunks` defaults to all
 * of them.
 */
export function toUnifiedPatch(file: PullFile, hunks?: string[]): string | null {
  if (file.patch == null) return null
  const oldPath = file.previous_filename ?? file.filename
  const header = [`diff --git a/${oldPath} b/${file.filename}`]
  if (file.status === "added") header.push("new file mode 100644")
  if (file.status === "removed") header.push("deleted file mode 100644")
  if (file.status === "renamed" && oldPath !== file.filename) {
    // The parser only marks a rename when it sees a similarity line; GitHub doesn't give the percentage.
    header.push("similarity index", `rename from ${oldPath}`, `rename to ${file.filename}`)
  }
  header.push(
    `--- ${file.status === "added" ? "/dev/null" : `a/${oldPath}`}`,
    `+++ ${file.status === "removed" ? "/dev/null" : `b/${file.filename}`}`,
  )
  const body = (hunks ?? [file.patch]).map((h) => (h.endsWith("\n") ? h : `${h}\n`)).join("")
  return `${header.join("\n")}\n${body}`
}

/**
 * Each analysed hunk's text, cut from the patch where the server says its lines
 * are (it splits some of GitHub's hunks into parts), or null if those places
 * don't cover the patch exactly.
 */
export function alignedHunks(file: AnalyzedFile): string[] | null {
  if (file.patch == null) return null
  const lines = file.patch.split(/(?<=\n)/)
  const headers = lines.filter((l) => l.startsWith("@@ ")).length
  let covered = 0
  let next = 0
  const texts: string[] = []
  for (const hunk of file.analysis.hunks) {
    const [start, end] = hunk.patch_lines
    if (start < next || end < start || end > lines.length) return null
    const body = lines.slice(start, end)
    if (body.some((l) => l.startsWith("@@ "))) return null
    texts.push(`${hunk.header}\n${body.join("")}`)
    covered += end - start
    next = end
  }
  return covered + headers === lines.length ? texts : null
}

/** A file, or some of its hunks, shown as one card. */
export type FileSlice = {
  file: AnalyzedFile
  /** The hunks shown, in file order; null for the whole file. */
  hunkIds: string[] | null
}

/** The patch for a slice, or null if the file has no textual diff. */
export function slicePatch({ file, hunkIds }: FileSlice): string | null {
  if (hunkIds == null) return toUnifiedPatch(file)
  const texts = alignedHunks(file)
  if (texts == null) return toUnifiedPatch(file)
  const wanted = new Set(hunkIds)
  return toUnifiedPatch(file, texts.filter((_, i) => wanted.has(file.analysis.hunks[i].id)))
}

/** The hunks a slice shows. */
export function sliceHunks({ file, hunkIds }: FileSlice): HunkAnalysis[] {
  if (hunkIds == null) return file.analysis.hunks
  const wanted = new Set(hunkIds)
  return file.analysis.hunks.filter((h) => wanted.has(h.id))
}

/** Minor changes of one kind, shown folded. */
export type CollapsedGroup = {
  key: string
  label: string
  slices: FileSlice[]
  /** A few words on what a hunk does, by hunk id. */
  notes?: Map<string, string>
}

/**
 * Splits files into what to review and what the pre-pass collapsed, by kind.
 * If the client can't match a file's hunks to the analysis, the whole file
 * stays in review rather than guess which part to hide.
 */
export function splitCollapsed(files: AnalyzedFile[]): { review: FileSlice[]; collapsed: CollapsedGroup[] } {
  const review: FileSlice[] = []
  const byKind = new Map<HunkKind, FileSlice[]>()
  const collapse = (kind: HunkKind, slice: FileSlice) => byKind.set(kind, [...(byKind.get(kind) ?? []), slice])

  for (const file of files) {
    const { analysis } = file
    if (analysis.collapsible) {
      collapse(analysis.kind ?? analysis.hunks[0]?.kind ?? "rename", { file, hunkIds: null })
      continue
    }
    const hidden = analysis.hunks.filter((h) => h.collapsible)
    if (hidden.length === 0 || alignedHunks(file) == null) {
      review.push({ file, hunkIds: null })
      continue
    }
    review.push({ file, hunkIds: analysis.hunks.filter((h) => !h.collapsible).map((h) => h.id) })
    for (const kind of new Set(hidden.map((h) => h.kind))) {
      collapse(kind, { file, hunkIds: hidden.filter((h) => h.kind === kind).map((h) => h.id) })
    }
  }
  const collapsed = [...byKind].map(([kind, slices]) => ({ key: kind, label: KIND_LABELS[kind], slices }))
  return { review, collapsed }
}

/** Code first, then tests, config and docs; bigger changes first within each. */
export function defaultOrder(slices: FileSlice[]): FileSlice[] {
  const rank = (s: FileSlice) => KIND_RANK[s.file.analysis.kind ?? "code"] ?? OTHER_RANK
  const size = (s: FileSlice) => sliceHunks(s).reduce((n, h) => n + h.old_lines + h.new_lines, 0)
  return [...slices].sort((a, b) => rank(a) - rank(b) || size(b) - size(a))
}

const KIND_RANK: Partial<Record<HunkKind, number>> = { code: 0, test: 1, config: 2, docs: 3 }
const OTHER_RANK = 4

export const KIND_LABELS: Record<HunkKind, string> = {
  code: "code",
  import_only: "imports",
  lockfile: "lockfile",
  generated: "generated",
  vendored: "vendored",
  rename: "rename",
  whitespace_only: "whitespace",
  docs: "docs",
  test: "tests",
  config: "config",
}

/** Lines added and removed. */
export type LineStat = { additions: number; deletions: number }

export const sumStats = (stats: LineStat[]): LineStat =>
  stats.reduce((a, b) => ({ additions: a.additions + b.additions, deletions: a.deletions + b.deletions }), {
    additions: 0,
    deletions: 0,
  })

const hunkStatCache = new WeakMap<AnalyzedFile, Map<string, LineStat>>()

/** Each hunk's added and removed lines, counted from its part of the patch. */
function hunkStats(file: AnalyzedFile): Map<string, LineStat> {
  const cached = hunkStatCache.get(file)
  if (cached) return cached
  const stats = new Map<string, LineStat>()
  const lines = file.patch?.split(/(?<=\n)/) ?? []
  for (const hunk of file.analysis.hunks) {
    const [start, end] = hunk.patch_lines
    let additions = 0
    let deletions = 0
    for (const line of lines.slice(start, end)) {
      if (line.startsWith("+")) additions++
      else if (line.startsWith("-")) deletions++
    }
    stats.set(hunk.id, { additions, deletions })
  }
  hunkStatCache.set(file, stats)
  return stats
}

/** A slice's added and removed lines; a whole file uses GitHub's counts, which cover diffs too large to show. */
export function sliceStat(slice: FileSlice): LineStat {
  const { file } = slice
  if (slice.hunkIds == null) return { additions: file.additions, deletions: file.deletions }
  const stats = hunkStats(file)
  return sumStats(sliceHunks(slice).map((h) => stats.get(h.id) ?? { additions: 0, deletions: 0 }))
}

export const slicesStat = (slices: FileSlice[]): LineStat => sumStats(slices.map(sliceStat))
