import { cn } from "@/lib/utils"

const BLOCKS = 5

type DiffStatProps = {
  additions: number
  deletions: number
  /** Five blocks shaded by the share of added and removed lines. */
  blocks?: boolean
  className?: string
}

/** Lines added and removed, like GitHub's `+12 −3 ▪▪▪▪▫`. */
export function DiffStat({ additions, deletions, blocks = false, className }: DiffStatProps) {
  const total = additions + deletions
  // Rounded down, like GitHub, so a sliver of deletions doesn't take a whole block.
  const added = total ? Math.floor((additions / total) * BLOCKS) : 0
  const removed = total ? Math.floor((deletions / total) * BLOCKS) : 0
  return (
    <span
      className={cn("inline-flex items-center gap-1.5 font-medium tabular-nums", className)}
      title={`${additions.toLocaleString()} lines added, ${deletions.toLocaleString()} removed`}
    >
      <span className="text-green-700 dark:text-green-400">+{additions.toLocaleString()}</span>
      <span className="text-red-700 dark:text-red-400">−{deletions.toLocaleString()}</span>
      {blocks && (
        <span className="inline-flex gap-px" aria-hidden>
          {Array.from({ length: BLOCKS }, (_, i) => (
            <span
              key={i}
              className={cn(
                "size-2 rounded-[2px]",
                i < added
                  ? "bg-green-600 dark:bg-green-500"
                  : i < added + removed
                    ? "bg-red-600 dark:bg-red-500"
                    : "bg-neutral-300 dark:bg-neutral-700",
              )}
            />
          ))}
        </span>
      )}
    </span>
  )
}
