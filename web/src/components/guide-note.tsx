import { useState, type ReactNode } from "react"
import { AgentNoteView, agentNoteClass } from "@/components/agent-note"
import { CommentBox } from "@/components/discussion-comment"
import { noteClass } from "@/components/ui"
import type { AgentNotesState } from "@/lib/notes"
import type { GuideAgentNote } from "@/lib/types"
import { cn } from "@/lib/utils"

type GuideNoteTargetProps = {
  /** The part of the guide: its overview, a question, a section's overview. */
  children: ReactNode
  /** Your notes on it. */
  notes: GuideAgentNote[]
  /** The pencil's label, such as "Answer for your agent". */
  label: string
  placeholder: string
  /** The pull request on GitHub; links in notes are shown as text. */
  baseUrl: string
  state: AgentNotesState
  /** Resolves to an error message, or null when done. */
  add: (body: string) => Promise<string | null>
}

/**
 * Part of a guide you can leave your agent a note on, with a pencil in the
 * right margin, and your notes on it below. With a mouse, the pencil shows when
 * you point at the text; on a touch screen there's no pointing, so it's always
 * there, faint, with room for a finger.
 */
export function GuideNoteTarget({ children, notes, label, placeholder, baseUrl, state, add }: GuideNoteTargetProps) {
  const [writing, setWriting] = useState(false)
  return (
    <div className="group/note relative">
      <div className="pr-8 pointer-coarse:pr-10">{children}</div>
      {!writing && (
        <button
          type="button"
          onClick={() => setWriting(true)}
          aria-label={label}
          title={label}
          className={cn(
            "absolute top-0 right-0 flex items-center justify-center rounded-md text-violet-700 hover:bg-violet-50 dark:text-violet-300 dark:hover:bg-violet-950",
            "size-7 pointer-fine:opacity-0 pointer-fine:group-hover/note:opacity-100 pointer-fine:focus-visible:opacity-100",
            "pointer-coarse:size-9 pointer-coarse:text-violet-700/50 dark:pointer-coarse:text-violet-300/50",
          )}
        >
          <PencilIcon />
        </button>
      )}
      {notes.map((note) => (
        <div key={note.id} className="mt-2 text-neutral-900 dark:text-neutral-100">
          <AgentNoteView
            note={note}
            baseUrl={baseUrl}
            update={(change) => state.update(note.id, change)}
            remove={() => state.remove(note.id)}
          />
        </div>
      ))}
      {writing && (
        <div className={cn(noteClass, agentNoteClass, "mt-2 text-neutral-900 dark:text-neutral-100")}>
          <p className="mb-2 text-xs text-violet-700 dark:text-violet-300">
            Only you can see this. It goes to your coding agent with your other notes, along with the text it's about.
          </p>
          <CommentBox
            autoFocus
            placeholder={placeholder}
            actions={[
              {
                label: "Add note",
                run: async (body) => {
                  const failed = await add(body)
                  if (failed == null) setWriting(false)
                  return failed
                },
              },
            ]}
            onCancel={() => setWriting(false)}
          />
        </div>
      )}
    </div>
  )
}

function PencilIcon() {
  return (
    <svg
      viewBox="0 0 16 16"
      className="size-3.5"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      <path d="M11.2 2.3a1.4 1.4 0 0 1 2 2L5.5 12 2.5 13.5 4 10.5z" />
      <path d="M10 3.5l2.5 2.5" />
    </svg>
  )
}
