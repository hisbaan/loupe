// Agent notes: private comments for your coding agent, on lines or on part of a
// guide, what you decided about a guide's findings, and where each comment goes
// (GitHub or your agent). The markdown handed to the agent is built by the
// server (api/src/notes/export.rs).

import { useCallback, useEffect, useState } from "react"
import { api, type ApiResult } from "@/lib/api"
import type {
  AgentNote,
  AnalyzedFile,
  Finding,
  FindingDecision,
  GuideAgentNote,
  GuideTarget,
  HunkAnalysis,
  LineAgentNote,
  LineSide,
  NewAgentNote,
  NewGuideNote,
} from "@/lib/types"

export type AgentNotesState = {
  notes: AgentNote[]
  decisions: Map<string, FindingDecision>
  error: string | null
  /** Each resolves to an error message, or null when done. */
  add: (note: NewAgentNote) => Promise<string | null>
  addOnGuide: (note: NewGuideNote) => Promise<string | null>
  update: (id: number, change: { body?: string; resolved?: boolean }) => Promise<string | null>
  remove: (id: number) => Promise<string | null>
  decide: (findingKey: string, decision: FindingDecision | null) => Promise<string | null>
  /** Your open notes as markdown for your agent, at the commit on screen. */
  handOff: (headSha: string, includeThreads: boolean) => Promise<ApiResult<{ markdown: string }>>
}

export function useAgentNotes(owner: string, repo: string, number: number): AgentNotesState {
  const [notes, setNotes] = useState<AgentNote[]>([])
  const [decisions, setDecisions] = useState(new Map<string, FindingDecision>())
  const [error, setError] = useState<string | null>(null)

  const reload = useCallback(
    () =>
      api.notes(owner, repo, number).then((result) => {
        if (result.ok) {
          setNotes(result.data.notes)
          setDecisions(new Map(result.data.decisions.map((d) => [d.finding_key, d.decision])))
          setError(null)
        } else setError(result.error)
      }),
    [owner, repo, number],
  )

  useEffect(() => {
    reload()
  }, [reload])

  const run = useCallback(
    async (request: () => Promise<ApiResult<unknown>>) => {
      const result = await request()
      await reload()
      return result.ok ? null : result.error
    },
    [reload],
  )

  return {
    notes,
    decisions,
    error,
    add: (note) => run(() => api.addNote(owner, repo, number, note)),
    addOnGuide: (note) => run(() => api.addGuideNote(owner, repo, number, note)),
    update: (id, change) => run(() => api.updateNote(id, change)),
    remove: (id) => run(() => api.deleteNote(id)),
    decide: (key, decision) => run(() => api.decideFinding(owner, repo, number, key, decision)),
    handOff: async (headSha, includeThreads) => {
      const result = await api.handOffNotes(owner, repo, number, headSha, includeThreads)
      await reload()
      return result
    },
  }
}

/**
 * Identifies a finding across guides to the pull request: incremental updates
 * renumber findings but carry unchanged ones over as they were.
 */
export function findingKey(finding: Finding): string {
  return `${finding.hunk_id}:${finding.side}:${finding.start_line}-${finding.end_line}:${finding.title}`.slice(0, 500)
}

export type FindingStatus = "pending" | "agent" | "github" | "dismissed"

export function findingStatus(state: AgentNotesState, finding: Finding): FindingStatus {
  const key = findingKey(finding)
  if (state.notes.some((n) => n.finding_key === key)) return "agent"
  return state.decisions.get(key) ?? "pending"
}

/** A finding as a comment to start from: its title, body and suggested fix. */
export function findingDraft(finding: Finding): string {
  return [`**${finding.title}**`, finding.body, finding.suggestion && `Suggested fix:\n\n${finding.suggestion}`]
    .filter(Boolean)
    .join("\n\n")
}

export const isLineNote = (note: AgentNote): note is LineAgentNote => note.guide_target === null
export const isGuideNote = (note: AgentNote): note is GuideAgentNote => note.guide_target !== null

