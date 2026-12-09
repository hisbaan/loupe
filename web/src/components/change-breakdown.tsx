import { DiffStat } from "@/components/diff-stat"
import type { GuideLayout } from "@/lib/guide-layout"
import { slicesStat, sumStats, type LineStat } from "@/lib/patch"
import { cn } from "@/lib/utils"
import type { Attention, Guide } from "@/lib/types"

type Row = { key: string; label: string; stat: LineStat; color: string }

const ATTENTION: { attention: Attention; label: string; color: string }[] = [
  { attention: "read_closely", label: "Read closely", color: "bg-red-500 dark:bg-red-400" },
  { attention: "read", label: "Read", color: "bg-blue-500 dark:bg-blue-400" },
  { attention: "skim", label: "Skim", color: "bg-neutral-400 dark:bg-neutral-500" },
]

const lines = (s: LineStat) => s.additions + s.deletions

/**
 * How many of the changed lines need reading: by how closely the guide says
 * to read them, or without a guide, what's left once minor changes are folded.
 */
export function ChangeBreakdown({ guide, layout }: { guide: Guide | null; layout: GuideLayout }) {
  const rest = slicesStat(layout.rest)
  const minor = slicesStat(layout.collapsed.flatMap((g) => g.slices))
  const rows: Row[] = guide
    ? [
        ...ATTENTION.map(({ attention, label, color }) => ({
          key: attention,
          label,
          color,
          stat: sumStats(layout.sections.filter((s) => s.section.attention === attention).map((s) => slicesStat(s.slices))),
        })),
        { key: "rest", label: "Not in this guide", color: "bg-amber-400 dark:bg-amber-500", stat: rest },
      ]
    : [{ key: "review", label: "To review", color: "bg-blue-500 dark:bg-blue-400", stat: rest }]
  rows.push({ key: "minor", label: "Minor changes", color: "bg-neutral-200 dark:bg-neutral-800", stat: minor })
  const shown = rows.filter((r) => lines(r.stat) > 0)
  const total = shown.reduce((n, r) => n + lines(r.stat), 0)
  if (total === 0) return null

  return (
    <section className="flex flex-col gap-2">
      <h2 className="text-xs font-medium tracking-wide text-neutral-500 uppercase">Lines changed</h2>
      <div className="flex h-2 overflow-hidden rounded-full" aria-hidden>
        {shown.map((r) => (
          <span key={r.key} className={r.color} style={{ width: `${(lines(r.stat) / total) * 100}%` }} />
        ))}
      </div>
      <ul className="flex flex-col gap-1 text-sm">
        {shown.map((r) => (
          <li key={r.key} className="flex items-center gap-2">
            <span className={cn("size-2 shrink-0 rounded-full", r.color)} aria-hidden />
            <span className="flex-1">{r.label}</span>
            <DiffStat {...r.stat} className="text-xs" />
          </li>
        ))}
      </ul>
    </section>
  )
}
