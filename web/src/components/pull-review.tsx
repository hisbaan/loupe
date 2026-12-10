import type { DiffLineAnnotation } from "@pierre/diffs"
import { useEffect, useState, type ReactNode } from "react"
import { AgentGuideHint } from "@/components/agent-guide-hint"
import { AgentNoteView } from "@/components/agent-note"
import { AgentPanel } from "@/components/agent-panel"
import { ChangeBreakdown } from "@/components/change-breakdown"
import { CommentComposer, type GitHubTarget } from "@/components/comment-composer"
import { FindingList, FindingNote } from "@/components/finding-note"
import { GenerateControls, type GenerateAction } from "@/components/generate-controls"
import { GuideList } from "@/components/guide-list"
import { GuideNoteTarget } from "@/components/guide-note"
import { GuideOffer } from "@/components/guide-offer"
import { GuideContents, GuideDiff } from "@/components/guide-sections"
import { GuideSummary } from "@/components/guide-summary"
import { HunkNote } from "@/components/hunk-note"
import { ReviewColumns } from "@/components/review-columns"
import { ThreadView, type DraftLineComment } from "@/components/review-thread"
import { noteClass } from "@/components/ui"
import { api } from "@/lib/api"
import { lineRange, threadPlacements, type DiscussionState } from "@/lib/discussion"
import {
  findingDraft,
  findingKey,
  findingStatus,
  hunkAt,
  isGuideNote,
  isLineNote,
  isPlaced,
  snippet,
  useAgentNotes,
  useDestination,
} from "@/lib/notes"
import { guideLayout } from "@/lib/guide-layout"
import { autoSelected, findingAnnotations, hunkNoteAnnotations, shortSha, updatableGuide } from "@/lib/guides"
import { githubFileUrl } from "@/lib/utils"
import type {
  AnalyzedFile,
  Finding,
  GuideRecord,
  GuideTarget,
  LineAgentNote,
  LineSide,
  PullResponse,
  ReviewThread,
} from "@/lib/types"

type PullReviewProps = {
  owner: string
  repo: string
  number: number
  pr: PullResponse
  discussion: DiscussionState
}

/** A comment being written: on lines you picked, or starting from a finding. */
type Draft = { range: DraftLineComment; body?: string; finding?: Finding }

type Note =
  | { kind: "note"; note: string }
  | { kind: "finding"; finding: Finding }
  | { kind: "thread"; thread: ReviewThread }
  | { kind: "agent"; agentNote: LineAgentNote }
  | { kind: "draft"; draft: Draft }
/** @pierre/diffs distributes over union metadata types, so wrap the union. */
type Annotated = { note: Note }

const diffSide = (side: LineSide) => (side === "old" ? ("deletions" as const) : ("additions" as const))

/**
 * Reviewing the pull request: the generated guide, GitHub's threads, and your
 * private notes for your coding agent, in one diff. Each new comment goes to
 * GitHub or to your agent; the choice sticks per pull request.
 */