/**
 * Whether a note's lines are in the diff on screen: its hunk is unchanged
 * (hunk ids hash the path and the hunk's text, line numbers included). A note
 * with no hunk only places on the commit it was written on.
 */
export function isPlaced(note: LineAgentNote, hunkIds: Set<string>, headSha: string): boolean {
  return note.hunk_id ? hunkIds.has(note.hunk_id) : note.head_sha === headSha
}

/**
 * Whether a note shows where it was written: under its lines while they're in
 * the diff, or beside the part of the guide it answers while that guide is the
 * one on screen.
 */
export function isShown(note: AgentNote, hunkIds: Set<string>, headSha: string, guideId: number | null): boolean {
  return isLineNote(note) ? isPlaced(note, hunkIds, headSha) : note.guide_id != null && note.guide_id === guideId
}

/** What part of a guide a note answers: "the overview", "question 2", "section 3". */
export function guideTargetLabel(target: GuideTarget): string {
  if (target === "summary") return "the overview"
  const [kind, n] = target.split(":")
  return `${kind} ${Number(n) + 1}`
}

/** The hunk a line range starts in, on one side. */
export function hunkAt(file: AnalyzedFile, side: LineSide, line: number): HunkAnalysis | undefined {
  return file.analysis.hunks.find((h) => {
    const [start, count] = side === "new" ? [h.new_start, h.new_lines] : [h.old_start, h.old_lines]
    return line >= start && line < start + count
  })
}

// Where a new comment goes. Remembered per pull request in this browser, so
// you keep going the way you were.

export type Destination = "github" | "agent"

const destinationKey = (owner: string, repo: string, number: number) => `loupe:destination:${owner}/${repo}#${number}`

function readDestination(key: string): Destination | null {
  try {
    const value = localStorage.getItem(key)
    return value === "github" || value === "agent" ? value : null
  } catch {
    return null
  }
}

/** Your last choice on this pull request, else `fallback`. */
export function useDestination(owner: string, repo: string, number: number, fallback: Destination) {
  const key = destinationKey(owner, repo, number)
  const [stored, setStored] = useState(() => ({ key, value: readDestination(key) }))
  // Another pull request in the same page: read its own choice.
  const current = stored.key === key ? stored.value : readDestination(key)
  if (stored.key !== key) setStored({ key, value: current })

  const choose = useCallback(
    (value: Destination) => {
      setStored({ key, value })
      try {
        localStorage.setItem(key, value)
      } catch {
        // Not remembered; it still applies until you leave the page.
      }
    },
    [key],
  )
  return [current ?? fallback, choose] as const
}

/** `{ "new" | "old" }` line → text for the lines a file's patch shows. */
function patchLines(file: AnalyzedFile, side: LineSide): Map<number, string> {
  const lines = new Map<number, string>()
  let old = 0
  let next = 0
  for (const line of (file.patch ?? "").split("\n")) {
    const header = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line)
    if (header) {
      old = Number(header[1])
      next = Number(header[2])
      continue
    }
    const marker = line[0]
    const text = line.slice(1)
    if (marker === " ") {
      lines.set(side === "new" ? next : old, text)
      old++
      next++
    } else if (marker === "+") {
      if (side === "new") lines.set(next, text)
      next++
    } else if (marker === "-") {
      if (side === "old") lines.set(old, text)
      old++
    }
  }
  return lines
}

/** The lines a comment covers, numbered, as the diff shows them. */
export function snippet(file: AnalyzedFile | undefined, side: LineSide, start: number, end: number): string | null {
  if (!file) return null
  const lines = patchLines(file, side)
  const out: string[] = []
  for (let n = start; n <= end; n++) {
    const text = lines.get(n)
    if (text !== undefined) out.push(`${String(n).padStart(4)} | ${text}`)
  }
  return out.length > 0 ? out.join("\n") : null
}
