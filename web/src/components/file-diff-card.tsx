import type { DiffLineAnnotation, SelectedLineRange } from "@pierre/diffs"
import { FileDiff } from "@pierre/diffs/react"
import { useMemo, useState, type ReactNode } from "react"
import { diffViewOptions } from "@/lib/diff-settings"
import { parseDiff } from "@/lib/grammar-context"
import { KIND_LABELS, sliceHunks, slicePatch, type FileSlice } from "@/lib/patch"
import { useDiffSettings } from "@/lib/settings"
import { cn } from "@/lib/utils"

type FileDiffCardProps<T> = {
  slice: FileSlice
  /** Starts folded to its header, for minor changes. Every card can be folded. */
  collapsed?: boolean
  /** What the change does, in a few words, shown in the header. */
  summary?: string
  annotations?: DiffLineAnnotation<T>[]
  renderAnnotation?: (metadata: T) => ReactNode
  /** Shows a "+" in the gutter to comment on a line or dragged range. */
  onAddComment?: (range: SelectedLineRange) => void
  /** The file on GitHub. */
  githubUrl?: string
}

export function FileDiffCard<T>({
  slice,
  collapsed = false,
  summary,
  annotations,
  renderAnnotation,
  onAddComment,
  githubUrl,
}: FileDiffCardProps<T>) {
  // null until the reader folds or unfolds it themselves.
  const [chosenFolded, setFolded] = useState<boolean | null>(null)
  // A retained selection pins the gutter button to the previous range.
  const [dragRange, setDragRange] = useState<SelectedLineRange | null>(null)
  const settings = useDiffSettings()
  const { file } = slice
  const patch = slicePatch(slice)
  const diff = useMemo(() => (patch == null ? null : parseDiff(patch)), [patch])
  const hunks = sliceHunks(slice)
  const notes = hunks.flatMap((h) => h.notes)
  // Minor changes start folded, unless that would hide a comment.
  const folded = chosenFolded ?? (collapsed && (annotations?.length ?? 0) === 0)
  const kind = file.analysis.kind ?? (collapsed && !summary ? hunks[0]?.kind : null)

  return (
    // For scrollToHunk, and showing a thread from the conversation.
    <section
      data-file={file.filename}
      data-hunks={hunks.map((h) => h.id).join(" ")}
      className="scroll-mt-4 overflow-hidden rounded-md border border-neutral-200 dark:border-neutral-800"
    >
      {(kind || summary || notes.length > 0) && (
        <div className="flex flex-wrap items-center gap-2 border-b border-neutral-200 bg-neutral-100 px-3 py-1.5 text-xs dark:border-neutral-800 dark:bg-neutral-900">
          {kind && (
            <span className="rounded bg-neutral-200 px-1.5 py-0.5 font-medium dark:bg-neutral-800">{KIND_LABELS[kind]}</span>
          )}
          {summary && <span className="text-neutral-700 dark:text-neutral-300">{summary}</span>}
          {notes.map((note) => (
            <span key={note} className="w-full text-amber-700 dark:text-amber-400">
              ⚠ {note}
            </span>
          ))}
        </div>
      )}

      {diff == null ? (
        <div className="px-4 py-3 text-sm">
          <span className="font-mono">{file.filename}</span>
          <span className="ml-2 text-neutral-500">
            {file.status === "renamed" ? `Renamed from ${file.previous_filename}` : "Binary or too large to display"}
          </span>
        </div>
      ) : (
        <FileDiff<T, undefined>
          fileDiff={diff}
          selectedLines={dragRange}
          options={{
            ...diffViewOptions(settings),
            collapsed: folded,
            enableGutterUtility: onAddComment != null,
            onGutterUtilityClick: onAddComment,
            onLineSelectionStart: setDragRange,
            onLineSelectionChange: setDragRange,
            onLineSelectionEnd: () => setDragRange(null),
          }}
          lineAnnotations={annotations}
          renderHeaderPrefix={() => (
            <button
              type="button"
              onClick={() => setFolded(!folded)}
              aria-expanded={!folded}
              aria-label={folded ? "Show file" : "Hide file"}
              title={folded ? "Show file" : "Hide file"}
              className="flex size-5 shrink-0 items-center justify-center rounded text-neutral-500 hover:bg-neutral-200 hover:text-neutral-900 dark:hover:bg-neutral-800 dark:hover:text-neutral-100"
            >
              <svg
                viewBox="0 0 16 16"
                className={cn("size-4 transition-transform", folded && "-rotate-90")}
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden
              >
                <path d="M4.5 6.5 8 10l3.5-3.5" />
              </svg>
            </button>
          )}
          renderAnnotation={renderAnnotation && ((annotation) => renderAnnotation(annotation.metadata as T))}
          renderHeaderMetadata={
            githubUrl
              ? () => (
                  <a
                    href={githubUrl}
                    target="_blank"
                    rel="noreferrer"
                    className="text-xs text-neutral-500 hover:text-neutral-900 hover:underline dark:hover:text-neutral-100"
                  >
                    GitHub ↗
                  </a>
                )
              : undefined
          }
        />
      )}
    </section>
  )
}
