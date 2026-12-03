import { useState } from "react"
import { FilesRead } from "@/components/files-read"
import { Markdown } from "@/components/markdown"
import { ProvenanceBadges } from "@/components/provenance-badges"
import { linkButtonClass } from "@/components/ui"
import { coverage, shortSha } from "@/lib/reviews"
import { timeAgo } from "@/lib/utils"
import type { AnalyzedFile, ReviewRecord } from "@/lib/types"

type ReviewSummaryProps = {
  record: ReviewRecord
  files: AnalyzedFile[]
  /** The pull request on GitHub; links in model text are shown as text. */
  baseUrl: string
  /** Shares or unshares your own agent review; resolves to an error message, if any. */
  setShared: (shared: boolean) => Promise<string | null>
}

/** The review's overview and questions, with who made it and how. */
export function ReviewSummary({ record, files, baseUrl, setShared }: ReviewSummaryProps) {
  const { review } = record
  const { covered, total } = coverage(record, files)
  return (
    <section className="mb-8 rounded-md border border-neutral-200 p-4 dark:border-neutral-800">
      <p className="flex flex-wrap items-center gap-2 text-xs text-neutral-500">
        <span>
          {record.source === "agent"
            ? `Written by @${record.requested_by.login}'s coding agent (${record.model}, self-reported) `
            : `Review by ${record.model} (${record.effort}) · requested by @${record.requested_by.login} `}
          {timeAgo(record.created_at)}
          {record.updated_from &&
            ` · updated from @${record.updated_from.login}'s review of ${shortSha(record.updated_from.head_sha)}`}
          {" · "}
        </span>
        <FilesRead files={record.files_read} />
        <ProvenanceBadges record={record} />
      </p>
      {record.source === "agent" && record.trust === "mine" && <AgentSharing record={record} setShared={setShared} />}
      {!record.current && (
        <p className="mt-2 text-sm text-amber-600">
          This review is of an earlier commit ({shortSha(record.head_sha)}). It covers {covered} of {total} changes;
          the rest are under "Not in this review".
        </p>
      )}
      <h2 className="mt-3 text-sm font-medium">Overview</h2>
      <Markdown baseUrl={baseUrl} links={false} className="mt-1">
        {review.summary}
      </Markdown>
      {review.questions.length > 0 && (
        <>
          <h2 className="mt-4 text-sm font-medium">Questions for the author</h2>
          <ul className="mt-1 list-disc pl-5 text-sm text-neutral-600 dark:text-neutral-400">
            {review.questions.map((q) => (
              <li key={q}>{q}</li>
            ))}
          </ul>
        </>
      )}
    </section>
  )
}

/** Who sees your agent's review: only you, or also the people who trust you. */
function AgentSharing({ record, setShared }: Pick<ReviewSummaryProps, "record" | "setShared">) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  if (record.requested_by_author) {
    return (
      <p className="mt-2 text-xs text-neutral-500">
        Only you can see this review: you wrote this pull request, so your agent's review of it isn't shared.
      </p>
    )
  }

  async function toggle() {
    setBusy(true)
    setError(await setShared(!record.shared))
    setBusy(false)
  }

  return (
    <p className="mt-2 text-xs text-neutral-500">
      {record.shared
        ? "Shared with the people who trust you. Others never see it, since Loupe didn't write it. "
        : "Only you can see this review. Shared, it's shown to people who trust you, and nobody else. "}
      <button type="button" disabled={busy} onClick={toggle} className={linkButtonClass}>
        {record.shared ? "Stop sharing" : "Share it"}
      </button>
      {error && <span className="ml-2 text-red-600">{error}</span>}
    </p>
  )
}
