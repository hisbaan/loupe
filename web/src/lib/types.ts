// Mirrors api/src/pulls and api/src/auth response shapes.

// Mirrors api/src/setup.
export type ClientConfig = {
  github_configured: boolean
  install_url: string | null
}

export type Me = {
  login: string
  avatar_url: string | null
}

export type GitRef = {
  ref: string
  sha: string
}

export type Pull = {
  number: number
  title: string
  body: string | null
  state: string
  draft: boolean | null
  html_url: string
  user: { login: string; avatar_url: string | null }
  base: GitRef
  head: GitRef
  /** Totals for the whole pull request, including files past the 3000 GitHub lists. */
  additions: number
  deletions: number
  changed_files: number
  commits: number
  /** ISO 8601. */
  created_at: string
  updated_at: string
  /** People and teams asked to review who haven't yet. */
  requested_reviewers: { login: string; avatar_url: string | null }[]
  requested_teams: { name: string }[]
  /** `color` is hex without `#`, chosen by whoever made the label. */
  labels: { name: string; color: string }[]
  /** Whether it merges cleanly; null until GitHub has worked it out, and once it's merged. */
  mergeable: boolean | null
}

export type PullFile = {
  filename: string
  previous_filename: string | null
  status: "added" | "removed" | "modified" | "renamed" | "copied" | "changed" | "unchanged"
  additions: number
  deletions: number
  patch: string | null
}

// Mirrors loupe_protocol::guide::HunkKind.
export type HunkKind =
  | "code"
  | "import_only"
  | "lockfile"
  | "generated"
  | "vendored"
  | "rename"
  | "whitespace_only"
  | "docs"
  | "test"
  | "config"

// Mirrors api/src/prepass.
export type HunkAnalysis = {
  id: string
  /** May be made up: the server splits some of GitHub's hunks into parts. */
  header: string
  /** The hunk's lines after its header, as `[start, end)` of the patch split after each newline. */
  patch_lines: [number, number]
  old_start: number
  old_lines: number
  new_start: number
  new_lines: number
  kind: HunkKind
  collapsible: boolean
  notes: string[]
}

export type FileAnalysis = {
  kind: HunkKind | null
  collapsible: boolean
  hunks: HunkAnalysis[]
}

export type AnalyzedFile = PullFile & {
  analysis: FileAnalysis
}

// Mirrors pulls::list.
export type PullReason = "review_requested" | "authored" | "maintainer"

export type PullSummary = {
  repo: string
  number: number
  title: string
  author: { login: string; avatar_url: string | null }
  draft: boolean
  updated_at: string
  html_url: string
  reasons: PullReason[]
  base_ref: string
  head_ref: string
  /** The head branch is in a fork, so it can't be part of a stack. */
  cross_repository: boolean
  additions: number
  deletions: number
}

export type PullListResponse = {
  pulls: PullSummary[]
  /** Some lookups failed, so pull requests may be missing. */
  partial: boolean
}

export type PullResponse = {
  pull: Pull
  files: AnalyzedFile[]
  truncated: boolean
}

// Mirrors api/src/pulls/stack.rs.
export type StackLayer = {
  number: number
  title: string
  state: "open" | "closed" | "merged"
  draft: boolean
}

export type Stack = {
  /** GitHub's stack number; null when worked out from branches. */
  number: number | null
  /** The branch the bottom layer targets. */
  base: string
  /** Bottom first. */
  layers: StackLayer[]
}

// Mirrors api/src/discussion. Timestamps are ISO 8601.
export type Actor = { login: string; avatar_url: string | null }

export type Connection<T> = { total_count: number; nodes: T[] }

export type DiscussionComment = {
  id: string
  body: string
  created_at: string
  url: string
  viewer_can_update: boolean
  viewer_can_delete: boolean
  /** null for deleted accounts. */
  author: Actor | null
  /** Review comments only: "PENDING" while in your unsubmitted review. */
  state: "PENDING" | "SUBMITTED" | null
}

