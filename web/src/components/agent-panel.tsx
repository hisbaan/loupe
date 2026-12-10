import { useState, type ReactNode } from "react"
import { LockIcon, Resolution } from "@/components/agent-note"
import { Link } from "@/components/link"
import { errorMessage, ghostButtonClass, secondaryButtonClass } from "@/components/ui"
import { guideTargetLabel, isLineNote, isShown, type AgentNotesState } from "@/lib/notes"
import type { AgentNote, AnalyzedFile, Pull, ReviewThread } from "@/lib/types"

type AgentPanelProps = {
  repo: string
  pull: Pull
  files: AnalyzedFile[]
  /** The guide on screen, if any. */
  guideId: number | null
  state: AgentNotesState
  /** The pull request's review threads on GitHub, once loaded. */
  threads: ReviewThread[]
}

/**
 * Hands your open notes (and, if you like, unresolved GitHub threads) to your
 * coding agent as markdown. Lists the open notes the page doesn't show (their
 * lines changed, or they're on another guide) so you can check and resolve
 * them, and the ones your agent resolved, with what it said it did.
 */
export function AgentPanel({ repo, pull, files, guideId, state, threads }: AgentPanelProps) {
  const [includeThreads, setIncludeThreads] = useState(true)
  const [message, setMessage] = useState<string | null>(null)
  const hunkIds = new Set(files.flatMap((f) => f.analysis.hunks.map((h) => h.id)))
  const open = state.notes.filter((n) => !n.resolved)
  const elsewhere = open.filter((n) => !isShown(n, hunkIds, pull.head.sha, guideId))
  const byAgent = state.notes.filter((n) => n.resolved_by === "agent").reverse()
  const resolved = state.notes.length - open.length
  const unresolved = threads.filter((t) => !t.is_resolved)
  const exported = { notes: open, threads: includeThreads ? unresolved : [] }
  const total = exported.notes.length + exported.threads.length

  /** Built by the server, which also records the hand-off. */
  async function markdown(): Promise<string> {
    const result = await state.handOff(pull.head.sha, exported.threads.length > 0)
    if (!result.ok) throw new Error(result.error)
    return result.data.markdown
  }

  async function handOff(deliver: () => Promise<void>, done: string) {
    setMessage(null)
    try {
      await deliver()
      setMessage(done)
    } catch (err) {
      setMessage(errorMessage(err))
    }
  }

  async function copy() {
    const text = markdown()
    // Handing the clipboard a promise keeps the click's permission to write
    // while the markdown loads (Safari refuses a write after an await).
    const write =
      typeof ClipboardItem === "undefined"
        ? text.then((t) => navigator.clipboard.writeText(t))
        : navigator.clipboard.write([
            new ClipboardItem({ "text/plain": text.then((t) => new Blob([t], { type: "text/plain" })) }),
          ])
    try {
      await text
    } catch (err) {
      write.catch(() => {})
      throw err
    }
    await write
  }

  async function download() {
    const url = URL.createObjectURL(new Blob([await markdown()], { type: "text/markdown" }))
    const link = document.createElement("a")
    link.href = url
    link.download = `review-${repo}-${pull.number}-${pull.head.sha.slice(0, 7)}.md`
    link.click()
    URL.revokeObjectURL(url)
  }

  return (
    <div className="flex flex-col gap-2 text-sm">
      <h2 className="flex items-center gap-1 text-xs font-medium tracking-wide text-violet-700 uppercase dark:text-violet-300">
        <LockIcon />
        For your agent
      </h2>
      <p className="text-neutral-500">
        {open.length === 0 && unresolved.length === 0
          ? "No notes yet. Pick Agent when you comment on a line to write one; only you can see them."
          : `${plural(open.length, "open note")}${resolved > 0 ? ` (${resolved} resolved)` : ""}.`}
      </p>
      {unresolved.length > 0 && (
        <label className="flex items-center gap-2 text-neutral-600 dark:text-neutral-400">
          <input type="checkbox" checked={includeThreads} onChange={(e) => setIncludeThreads(e.target.checked)} />
          Include {plural(unresolved.length, "unresolved GitHub thread")}
        </label>
      )}
      {total > 0 && (
        <div className="flex gap-2">
          <button
            type="button"
            onClick={() => handOff(copy, "Copied")}
            className={secondaryButtonClass}
          >
            Copy for agent
          </button>
          <button type="button" onClick={() => handOff(download, "Downloaded")} className={secondaryButtonClass}>
            Download
          </button>
        </div>
      )}
      {message && <p className="text-xs text-neutral-500">{message}</p>}
      {open.length > 0 && (
        <p className="text-xs text-neutral-500">
          Or ask a{" "}
          <Link href="/settings" className="underline">
            connected coding agent
          </Link>{" "}
          to read your notes on this pull request from Loupe.
        </p>
      )}
      {state.error && <p className="text-xs text-red-600">Couldn't load your notes: {state.error}</p>}
      {elsewhere.length > 0 && (
        <div className="mt-1 flex flex-col gap-1">
          <h3 className="text-xs font-medium text-amber-700 dark:text-amber-400">Not shown on this page</h3>
          <p className="text-xs text-neutral-500">
            Their lines changed in a later commit, or they're on a guide other than the one shown. Resolve the ones that
            were addressed; the rest stay in the next hand-off.
          </p>
          {elsewhere.map((note) => (
            <NoteCard key={note.id} note={note} baseUrl={pull.html_url}>
              <button type="button" onClick={() => state.update(note.id, { resolved: true })} className={ghostButtonClass}>
                Resolve
              </button>
              <button
                type="button"
                onClick={() => state.remove(note.id)}
                className={`${ghostButtonClass} hover:text-red-600 dark:hover:text-red-400`}
              >
                Delete
              </button>
            </NoteCard>
          ))}
        </div>
      )}
      {byAgent.length > 0 && (
        <details className="mt-1">
          <summary className="cursor-pointer text-xs font-medium text-neutral-600 dark:text-neutral-400">
            Resolved by your agent ({byAgent.length})
          </summary>
          <div className="mt-1 flex flex-col gap-1">
            {byAgent.map((note) => (
              <NoteCard key={note.id} note={note} baseUrl={pull.html_url}>
                <button type="button" onClick={() => state.update(note.id, { resolved: false })} className={ghostButtonClass}>
                  Reopen
                </button>
              </NoteCard>
            ))}
          </div>
        </details>
      )}
    </div>
  )
}

/** A note away from where it was written: where it was, what it said, and what came of it. */
function NoteCard({ note, baseUrl, children }: { note: AgentNote; baseUrl: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1 rounded-md border border-neutral-200 p-2 dark:border-neutral-800">
      {isLineNote(note) ? (
        <span className="truncate font-mono text-xs text-neutral-500" title={note.path}>
          {note.path}:{note.start_line}
        </span>
      ) : (
        <>
          <span className="text-xs text-neutral-500">
            On {guideTargetLabel(note.guide_target)} in the guide to {note.head_sha.slice(0, 7)}
          </span>
          <span className="line-clamp-2 border-l-2 border-neutral-300 pl-2 text-xs whitespace-pre-wrap text-neutral-500 dark:border-neutral-700">
            {note.quote}
          </span>
        </>
      )}
      <span className="line-clamp-3 text-xs whitespace-pre-wrap">{note.body}</span>
      <span className="text-xs text-neutral-500">
        {note.handed_off_sha
          ? `Handed off at ${note.handed_off_sha.slice(0, 7)}`
          : `Written on ${note.head_sha.slice(0, 7)}`}
      </span>
      <div className="text-xs">
        <Resolution note={note} baseUrl={baseUrl} />
      </div>
      <div className="flex gap-1">{children}</div>
    </div>
  )
}

const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`
