import { useState } from "react"
import { AgentNoteView, LockIcon, agentNoteClass } from "@/components/agent-note"
import { CommentBox } from "@/components/discussion-comment"
import { noteClass } from "@/components/ui"
import type { AgentNotesState } from "@/lib/notes"
import type { GuideAgentNote } from "@/lib/types"
import { cn } from "@/lib/utils"

type GuideNotesProps = {
  /** Your notes on this part of the guide. */
  notes: GuideAgentNote[]
  /** The button's label, such as "Answer for your agent". */
  label: string
  placeholder: string
  /** The pull request on GitHub; links in notes are shown as text. */
  baseUrl: string
  state: AgentNotesState
  /** Resolves to an error message, or null when done. */
  add: (body: string) => Promise<string | null>
}

/**
 * Your notes for your agent on part of a guide (its overview, a question, a
 * section), and a button to write one. The button stays out of the way until
 * you point at the text, except on small screens.
 */
export function GuideNotes({ notes, label, placeholder, baseUrl, state, add }: GuideNotesProps) {
  const [writing, setWriting] = useState(false)
  return (
    <>
      {notes.map((note) => (
        <div key={note.id} className="mt-2">
          <AgentNoteView
            note={note}
            baseUrl={baseUrl}
            update={(change) => state.update(note.id, change)}
            remove={() => state.remove(note.id)}
          />
        </div>
      ))}
      {writing ? (
        <div className={cn(noteClass, agentNoteClass, "mt-2")}>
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
      ) : (
        <button
          type="button"
          onClick={() => setWriting(true)}
          className={cn(
            "mt-1 flex items-center gap-1 rounded-md px-1.5 py-0.5 text-xs text-violet-700 hover:bg-violet-50 dark:text-violet-300 dark:hover:bg-violet-950",
            notes.length === 0 && "focus-visible:opacity-100 sm:opacity-0 sm:group-hover:opacity-100",
          )}
        >
          <LockIcon />
          {label}
        </button>
      )}
    </>
  )
}
