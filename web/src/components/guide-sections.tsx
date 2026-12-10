import type { ReactNode } from "react"
import { AttentionBadge } from "@/components/attention-badge"
import { DiffColumn, type DiffColumnProps, type DiffGroup } from "@/components/diff-column"
import { DiffStat } from "@/components/diff-stat"
import { Markdown } from "@/components/markdown"
import { MermaidDiagram } from "@/components/mermaid-diagram"
import { useSidebarNavigate } from "@/lib/sidebar"
import type { GuideLayout, SectionLayout } from "@/lib/guide-layout"
import { slicesStat } from "@/lib/patch"
import { plural, sectionAnchor } from "@/lib/utils"
import type { Guide } from "@/lib/types"

/** Changes no section places. */
const REST_ANCHOR = "not-in-guide"

function findingCount(guide: Guide, layout: SectionLayout) {
  const hunks = new Set(layout.section.hunk_ids)
  return guide.findings.filter((f) => hunks.has(f.hunk_id)).length
}

type SectionHeaderProps = {
  layout: SectionLayout
  guide: Guide
  /** Where relative links in the text would resolve; links are shown as text. */
  baseUrl: string
  /** The section's overview, with your notes for your agent on it and a way to add one. */
  noteTarget?: (content: ReactNode) => ReactNode
}

/** A section's title and prose, above its code. */
function SectionHeader({ layout, guide, baseUrl, noteTarget }: SectionHeaderProps) {
  const { section, index, slices } = layout
  const findings = findingCount(guide, layout)
  return (
    <header className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <h2 className="text-lg font-semibold">
          <span className="mr-2 text-neutral-400">{index + 1}</span>
          {section.title}
        </h2>
        <AttentionBadge attention={section.attention} />
        <span className="text-xs text-neutral-500">
          {plural(slices.length, "file")}
          {findings > 0 && ` · ${plural(findings, "finding")}`}
        </span>
      </div>
      {(noteTarget ?? ((content: ReactNode) => content))(
        <Markdown baseUrl={baseUrl} links={false} className="text-sm text-neutral-700 dark:text-neutral-300">
          {section.overview}
        </Markdown>,
      )}
      {section.diagram && (
        <MermaidDiagram source={section.diagram.source} caption={section.diagram.caption} title={section.title} />
      )}
    </header>
  )
}

type GuideDiffProps<T> = Omit<DiffColumnProps<T>, "groups" | "collapsed"> & {
  guide: Guide | null
  layout: GuideLayout
  /** Where relative links in model text would resolve; links are shown as text. */
  baseUrl: string
  /** A section's overview (by index), with your notes for your agent on it and a way to add one. */
  sectionNoteTarget?: (index: number, content: ReactNode) => ReactNode
}

/** The diff laid out by a guide: its sections, whatever they leave out, then what the pre-pass collapsed. */
export function GuideDiff<T>({ guide, layout, baseUrl, sectionNoteTarget, ...props }: GuideDiffProps<T>) {
  return (
    <DiffColumn groups={groups(guide, layout, baseUrl, sectionNoteTarget)} collapsed={layout.collapsed} {...props} />
  )
}

function groups(
  guide: Guide | null,
  layout: GuideLayout,
  baseUrl: string,
  sectionNoteTarget?: (index: number, content: ReactNode) => ReactNode,
): DiffGroup[] {
  const groups: DiffGroup[] = guide
    ? layout.sections.map((s) => ({
        key: `section-${s.index}`,
        id: sectionAnchor(s.index),
        header: (
          <SectionHeader
            layout={s}
            guide={guide}
            baseUrl={baseUrl}
            noteTarget={sectionNoteTarget && ((content) => sectionNoteTarget(s.index, content))}
          />
        ),
        slices: s.slices,
      }))
    : []
  if (layout.rest.length > 0) {
    groups.push({
      key: "rest",
      id: REST_ANCHOR,
      header: guide ? (
        <header>
          <h2 className="text-lg font-semibold">Not in this guide</h2>
          <p className="text-sm text-neutral-500">
            Changes the guide doesn't cover, usually because they're newer than it.
          </p>
        </header>
      ) : undefined,
      slices: layout.rest,
    })
  }
  return groups
}

/** The sidebar's table of contents: each section with how closely to read it. */
export function GuideContents({ guide, layout }: { guide: Guide; layout: GuideLayout }) {
  const navigate = useSidebarNavigate()
  const go = (id: string) => {
    navigate()
    document.getElementById(id)?.scrollIntoView({ behavior: "smooth", block: "start" })
  }
  return (
    <nav className="flex flex-col gap-1">
      <h2 className="text-xs font-medium tracking-wide text-neutral-500 uppercase">Sections</h2>
      <ol className="flex flex-col gap-1">
        {layout.sections.map((s) => {
          const findings = findingCount(guide, s)
          return (
            <li key={s.index}>
              <button
                type="button"
                onClick={() => go(sectionAnchor(s.index))}
                className="flex w-full flex-col gap-1 rounded-md p-2 text-left text-sm hover:bg-neutral-100 dark:hover:bg-neutral-900"
              >
                <span className="flex items-start gap-2 font-medium">
                  <span className="text-neutral-400">{s.index + 1}</span>
                  <span className="flex-1">{s.section.title}</span>
                </span>
                <span className="flex items-center gap-2 pl-5 text-xs text-neutral-500">
                  <AttentionBadge attention={s.section.attention} />
                  <DiffStat {...slicesStat(s.slices)} className="font-normal" />
                  {findings > 0 && plural(findings, "finding")}
                </span>
              </button>
            </li>
          )
        })}
      </ol>
      {layout.rest.length > 0 && (
        <button
          type="button"
          onClick={() => go(REST_ANCHOR)}
          className="rounded-md p-2 text-left text-sm text-neutral-500 hover:bg-neutral-100 dark:hover:bg-neutral-900"
        >
          Not in this guide ({plural(layout.rest.length, "file")})
        </button>
      )}
    </nav>
  )
}
