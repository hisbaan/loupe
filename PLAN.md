# Loupe: plan

AI-guided GitHub pull request review. Surfaces what matters (business logic, routing, algorithms) and collapses what doesn't (imports, lockfiles, generated code). Self-hosted: one server binary plus SQLite in Docker, light enough for a homelab that is also a gaming PC.

## Architecture

```
Browser (web/: React + @pierre/diffs)
  │  passkey (WebAuthn PRF) unlocks the inference vault locally
  │  sends a short-lived access token with each guide job
  ▼
loupe-api (api/: axum + SQLite)
  ├─ GitHub App sign-in; all GitHub calls use the requesting user's token
  ├─ deterministic pre-pass (hunk kinds)
  ├─ LLM orchestration over the Responses API (no hosted tools)
  │    └─ read-only tools: list_files / read_file / grep via GitHub API at pinned SHAs
  ├─ guide cache + provenance, access-checked on read
  └─ encrypted vault blobs (server cannot decrypt)

loupe-gateway (gateway/, runs on the user's machine)
  └─ Sign in with ChatGPT: PKCE + 127.0.0.1 loopback → /connect#<tokens> → browser vault
```

### Why the server runs inference but holds no credentials
- The server makes the model call itself, so cached guides are real model output and clients can't forge them. The exception is agent guides (milestone 13), which are submitted by the user's own coding agent and are labelled, private by default, and only ever shown to people who trust the submitter.
- The browser holds the refresh token (in the vault) and sends only the 1-hour access token per job. Refreshes currently go through a server relay (the refresh token is seen in transit, never stored) because CORS on `auth.openai.com` is untested.

### No sandbox needed
The model can't execute anything: the server gets text back and validates it against a schema. Tools are Rust functions doing GitHub API GETs. The repo, SHAs and user token are bound by the job and aren't tool arguments, so a prompt injection can't read a different repo into a shared cache. If shell-capable agents are ever wanted, they don't run on this host (that would need a per-job Firecracker VM).

### Remaining threat: prompt injection in PR content
- The model is trusted to judge importance, including which hunks are minor; the instructions tell it not to let PR content lower its assessment. Who can see a guide is up to trust, not the model.
- Coverage: a guide must place every hunk id, in a section or as minor (`Guide::missing_hunks`); a minor hunk can't carry a finding.
- Minor is never hidden: it's folded, one click from the code.
- Provenance: who requested a guide, model, prompt version and custom instructions are stored and shown. Guides requested by the PR author get a badge.

## Code access (no clones)
| Need | API |
|---|---|
| Diff | `GET /pulls/{n}/files` (3000-file cap; fetch blobs and diff locally when `patch` is missing) |
| Tree | `GET /git/trees/{sha}?recursive=1` (includes blob SHAs) |
| File | `GET /git/blobs/{sha}` or `/contents/{path}?ref=` |
| Batch | GraphQL `object(expression: "<sha>:<path>")` with aliases |

Blobs are immutable, so they're cached forever by `(repo_id, blob_sha)`, still behind access checks. No GitHub code search exists for PR heads: `grep` runs in-process (Rust `regex`, linear time) over a capped set of fetched files. Per-guide budgets: ~30 tool calls, byte and line caps. SIWC has no `previous_response_id` over HTTP, so the server resends the conversation each round; keep tool output trimmed.

## Guide schema
What the model writes is a **guide**: it helps a person review the pull request. A **review** is what that person does and submits to GitHub.

`crates/protocol/src/guide.rs`: a markdown overview; sections that group hunks by what they do (not by file), ordered by importance, each with an attention level (read closely / read / skim), prose shown above its code and an optional mermaid diagram; findings pinned to line ranges inside a hunk, with severity and category; optional short hunk notes; questions for the author. Every reviewable hunk must be in exactly one section. Versioned; cache keys include `SCHEMA_VERSION`.

Cache keys:
- Whole guide: `(repo_id, pr, base_sha, head_sha, model, prompt_version, schema_version, instructions_hash)`
- Per file: `(repo_id, patch_hash, model, prompt_version)`, for incremental re-review after a push.

