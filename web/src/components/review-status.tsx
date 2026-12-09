import { cn, plural } from "@/lib/utils"
import type { Discussion, Pull } from "@/lib/types"

const chipClass = "rounded px-1.5 py-0.5 text-xs font-medium whitespace-nowrap"
const neutral = "bg-neutral-200 text-neutral-700 dark:bg-neutral-800 dark:text-neutral-300"
const green = "bg-green-100 text-green-800 dark:bg-green-950 dark:text-green-300"
const red = "bg-red-100 text-red-800 dark:bg-red-950 dark:text-red-300"
const amber = "bg-amber-100 text-amber-800 dark:bg-amber-950 dark:text-amber-300"

const DECISIONS: Record<NonNullable<Discussion["review_decision"]>, { label: string; style: string }> = {
  APPROVED: { label: "Approved", style: green },
  CHANGES_REQUESTED: { label: "Changes requested", style: red },
  REVIEW_REQUIRED: { label: "Review required", style: neutral },
}

const EARLIER: Partial<Record<string, string>> = {
  APPROVED: "You approved an earlier commit",
  CHANGES_REQUESTED: "You requested changes on an earlier commit",
}

type ReviewStatusProps = {
  pull: Pull
  /** null while it loads. */
  discussion: Discussion | null
  onShowConversation: () => void
}

/**
 * Where the review stands: conflicts, its decision on GitHub, open threads,
 * whether your own review is out of date, and who's still asked to review.
 */
export function ReviewStatus({ pull, discussion, onShowConversation }: ReviewStatusProps) {
  const conflicts = pull.state === "open" && pull.mergeable === false
  const decision = discussion?.review_decision && DECISIONS[discussion.review_decision]
  const unresolved = discussion?.threads.filter((t) => !t.is_resolved).length ?? 0
  const mine = discussion?.viewer_review
  const earlier = mine?.commit_sha && mine.commit_sha !== pull.head.sha ? EARLIER[mine.state] : undefined
  const reviewers = [...pull.requested_reviewers.map((r) => r.login), ...pull.requested_teams.map((t) => t.name)]
  if (!conflicts && !decision && unresolved === 0 && !earlier && reviewers.length === 0) return null

  return (
    <div className="mt-2 flex flex-wrap items-center gap-2">
      {conflicts && <span className={cn(chipClass, red)}>Conflicts with {pull.base.ref}</span>}
      {decision && <span className={cn(chipClass, decision.style)}>{decision.label}</span>}
      {unresolved > 0 && (
        <button type="button" onClick={onShowConversation} className={cn(chipClass, neutral, "hover:underline")}>
          {plural(unresolved, "unresolved thread")}
        </button>
      )}
      {earlier && (
        <span className={cn(chipClass, amber)} title="New commits were pushed since your last review">
          {earlier}
        </span>
      )}
      {reviewers.length > 0 && (
        <span className="text-xs text-neutral-500">Waiting on {reviewers.join(", ")}</span>
      )}
    </div>
  )
}