export function PullReview({ owner, repo, number, pr, discussion }: PullReviewProps) {
  const { pull, files } = pr
  const [draft, setDraft] = useState<Draft | null>(null)
  const [guides, setGuides] = useState<GuideRecord[]>([])
  // null: nothing chosen yet, so fall back to the automatic choice.
  const [selectedId, setSelectedId] = useState<number | null>(null)
  const [offerDismissed, setOfferDismissed] = useState(false)
  const notes = useAgentNotes(owner, repo, number)
  const loaded = discussion.discussion
  // Your own pull request starts with notes for your agent; others' with GitHub.
  const [destination, setDestination] = useDestination(
    owner,
    repo,
    number,
    (loaded?.viewer_did_author ?? pull.draft) ? "agent" : "github",
  )

  useEffect(() => {
    let cancelled = false
    const load = () =>
      api.guides(owner, repo, number).then((r) => {
        if (!cancelled && r.ok) setGuides(r.data.guides)
      })
    load()
    // Coding agents submit guides from elsewhere; pick them up on coming back.
    window.addEventListener("focus", load)
    return () => {
      cancelled = true
      window.removeEventListener("focus", load)
    }
  }, [owner, repo, number])

  const record = guides.find((r) => r.id === selectedId) ?? autoSelected(guides)
  // Offer the best remaining guide: current before earlier commits, then
  // trusted before others (the list is already newest first).
  const offer =
    record || offerDismissed
      ? null
      : ([...guides].sort((a, b) => Number(b.current) - Number(a.current) || trustRank(a) - trustRank(b))[0] ?? null)

  async function setShared(id: number, shared: boolean) {
    const result = await api.setGuideShared(owner, repo, number, id, shared)
    if (!result.ok) return result.error
    setGuides((rs) => rs.map((r) => (r.id === id ? { ...r, shared } : r)))
    return null
  }

  function addGuide(added: GuideRecord) {
    setGuides((rs) => [added, ...rs.filter((r) => r.id !== added.id)])
    setSelectedId(added.id)
  }

  // A finding's (or note's) line numbers only hold while its hunk is unchanged.
  const hunkIds = new Set(files.flatMap((f) => f.analysis.hunks.map((h) => h.id)))
  const findings = record?.guide.findings.filter((f) => hunkIds.has(f.hunk_id)) ?? []
  // Accepted findings show as the note or thread they became, or as the draft
  // they're becoming. By key: reloading guides (on focus) makes new objects.
  const draftKey = draft?.finding ? findingKey(draft.finding) : null
  const shownFindings = findings.filter((f) => {
    const status = findingStatus(notes, f)
    return (status === "pending" || status === "dismissed") && findingKey(f) !== draftKey
  })
  const placedNotes = notes.notes.filter(isLineNote).filter((n) => isPlaced(n, hunkIds, pull.head.sha))

  const generate =
    (basedOn?: number): GenerateAction["run"] =>
    (job, onProgress) =>
      api.generateGuide(owner, repo, number, { ...job, based_on: basedOn }, (progress) => {
        if (progress.type === "done") addGuide(progress.record)
        onProgress(progress)
      })
  // GitHub comments need the diff on screen to be the pull request's current one.
  const canComment = loaded != null && loaded.head_sha === pull.head.sha

  function annotationsFor(file: AnalyzedFile): DiffLineAnnotation<Annotated>[] {
    const wrap = (note: Note): Annotated => ({ note })
    return [
      ...hunkNoteAnnotations(file, record?.guide).map((a) => ({ ...a, metadata: wrap({ kind: "note", note: a.metadata }) })),
      ...findingAnnotations(shownFindings, file.filename).map((a) => ({
        ...a,
        metadata: wrap({ kind: "finding", finding: a.metadata }),
      })),
      ...(canComment
        ? threadPlacements(loaded.threads, file.filename).map(({ side, lineNumber, thread }) => ({
            side,
            lineNumber,
            metadata: wrap({ kind: "thread", thread }),
          }))
        : []),
      ...placedNotes
        .filter((n) => n.path === file.filename)
        .map((n) => ({ side: diffSide(n.side), lineNumber: n.end_line, metadata: wrap({ kind: "agent", agentNote: n }) })),
      ...(draft?.range.path === file.filename
        ? [{ side: diffSide(draft.range.side), lineNumber: draft.range.end_line, metadata: wrap({ kind: "draft", draft }) }]
        : []),
    ]
  }

  async function postComment(target: DraftLineComment, body: string, review: boolean, finding?: Finding) {
    const failed = await discussion.write(() =>
      api.addLineComment(owner, repo, number, { ...target, head_sha: pull.head.sha, body, review }),
    )
    if (failed != null) return failed
    setDraft(null)
    return finding ? notes.decide(findingKey(finding), "github") : null
  }

  async function addNote(target: DraftLineComment, body: string, finding?: Finding) {
    const file = files.find((f) => f.filename === target.path)
    const failed = await notes.add({
      ...target,
      head_sha: pull.head.sha,
      hunk_id: (file && hunkAt(file, target.side, target.start_line)?.id) ?? null,
      snippet: snippet(file, target.side, target.start_line, target.end_line),
      body,
      finding_key: finding ? findingKey(finding) : null,
    })
    if (failed == null) setDraft(null)
    return failed
  }

  /** Into your pending GitHub review, then out of your notes. */
  async function moveToGitHub(note: LineAgentNote) {
    const { path, side, start_line, end_line } = note
    const failed = await discussion.write(() =>
      api.addLineComment(owner, repo, number, {
        path,
        side,
        start_line,
        end_line,
        head_sha: pull.head.sha,
        body: note.body,
        review: true,
      }),
    )
    if (failed != null) return failed
    if (note.finding_key) await notes.decide(note.finding_key, "github")
    return notes.remove(note.id)
  }

  /** Part of the guide on screen, with your notes on it and a way to add one. */
  function guideNoteTarget(target: GuideTarget, content: ReactNode) {
    if (!record) return content
    const question = target.startsWith("question:")
    return (
      <GuideNoteTarget
        notes={notes.notes.filter(isGuideNote).filter((n) => n.guide_id === record.id && n.guide_target === target)}
        label={question ? "Answer for your agent" : "Note for your agent"}
        placeholder={question ? "Your answer, for your agent" : "What should your agent know about this?"}
        baseUrl={pull.html_url}
        state={notes}
        add={(body) => notes.addOnGuide({ guide_id: record.id, target, body })}
      >
        {content}
      </GuideNoteTarget>
    )
  }

  const github = (target: Draft): GitHubTarget =>
    canComment
      ? {
          available: true,
          pendingReview: loaded.pending_review != null,
          post: (body, review) => postComment(target.range, body, review, target.finding),
        }
      : {
          available: false,
          reason: loaded
            ? "New commits were pushed since this page loaded, so GitHub comments are paused until you load them."
            : "Loading the pull request's comments from GitHub…",
        }

  function renderNote({ note }: Annotated) {
    switch (note.kind) {
      case "note":
        return <HunkNote note={note.note} baseUrl={pull.html_url} />
      case "finding": {
        const { finding } = note
        const key = findingKey(finding)
        return (
          <FindingNote
            finding={finding}
            baseUrl={pull.html_url}
            actions={{
              status: findingStatus(notes, finding),
              onAccept: () =>
                setDraft({
                  range: { path: finding.path, side: finding.side, start_line: finding.start_line, end_line: finding.end_line },
                  body: findingDraft(finding),
                  finding,
                }),
              onDismiss: () => notes.decide(key, "dismissed"),
              onRestore: () => notes.decide(key, null),
            }}
          />
        )
      }
      case "thread":
        return <ThreadView thread={note.thread} write={discussion.write} className={noteClass} />
      case "agent": {
        const { agentNote } = note
        return (
          <AgentNoteView
            note={agentNote}
            baseUrl={pull.html_url}
            update={(change) => notes.update(agentNote.id, change)}
            remove={() => notes.remove(agentNote.id)}
            moveToGitHub={canComment && !agentNote.resolved ? () => moveToGitHub(agentNote) : undefined}
          />
        )
      }
      case "draft": {
        const { range, body, finding } = note.draft
        return (
          <CommentComposer
            // A new draft starts from its own text.
            key={`${range.path}:${range.side}:${range.start_line}-${range.end_line}:${finding?.id ?? ""}`}
            draft={range}
            initialBody={body}
            destination={destination}
            onDestination={setDestination}
            github={github(note.draft)}
            addNote={(text) => addNote(range, text, finding)}
            onCancel={() => setDraft(null)}
          />
        )
      }
    }
  }

  const layout = guideLayout(record?.guide ?? null, files)
  const hasMine = guides.some((r) => r.current && r.trust === "mine")
  const updateFrom = updatableGuide(guides)
  // Your guide to the latest commit is still good; generating again only makes
  // sense once new commits make it stale.
  const actions: GenerateAction[] = []
  if (!hasMine) {
    const stale = guides.some((r) => r.trust === "mine")
    actions.push({ label: stale ? "Regenerate guide" : "Generate guide", run: generate() })
  }
  if (updateFrom) {
    actions.push({
      label: `Update ${updateFrom.trust === "mine" ? "your" : `@${updateFrom.requested_by.login}'s`} guide to ${shortSha(updateFrom.head_sha)}`,
      title: "Keeps findings and notes on unchanged hunks and covers only what's new",
      secondary: true,
      run: generate(updateFrom.id),
    })
  }

  return (
    <ReviewColumns
      aside={
        <>
          {actions.length > 0 && <GenerateControls actions={actions} />}
          {!hasMine && <AgentGuideHint pullUrl={pull.html_url} />}
          <AgentPanel
            repo={repo}
            pull={pull}
            files={files}
            guideId={record?.id ?? null}
            state={notes}
            threads={loaded?.threads ?? []}
          />
          <ChangeBreakdown guide={record?.guide ?? null} layout={layout} />
          {record && <GuideContents guide={record.guide} layout={layout} />}
          {record && <FindingList findings={findings} statusOf={(f) => findingStatus(notes, f)} empty="No findings." />}
          {guides.length > 1 && (
            <GuideList guides={guides} selectedId={record?.id ?? null} onSelect={(r) => setSelectedId(r.id)} />
          )}
        </>
      }
    >
      {offer && (
        <GuideOffer
          record={offer}
          files={files}
          onUse={() => setSelectedId(offer.id)}
          onDismiss={() => setOfferDismissed(true)}
        />
      )}
      {record && (
        <GuideSummary
          record={record}
          files={files}
          baseUrl={pull.html_url}
          setShared={(shared) => setShared(record.id, shared)}
          noteTarget={guideNoteTarget}
        />
      )}
      {!record && !offer && (
        <p className="mb-6 text-sm text-neutral-500">
          Comment on any line with the + beside it: on GitHub, or as a private note for your coding agent.
        </p>
      )}
      <GuideDiff
        guide={record?.guide ?? null}
        layout={layout}
        baseUrl={pull.html_url}
        sectionNoteTarget={(index, content) => guideNoteTarget(`section:${index}`, content)}
        annotationsFor={annotationsFor}
        renderAnnotation={renderNote}
        onAddComment={(file, range) => setDraft({ range: { path: file.filename, ...lineRange(range) } })}
        githubUrl={(file) => githubFileUrl(pull, file)}
      />
    </ReviewColumns>
  )
}

const trustRank = (r: GuideRecord) => ({ mine: 0, trusted: 1, other: 2 })[r.trust]