## Features
- **Guides**: the diff column follows the guide's sections, most important first, each introduced by its prose; findings and notes are `@pierre/diffs` line annotations; changes the guide doesn't place come next, then the minor changes, folded: what the guide calls minor (each with its note) and what the pre-pass collapsed, grouped by kind. The sidebar lists sections and findings. Without a guide, files are ordered code, tests, config, docs.
- **Mermaid diagrams**: the model adds a flow diagram to a section when useful. Drawn with lazy-loaded `pele` (flowcharts and sequence diagrams only, links and images off), show source on parse failure.
- **Review on GitHub from Loupe**: GitHub's review threads inline in the diff, replies, resolve, line comments into your pending review, and submitting comment / approve / request changes, so you never need github.com to review.
- **Stacks**: stacked pull requests shown as a stack (GitHub's stacks, or branch chains), each layer reviewed on its own with the rest of the stack as context.
- **Agent notes**: reviewing your own (often agent-written) pull request is a review before the review. Each comment goes to GitHub or into private notes for your coding agent, chosen in the composer and remembered per pull request. Findings are accepted into a prefilled comment for either. Notes (plus unresolved GitHub threads) export as markdown pinned to the head SHA; after the agent pushes, notes whose hunk changed are listed to resolve; then mark the draft ready for review.
- **Sharing**: per-user trusted GitHub logins (optional org defaults). Opening a PR with a matching cached guide prompts "@alice generated a guide 2h ago with <model>. Use it / generate my own". Trusted sources can auto-load.

## Inference credentials
- **Vault**: WebAuthn PRF → HKDF → AES-GCM key, derived in the browser. The server stores `(credential_id, prf_salt, ciphertext, version)`. Writes use compare-and-swap on `version` because SIWC refresh tokens rotate. Multiple passkeys wrap one vault key; passphrase fallback for browsers without PRF.
- **ChatGPT (SIWC)**: `loupe-gateway login --server <url>`. Registration state (`ext_agent_host_id`, issued `client_id`) in `~/.config/loupe/gateway.json` (0600). Tokens are never stored by the gateway.
- **API keys**: entered in the browser, stored in the same vault.

## Milestones
0. [x] Scaffold: workspace, Makefiles/Procfiles, Dockerfile, GitHub App sign-in + sessions, PR diff view with `@pierre/diffs`, gateway sign-in flow.
1. [ ] Experiments: SIWC CORS for `/v1/responses` and the token endpoint from a browser origin; `text.format: json_schema` under SIWC; first real gateway sign-in end to end.
2. [x] Deterministic pre-pass (`api/src/prepass/`: import-only, lockfile with unusual-source check, generated/vendored, rename, whitespace) and hunk-level collapse UI.
   - [ ] Follow-up: honour `linguist-generated` from `.gitattributes` *at the base SHA* (the PR can edit it at head).
3. [x] Guides with a pasted API key: prompt (`api/src/guides/prompt.rs`), strict structured output, SSE progress, coverage validation, guide cache keyed by (repo, PR, base, head, model, prompt, schema) and access-checked by refetching the PR with the reader's token.
   - [ ] Large PRs: per-file pass + synthesis instead of the single-pass size limit.
   - [x] One repair retry when the model skips hunks.
   - [ ] Deduplicate concurrent jobs for the same cache key.
4. [x] Passkey vault (`api/src/vault/`, `web/src/lib/vault/`): PRF → HKDF wraps a random vault key, passphrase (PBKDF2, 600k) fallback, several keys per vault, compare-and-swap writes. ChatGPT via the gateway handoff into the vault; per-job credentials; refresh relayed by the server (`POST /api/inference/chatgpt/refresh`) and serialised across tabs with Web Locks.
   - [ ] Decided: keep the relay until the milestone 1 CORS test. If `auth.openai.com` accepts browser requests, refresh straight from the browser and delete the relay; if not, keep the relay.
   - [x] Stays unlocked on that computer: the vault key is remembered in IndexedDB until lock or sign-out.
5. [x] Read-only GitHub tools + blob cache: `list_files`, `read_file`, `grep` (`api/src/guides/tools.rs`) over `api/src/source/` (trees and blobs by SHA, cached in SQLite, pruned after 30 days). Multi-turn function calling with `store: false` (conversation resent each turn, reasoning echoed back encrypted); budgets set by the guide's effort (quick / standard / thorough: 8 / 25 / 50 calls, 60 / 150 / 250 KB of tool output, 5 / 10 / 16 turns, low / medium / high `reasoning.effort`); tools disabled above 150k characters of diff.
   - [ ] Verify `include: ["reasoning.encrypted_content"]` and echoed items are accepted under Sign in with ChatGPT and by non-reasoning models (milestone 1).
   - [x] Show which files the model read in the guide's provenance (with the effort it ran at).
   - [ ] Verify `reasoning.effort` is accepted under Sign in with ChatGPT and by every model offered; non-reasoning models may reject it.
6. [x] Sharing: per-user trusted people with auto-load (`api/src/trust/`), "@x generated a guide… use it?" offer, provenance badges (yours, trusted, requested by PR author, earlier commit, updated from), one guide per requester per cache key, incremental update from an earlier guide (unchanged hunk ids keep their assessments; only new hunks go to the model).
   - [ ] Org-level default trusted people.
   - [ ] Resend only changed files' context when updating (today the whole PR's file list and description are resent).