export type SubmittedReview = {
  id: string
  state: "APPROVED" | "CHANGES_REQUESTED" | "COMMENTED" | "DISMISSED"
  body: string
  submitted_at: string | null
  url: string
  author: Actor | null
  comments: Connection<unknown>
}

export type ReviewThread = {
  id: string
  path: string
  /** The line in the current diff; null when outdated. */
  line: number | null
  start_line: number | null
  original_line: number | null
  diff_side: "LEFT" | "RIGHT"
  is_resolved: boolean
  is_outdated: boolean
  viewer_can_resolve: boolean
  viewer_can_unresolve: boolean
  viewer_can_reply: boolean
  comments: Connection<DiscussionComment>
}

export type Discussion = {
  head_sha: string
  viewer_did_author: boolean
  review_decision: "APPROVED" | "CHANGES_REQUESTED" | "REVIEW_REQUIRED" | null
  locked: boolean
  /** Your unsubmitted review, started here or on GitHub. */
  pending_review: { id: string; comments: number } | null
  /** Your latest submitted review. */
  viewer_review: { state: SubmittedReview["state"]; commit_sha: string | null } | null
  /** The conversation, oldest first. */
  comments: DiscussionComment[]
  /** Submitted reviews, oldest first. */
  reviews: SubmittedReview[]
  threads: ReviewThread[]
  /** GitHub had more than Loupe fetched. */
  truncated: boolean
}

export type ReviewEvent = "comment" | "approve" | "request_changes"

/** A new comment on a line range of the diff. */
export type LineCommentRequest = {
  head_sha: string
  path: string
  side: LineSide
  start_line: number
  end_line: number
  body: string
  /** Add to your pending review instead of posting now. */
  review: boolean
}

// Mirrors loupe_protocol::guide.
export type Attention = "read_closely" | "read" | "skim"

export type Diagram = {
  kind: string
  source: string
  caption: string | null
}

export type Section = {
  title: string
  attention: Attention
  /** Markdown, shown above the section's code. */
  overview: string
  /** In reading order; every hunk the pre-pass didn't collapse is in exactly one section. */
  hunk_ids: string[]
  diagram: Diagram | null
}

export type Severity = "blocker" | "major" | "minor" | "nit"
export type Category = "bug" | "security" | "performance" | "design" | "convention" | "test" | "question" | "suspicious"
export type LineSide = "new" | "old"

/** A problem or question pinned to lines inside one hunk. */
export type Finding = {
  id: string
  hunk_id: string
  path: string
  side: LineSide
  start_line: number
  end_line: number
  severity: Severity
  category: Category
  title: string
  /** Markdown. */
  body: string
  suggestion: string | null
}

/** A hunk the guide says needs no more than a glance, shown folded. */
export type MinorHunk = {
  hunk_id: string
  /** What it does, in a few words. */
  note: string
}

export type Guide = {
  schema_version: number
  /** Markdown overview. */
  summary: string
  /** Most important first. */
  sections: Section[]
  /** Hunks placed here instead of in a section. */
  minor: MinorHunk[]
  findings: Finding[]
  hunk_notes: Record<string, string>
  questions: string[]
}

// Mirrors api/src/guides/job.rs.
export type Effort = "quick" | "standard" | "thorough"

/** What every generation job is sent. */
export type JobRequest = {
  credential: Credential
  model: string
  effort: Effort
}

// Mirrors api/src/guides.
export type GuideRecord = {
  id: number
  model: string
  prompt_version: number
  base_sha: string
  head_sha: string
  created_at: number
  effort: Effort
  /** Repository files the model read. */
  files_read: string[]
  requested_by: { login: string; avatar_url: string | null }
  /** Covers the pull request's current base and head commits. */
  current: boolean
  trust: "mine" | "trusted" | "other"
  /** The viewer chose to see this requester's guides without being asked. */
  auto_load: boolean
  /** The pull request's author requested this guide to their own change. */
  requested_by_author: boolean
  updated_from: { login: string; head_sha: string } | null
  /** Who ran the model: Loupe, or the requester's own coding agent over MCP. */
  source: "loupe" | "agent"
  /** Agent guides start private to their requester; Loupe's are always shared. */
  shared: boolean
  guide: Guide
}

