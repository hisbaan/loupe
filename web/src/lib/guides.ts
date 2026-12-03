// Choosing which cached guide to show on a pull request.

import type { DiffLineAnnotation } from "@pierre/diffs"
import type { AnalyzedFile, Category, Finding, Guide, GuideRecord, Severity } from "@/lib/types"

export const SEVERITY_ORDER: Severity[] = ["blocker", "major", "minor", "nit"]

export const CATEGORY_LABELS: Record<Category, string> = {
  bug: "bug",
  security: "security",
  performance: "performance",
  design: "design",
  convention: "convention",
  test: "tests",
  question: "question",
  suspicious: "suspicious content",
}

export const bySeverity = (a: Finding, b: Finding) =>
  SEVERITY_ORDER.indexOf(a.severity) - SEVERITY_ORDER.indexOf(b.severity)

/** Shown without asking: your own current guide, else an auto-load trusted one. */
export function autoSelected(guides: GuideRecord[]): GuideRecord | null {
  const current = guides.filter((r) => r.current)
  return current.find((r) => r.trust === "mine") ?? current.find((r) => r.auto_load) ?? null
}

/**
 * The newest guide to earlier commits that can be updated incrementally (yours,
 * or one Loupe generated for someone you trust), unless you already have a
 * current guide. Others' agent guides aren't Loupe's to build on.
 */
export function updatableGuide(guides: GuideRecord[]): GuideRecord | null {
  if (guides.some((r) => r.current && r.trust === "mine")) return null
  return guides.find((r) => !r.current && (r.trust === "mine" || (r.trust === "trusted" && r.source === "loupe"))) ?? null
}

/** How many of the pull request's reviewable hunks an earlier guide still places. */
export function coverage(record: GuideRecord, files: AnalyzedFile[]) {
  const placed = new Set([...record.guide.sections.flatMap((s) => s.hunk_ids), ...record.guide.minor.map((m) => m.hunk_id)])
  const ids = files.flatMap((f) => f.analysis.hunks.filter((h) => !h.collapsible).map((h) => h.id))
  const covered = ids.filter((id) => placed.has(id)).length
  return { covered, total: ids.length }
}

export const shortSha = (sha: string) => sha.slice(0, 7)

/** Each finding on a file, under the last line it covers. */
export function findingAnnotations(findings: Finding[], path: string): DiffLineAnnotation<Finding>[] {
  return findings
    .filter((f) => f.path === path)
    .map((f) => ({ side: f.side === "new" ? "additions" : "deletions", lineNumber: f.end_line, metadata: f }))
}

/** Each hunk note, at the top of its hunk. */
export function hunkNoteAnnotations(file: AnalyzedFile, guide: Guide | undefined): DiffLineAnnotation<string>[] {
  const annotations: DiffLineAnnotation<string>[] = []
  for (const hunk of file.analysis.hunks) {
    const note = guide?.hunk_notes[hunk.id]
    if (!note) continue
    annotations.push(
      hunk.new_lines > 0
        ? { side: "additions", lineNumber: hunk.new_start, metadata: note }
        : { side: "deletions", lineNumber: hunk.old_start, metadata: note },
    )
  }
  return annotations
}