7. [x] Mermaid diagrams: lazy-loaded `pele` (a small mermaid renderer: flowcharts and sequence diagrams only, labels escaped, links and images off), rendered as an `<img>` data URL so the SVG can never script the page; source shown on parse failure. Diagrams sit under the summary; walkthrough steps link to them.
8. [x] Self-review, since merged into reviews and agent notes (milestone 12) (`api/src/reviews/self_review/`, `web/src/components/self-review.tsx`): a problem-finding prompt over line-numbered hunks; findings validated against hunk line ranges; private to the requester; accept / edit / dismiss plus your own comments via the diff gutter (stored as client-owned `notes_json`); markdown export pinned to the head SHA with path:line ranges and snippets (`web/src/lib/self-review.ts`). Defaults to the self-review tab on draft pull requests. Shared generation plumbing moved to `api/src/reviews/job.rs` (now `api/src/guides/job.rs`).
   - [ ] Review any `base...head` (compare API), not just pull requests.
   - [x] Comment without running the model first.
9. [x] Gateway releases (`.github/workflows/gateway-release.yml`, on release published or run by hand): macOS arm64 and Linux x86-64 binaries plus `SHA256SUMS` uploaded to the release; the Homebrew formula lives in hisbaan/homebrew-tap; no code signing. Linux users can `cargo install --git`. Nix flake with `packages.gateway` and a dev shell. First-run GitHub App setup (`api/src/setup/`): without `GITHUB_*` the server logs a one-time setup token and serves `/setup`, which creates the app from a manifest and shows the `.env` lines to paste (nothing stored). README for self-hosting.
   - [ ] Publish `loupe-gateway` to crates.io.
