import { useCallback, useEffect, useState } from "react"
import { Conversation } from "@/components/conversation"
import { DiffStat } from "@/components/diff-stat"
import { Layout } from "@/components/layout"
import { PullReview } from "@/components/pull-review"
import { ReviewPanel } from "@/components/review-panel"
import { ReviewStatus } from "@/components/review-status"
import { StackNav } from "@/components/stack-nav"
import { linkButtonClass, secondaryButtonClass } from "@/components/ui"
import { api, type ApiResult } from "@/lib/api"
import { useDiscussion } from "@/lib/discussion"
import { cn, plural, scrollAndHold, timeAgo } from "@/lib/utils"
import type { Pull, PullResponse, ReviewThread } from "@/lib/types"

type PullPageProps = {
  owner: string
  repo: string
  number: number
}

type Mode = "review" | "conversation"

export function PullPage({ owner, repo, number }: PullPageProps) {
  const [result, setResult] = useState<ApiResult<PullResponse> | null>(null)
  const [mode, setMode] = useState<Mode>("review")
  const [installUrl, setInstallUrl] = useState<string | null>(null)
  const [markingReady, setMarkingReady] = useState(false)
  const [readyError, setReadyError] = useState<string | null>(null)
  const discussion = useDiscussion(owner, repo, number)

  const load = useCallback(() => api.pull(owner, repo, number), [owner, repo, number])

  useEffect(() => {
    let cancelled = false
    load().then((r) => {
      if (!cancelled) setResult(r)
    })
    api.config().then((r) => {
      if (!cancelled && r.ok) setInstallUrl(r.data.install_url)
    })
    return () => {
      cancelled = true
    }
  }, [load])

  const fallbackTitle = `#${number} · ${owner}/${repo}`
  if (!result) return <Layout title={fallbackTitle}>Loading…</Layout>
  if (!result.ok) {
    if (result.status === 404) {
      return (
        <Layout title={fallbackTitle}>
          <p>Pull request not found, or you don't have access to it.</p>
          <p className="mt-2 text-sm text-neutral-500">
            For a private repository, Loupe's GitHub App also has to be installed on the account or organization that
            owns it.
            {installUrl && (
              <>
                {" "}
                <a href={installUrl} target="_blank" rel="noreferrer" className="text-blue-600 hover:underline dark:text-blue-400">
                  Install it
                </a>
                .
              </>
            )}
          </p>
        </Layout>
      )
    }
    return <Layout title={fallbackTitle}>{result.status === 401 ? "Sign in to view this pull request." : result.error}</Layout>
  }

  const { pull, files, truncated } = result.data
  const collapsedFiles = files.filter((f) => f.analysis.collapsible).length
  const loaded = discussion.discussion
  // Pushed to since this page loaded: comments would land on lines that moved.
  const stale = loaded != null && loaded.head_sha !== pull.head.sha
  const conversationCount = loaded ? loaded.comments.length + loaded.reviews.length + loaded.threads.length : null

  async function loadNewCommits() {
    // In-app, not a page load, which would reload everything.
    setResult(await load())
    await discussion.reload()
  }

  async function markReady() {
    if (!window.confirm("Mark this pull request ready for review? Reviewers will be notified.")) return
    setMarkingReady(true)
    const failed = await discussion.write(() => api.markReady(owner, repo, number, pull.head.sha))
    setMarkingReady(false)
    setReadyError(failed)
    if (failed == null) setResult(await load())
  }

  function showThread(thread: ReviewThread) {
    setMode("review")
    // The thread once the diff renders it, its file until then (or for good if
    // it's outdated), held in place while the review loads above it.
    scrollAndHold(
      () =>
        document.querySelector(`[data-thread="${CSS.escape(thread.id)}"]`) ??
        document.querySelector(`[data-file="${CSS.escape(thread.path)}"]`),
    )
  }

  const tab = (value: Mode, label: string) => (
    <button
      type="button"
      onClick={() => setMode(value)}
      className={cn(
        "border-b-2 px-1 pb-2 text-sm",
        mode === value
          ? "border-neutral-900 font-medium dark:border-neutral-100"
          : "border-transparent text-neutral-500 hover:text-neutral-900 dark:hover:text-neutral-100",
      )}
    >
      {label}
    </button>
  )

  return (
    <Layout title={`#${pull.number} ${pull.title} · ${owner}/${repo}`} wide>
      <div className="mb-6">
        {/* On a phone the actions go below the title so it gets the whole width; right-aligned so the review
            panel, which opens from the button's right edge, stays on screen. */}
        <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:gap-4">
          <div className="min-w-0 flex-1">
            <p className="text-sm wrap-anywhere text-neutral-500">
              {owner}/{repo} #{pull.number} · {pull.user.login} wants to merge {pull.head.ref} into {pull.base.ref}
              {pull.draft && " · draft"}
              {pull.state !== "open" && ` · ${pull.state}`}
              {pull.created_at && ` · opened ${timeAgo(Date.parse(pull.created_at) / 1000)}`}
              {pull.updated_at && `, updated ${timeAgo(Date.parse(pull.updated_at) / 1000)}`}
            </p>
            <h1 className="mt-1 text-xl font-semibold wrap-break-word sm:text-2xl">{pull.title}</h1>
            <Labels labels={pull.labels} />
          </div>
          <div className="flex shrink-0 flex-wrap items-center justify-end gap-3 text-sm">
            <a
              href={pull.html_url}
              target="_blank"
              rel="noreferrer"
              className="text-neutral-500 hover:text-neutral-900 dark:hover:text-neutral-100"
            >
              Open on GitHub ↗
            </a>
            {pull.draft && pull.state === "open" && loaded?.viewer_did_author && (
              <button
                type="button"
                disabled={stale || markingReady}
                onClick={markReady}
                title="Take this pull request out of draft so it can be reviewed and merged"
                className={secondaryButtonClass}
              >
                Ready for review
              </button>
            )}
            <ReviewPanel owner={owner} repo={repo} pull={pull} state={discussion} />
          </div>
        </div>
        <p className="mt-2 flex flex-wrap items-center gap-x-2 text-sm text-neutral-500">
          <span>{plural(pull.changed_files, "file")} changed</span>
          <span>·</span>
          <span>{plural(pull.commits, "commit")}</span>
          <span>·</span>
          <DiffStat additions={pull.additions} deletions={pull.deletions} blocks />
          {collapsedFiles > 0 && (
            <>
              <span>·</span>
              <span>{collapsedFiles} collapsed</span>
            </>
          )}
        </p>
        <ReviewStatus pull={pull} discussion={loaded} onShowConversation={() => setMode("conversation")} />
        {truncated && <p className="mt-2 text-sm text-amber-600">GitHub only returns the first 3000 files of this pull request.</p>}
        {stale && (
          <p className="mt-2 text-sm text-amber-600">
            New commits were pushed since this page loaded, so comments and reviews are paused.{" "}
            <button type="button" onClick={loadNewCommits} className={linkButtonClass}>
              Load them
            </button>
          </p>
        )}
        {readyError && <p className="mt-2 text-sm text-red-600">Couldn't mark it ready for review: {readyError}</p>}
        {discussion.error && !loaded && (
          <p className="mt-2 text-sm text-red-600">Couldn't load comments from GitHub: {discussion.error}</p>
        )}
        <StackNav owner={owner} repo={repo} number={number} />
        <div className="mt-4 flex gap-6 border-b border-neutral-200 dark:border-neutral-800">
          {tab("review", "Review")}
          {tab("conversation", conversationCount ? `Conversation (${conversationCount})` : "Conversation")}
        </div>
      </div>

      {/* Keyed by head commit so loading new commits refetches which guides are current. */}
      {mode === "review" && (
        <PullReview key={pull.head.sha} owner={owner} repo={repo} number={number} pr={result.data} discussion={discussion} />
      )}
      {mode === "conversation" && (
        <Conversation owner={owner} repo={repo} pull={pull} state={discussion} onShowThread={showThread} />
      )}
    </Layout>
  )
}

/** The label's own colour only if it's plain hex: whoever made the label chose it. */
const labelColor = (color: string) => (/^[0-9a-f]{6}$/i.test(color) ? `#${color}` : undefined)

function Labels({ labels }: { labels: Pull["labels"] }) {
  if (labels.length === 0) return null
  return (
    <ul className="mt-2 flex flex-wrap gap-1.5">
      {labels.map((label) => (
        <li
          key={label.name}
          className="flex items-center gap-1.5 rounded-full border border-neutral-300 px-2 py-0.5 text-xs dark:border-neutral-700"
        >
          <span
            aria-hidden
            className="size-2 rounded-full bg-neutral-400"
            style={{ backgroundColor: labelColor(label.color) }}
          />
          {label.name}
        </li>
      ))}
    </ul>
  )
}