// Mirrors api/src/mcp/tokens.rs.
export type AgentToken = {
  id: number
  name: string
  created_at: number
  last_used_at: number | null
}

// Mirrors api/src/trust.
export type TrustedUser = {
  login: string
  auto_load: boolean
}

/** Progress events from a generation job (`api/src/guides/job.rs`). */
export type JobProgress<R> =
  | { type: "status"; message: string }
  | { type: "generating"; chars: number }
  | { type: "done"; record: R }
  | { type: "error"; message: string }

export type GuideProgress = JobProgress<GuideRecord>

// Mirrors api/src/notes: private notes for your coding agent, on lines or on
// part of a guide.
type AgentNoteBase = {
  id: number
  /** 1, 2, 3... among your notes on this pull request, never reused; what your agent calls it. */
  number: number
  /** The commit the lines refer to, or that the guide was written for. */
  head_sha: string
  body: string
  resolved: boolean
  /** Who resolved it: you, or your agent once it addressed it. */
  resolved_by: "user" | "agent" | null
  /** What your agent said it did, if it resolved the note. */
  resolution: string | null
  /** The head commit when it was last handed to your agent. */
  handed_off_sha: string | null
  handed_off_at: number | null
  created_at: number
  updated_at: number
}

export type LineAgentNote = AgentNoteBase & {
  path: string
  side: LineSide
  start_line: number
  end_line: number
  /** The hunk the lines were in; while it's still in the diff, so are they. */
  hunk_id: string | null
  /** The lines as the diff showed them. */
  snippet: string | null
  /** The guide finding it was accepted from. */
  finding_key: string | null
  guide_id: null
  guide_target: null
  quote: null
}

/** `summary`, `question:<n>` or `section:<n>` (0-based). */
export type GuideTarget = "summary" | `question:${number}` | `section:${number}`

export type GuideAgentNote = AgentNoteBase & {
  path: null
  side: null
  start_line: null
  end_line: null
  hunk_id: null
  snippet: null
  finding_key: null
  /** The guide it answers, while that exists. */
  guide_id: number | null
  guide_target: GuideTarget
  /** The text it answers, as the guide had it (a section's is its title, then its overview). */
  quote: string
}

export type AgentNote = LineAgentNote | GuideAgentNote

export type NewAgentNote = Pick<
  LineAgentNote,
  "path" | "side" | "start_line" | "end_line" | "head_sha" | "hunk_id" | "snippet" | "body" | "finding_key"
>

export type NewGuideNote = { guide_id: number; target: GuideTarget; body: string }

export type FindingDecision = "dismissed" | "github"

export type AgentNoteList = {
  /** Oldest first. */
  notes: AgentNote[]
  decisions: { finding_key: string; decision: FindingDecision }[]
}

// Mirrors api/src/inference::Credential: sent with each job, never stored.
export type Credential = { kind: "api_key"; token: string } | { kind: "chatgpt"; token: string }

// Mirrors loupe_protocol::siwc::Tokens.
export type ChatGptTokens = {
  access_token: string
  refresh_token: string | null
  id_token: string | null
  expires_at: number
  scope: string
}

// Mirrors api/src/vault. Binary fields are unpadded base64url.
export type VaultKeyRecord = {
  id: number
  kind: "passkey" | "passphrase"
  label: string
  credential_id: string | null
  salt: string
  iterations: number | null
  wrapped_key: string
  created_at: number
}

export type VaultRecord = {
  version: number
  ciphertext: string
  keys: VaultKeyRecord[]
}

export type NewVaultKey =
  | { kind: "passkey"; label: string; credential_id: string; salt: string; wrapped_key: string }
  | { kind: "passphrase"; label: string; salt: string; iterations: number; wrapped_key: string }