10. [x] Reviewing from Loupe (`api/src/discussion/`, `web/src/components/conversation.tsx`, `review-panel.tsx`, `review-thread.tsx`): the GitHub App asks for `pull_requests: write` (existing apps change it by hand, see README). Conversation tab with the description, comments, reviews and every thread; threads inline in the guide's diff, with reply, resolve and edit/delete; gutter comments posted alone or into the user's pending review on GitHub (so a review in progress survives reloads and is shared with github.com); submit as comment / approve / request changes. Writes are pinned to the head SHA on screen. "Open on GitHub" on the page and each file.
   - [ ] Render comment markdown safely (today it's plain text; GitHub's `bodyHTML` would put third-party HTML on the vault's origin).
   - [x] Threads in the self-review diff, and posting accepted self-review findings to GitHub as a review (milestone 12).
   - [ ] Paginate past 100 comments / reviews / threads (today: a "see the rest on GitHub" notice).
   - [ ] Request reviewers; merge, auto-merge and the merge queue (needs `contents: write`).
11. [x] Stacks (`api/src/pulls/stack.rs`, `web/src/components/stack-nav.tsx`): GitHub's stack for a pull request (`GET /repos/{o}/{r}/stacks?pull_request=N`, undocumented, used by `gh stack`), else a chain of open same-repo pull requests by base/head branch. Stack navigator on the pull page; home list groups stacks; the guide prompt lists the stack (prompt version 4).
   - [ ] Merge a stack up to a layer (`PUT /pulls/{n}/merge-async`, also undocumented).
   - [ ] Whole-stack diff (trunk...top) via the compare API.
12. [x] One review for everyone, with agent notes (`api/src/notes/`, `web/src/components/pull-review.tsx`, `comment-composer.tsx`, `agent-note.tsx`, `agent-panel.tsx`, `web/src/lib/notes.ts`): self-reviews merged into reviews (one prompt, prompt version 6; the review is shared like any other). Comments choose GitHub or Agent in the composer, remembered per pull request in the browser; GitHub comments default to the pending review. Agent notes are rows (`agent_notes`), private to their author, pinned to the hunk they were written on; notes whose hunk left the diff are listed as "lines changed since". Findings are accepted into a prefilled comment (`finding_decisions` records dismissals and GitHub posts, keyed by hunk, lines and title so incremental updates keep them). Copying for the agent records the hand-off SHA. "Ready for review" for draft authors. Migration 0009 carries self-review comments and accepted findings over as notes.
   - [ ] Re-anchor notes whose hunk changed when their lines still exist (today they leave the diff).
13. [x] Agent guides over MCP (`api/src/mcp/`, `api/src/guides/agent.rs`, `web/src/components/agent-guide-hint.tsx`): for people who can't use ChatGPT sign-in (e.g. corporate accounts), the user's own coding agent writes the guide. Streamable HTTP MCP at `/api/mcp` (stateless, JSON responses), authenticated by agent tokens created in Settings (hashed, `agent_tokens`, valid only on that endpoint). Tools: `start_guide` (Loupe's prompt and input, built by `prompt::build` with the same delimiter and hunk ids, paged at 40k characters, up to 1M in all, and held in memory for two hours), `read_guide_input`, `submit_guide` (the PR is fetched again with the user's token and must not have moved; parsed by `output::parse`; errors go back to the agent to fix, at most five tries). No repository tools: the agent has its own. Stored with `source = 'agent'`, the model self-reported, private (`shared = 0`); shared, it's visible only to people who trust the submitter, and never when the submitter wrote the pull request. Only your own agent guides can be the base of an incremental update.
   - [ ] Incremental agent guides (start from an earlier guide's carried findings).
14. [x] Guides, not reviews: what the model writes is a guide that helps a person review, so "review" only ever means the person's own (on GitHub). `api/src/guides/`, `crates/protocol/src/guide.rs`, `/guides` routes, MCP tools `start_guide` / `read_guide_input` / `submit_guide`, attention `read_closely` (schema version 3), prompt version 7. Migration 0011 renames the `reviews` table to `guides` and moves stored schema 2 guides to schema 3.
15. [x] Agent notes over MCP (`api/src/notes/export.rs`, `api/src/mcp/`): your coding agent reads your notes itself with `read_notes` instead of you pasting them. One export, built on the server, for both "Copy for agent" (which sends the head SHA on screen and gets a 409 if the pull request moved) and MCP (current head, paged at 40k characters): open notes, then unresolved GitHub review threads (marked as other people's words), with snippets from the current diff, or the stored snippet for notes whose hunk changed. The pull request is fetched with the user's token first, and either path records the hand-off SHA.
16. [x] Your agent resolves notes (`api/src/notes/`, `api/src/mcp/`, `agent-note.tsx`, `agent-panel.tsx`): over MCP, `read_notes` heads each note with its number on the pull request (1, 2, 3..., never reused; migration 0014) and `resolve_notes` resolves the open ones the agent addressed, each with a sentence on what it did (`resolved_by = 'agent'`, `resolution`; migration 0012). The page says which notes your agent resolved, shows what it did, lists them in the panel (their lines have usually changed) and lets you reopen them. Resolving or reopening a note yourself clears what the agent said. GitHub threads stay GitHub's to resolve.
17. [x] Notes on a guide (`api/src/notes/`, `guides::visible_guide_json`, `web/src/components/guide-note.tsx`): a note for your agent on the guide's overview, one of its questions (an answer) or a section's overview. The server copies the text it answers from a guide the user can see, so the note stands on its own once that guide is old or a regenerated guide doesn't ask the same thing; the export quotes it as the guide's words. Notes show beside their guide while it's on screen and otherwise in the panel's "Not shown on this page" with the text they answer. Migration 0013 rebuilds `agent_notes` so a note is on lines or on a guide, never both.
   - [ ] Feed your answers into an incremental update so the new guide doesn't ask again (prompt version bump; answers inside the delimiter).
