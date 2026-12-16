# AGENTS.md

## Purpose
- Guide for coding agents working in this repo: layout, commands, conventions, and the security invariants that must not regress.
- Product and roadmap context lives in `PLAN.md`.
- Terminology: the model writes a **guide** (summary, reading order, findings) that helps a person review a pull request; a **review** is only ever what the person does and submits to GitHub (`discussion/`). Keep the two apart in code, prompts and UI copy.

## Repo Map
- `api/` Rust server binary (`loupe-api`): axum, SQLite (sqlx), serves the built `web/` bundle. Deployed in Docker.
- `gateway/` Rust CLI (`loupe-gateway`) that runs on a user's own machine and does "Sign in with ChatGPT". Separate binary from the server on purpose; never merge them.
- `crates/protocol/` Types shared by both binaries (handoff payload, guide schema, hunk ids).
- `web/` Vite + React 19 + Tailwind v4 SPA; diffs render with `@pierre/diffs`.
- Root `Cargo.toml` is the workspace; root `Makefile` + `Procfile` orchestrate (Overmind), same pattern as `../auth`.

## Build / Run / Lint / Test
- Dev (api + web): `make dev`. Web is http://localhost:5173 and proxies `/api` and `/auth` to the API on :3000.
- API only: `make dev/api` (needs `api/.env`, see `api/.env.example`). Web only: `make dev/web`.
- Build all: `make build`. Server image: `make docker` (context is repo root, `api/Dockerfile`).
- Gateway against local dev: `make -C gateway run` or `cargo run -p loupe-gateway -- login --server http://localhost:5173`.
- Tests: `make test` (`cargo test --workspace`); single test: `cargo test -p loupe-api crypto::tests::round_trip`.
- Lint: `make lint` (clippy with `-D warnings` + oxlint). Format: `make fmt`.
- Web type-check + build: `pnpm --dir web build`.
- Gateway with Nix: `nix build .#gateway`; dev shell: `nix develop`.
- Releases: publishing a GitHub release builds the Docker image (`ghcr.io/hisbaan/loupe`) as `latest` + version tags and uploads gateway binaries + `SHA256SUMS` (see README); running the image workflow by hand from `main` publishes `canary`. The Homebrew formula lives in hisbaan/homebrew-tap.

## Code Style: Rust
- `cargo fmt` (max width 120, `rustfmt.toml`). Edition 2024.
- API layout: one module per feature (`auth/`, `discussion/`, `github/`, `guides/`, `notes/`, `pulls/`, `settings/`, `setup/`, `trust/`, `vault/`) exposing `routes()`; mounted in `api/src/main.rs`. `discussion/` is the pull request's conversation, review threads and reviews on GitHub, read and written; `notes/` is your private agent notes and finding decisions; `pulls/stack.rs` finds stacked pull requests. `mcp/` is the MCP endpoint for the user's own coding agent (agent tokens, JSON-RPC), backed by `guides/agent.rs` (guides) and `notes/` (`read_notes`, `resolve_notes`). `prepass/` (diff classification) and `source/` (repo trees and blobs at pinned SHAs via the GitHub API, cached in SQLite) are libraries; `inference/` is the Responses API client plus routes for the model list and the ChatGPT refresh relay.
- Handlers return `AppResult<T>`; map failures to `AppError` (`api/src/error.rs`). Never leak internal error text to clients.
- Auth: take `CurrentUser` as an extractor to require a session.
- SQL: runtime `sqlx::query`/`query_as` with `?` binds (no compile-time macros, so builds don't need a DB). Migrations in `api/migrations/`, applied on startup.
- Time is unix seconds (`INTEGER`) in SQLite.
- Never log or print tokens. The one exception is the first-run setup token (`setup/`), which exists to be read from the log.
- `GITHUB_*` config is optional: use `state.config.github()?` (returns `NotConfigured` in setup mode), never unwrap.

## Code Style: Web
- Double quotes, no semicolons, named exports, `type` for props, kebab-case filenames.
- Imports via `@/` alias. API calls go through `web/src/lib/api.ts` (returns `{ ok, status, data | error }`).
- In-app links use `Link` (`web/src/components/link.tsx`), not `<a>`, so navigation keeps loaded state.
- Vault: `web/src/lib/vault/` (WebCrypto + WebAuthn PRF, store, remembered key); get a job's credential with `credentialFor()` in `web/src/lib/inference.ts`.
- Preferences (model, diff view) go through `web/src/lib/settings.ts`, which syncs them to the account (`api/src/settings/`, opaque JSON the client validates). Never put credentials there.
- `web/src/lib/types.ts` mirrors API response shapes; update both sides together.
- UI copy describes what the reader sees, not the machinery behind it: "Minor changes", not "collapsed by the pre-pass".

## Security Invariants (do not regress)
- **GitHub access**: every GitHub call uses the requesting user's token (`github::user_token`). Anything cached and shared (guides, blobs) must be access-checked against the requesting user's GitHub permissions before it is served.
- **Inference credentials**: the server never stores usable inference credentials. ChatGPT/API-key credentials live in a vault encrypted in the browser (vault key wrapped by passkey PRF or PBKDF2 passphrase); the server stores only ciphertext, salts and credential ids, and receives a credential per job, in memory only. The ChatGPT refresh relay (`inference/chatgpt.rs`) sees a refresh token in transit and must never store or log it. The unlocked vault key may be remembered in the browser's IndexedDB (`web/src/lib/vault/remembered.ts`) so the vault stays unlocked on that computer; it's forgotten on lock, sign-out or when the page loads without a session, and never sent to the server. Decrypted vault contents are never written to browser storage.
- **Setup** (`setup/`): only active while the GitHub App isn't configured; every step requires the logged one-time token, manifest `state` values are single-use, and the resulting credentials are returned once and never stored.
- **Gateway handoff**: tokens go gateway → browser via the URL fragment of `/connect`. Never move them into a query string or a server request.
- **LLM execution**: the model never triggers code execution on the host. Tools (`api/src/guides/tools.rs`) are in-process Rust functions doing read-only GitHub API GETs through `source::Source`, pinned to the job's repo and base/head SHAs (not model-controlled; the model picks only side, path and pattern). Paths resolve only through the commit's tree. Regexes use the linear-time `regex` crate with size limits. Calls and output bytes are budgeted. No clones, no subprocesses, no shell.
- **Guides** are one feature for everyone: one prompt, schema, input format and parser (`guides/prompt.rs`, `guides/output.rs`), whether you're reviewing someone else's pull request or your own; findings must point at lines inside a reviewable hunk. Every hunk the pre-pass leaves goes in exactly one section or in the guide's `minor` list (shown folded, with a note, alongside what the pre-pass collapsed); a minor hunk can't have a finding. Generation goes through `guides/job.rs` (SSE progress, tool loop, one repair retry).
- **Agent guides** (`mcp/`, `guides/agent.rs`): the user's own coding agent runs the model, so the guide is JSON its submitter controls. Agent tokens are stored only as hashes and authenticate the MCP endpoint only (never an extractor for other routes); MCP tools never write to GitHub. Input is built by `prompt::build` and output goes through `output::parse` like any guide, against the pull request re-fetched with the user's token at the same base/head SHAs. Stored with `source = 'agent'`; they start private and others see them only via `visible_guide!` (shared, viewer trusts the submitter, submitter isn't the PR author). Sharing is a user action in the web UI, never an MCP argument. Only your own agent guides may be `based_on`.
- **Agent notes** (`notes/`) are private: every query is scoped to the requesting `user_id`, and anything naming a pull request first re-fetches it with the user's token. They never reach GitHub unless the user moves one there (an ordinary line comment). Accepting a finding only prefills a comment; the user sends it. A note is on lines or on part of a guide (its overview, a question, a section's overview), never both (the table checks it); a guide note's quoted text is copied by the server from a guide the user can see (`guides::visible_guide_json`), never taken from the request. The markdown handed to the agent is built only by `notes/export.rs`, for both "Copy for agent" and the MCP tool `read_notes`; it quotes GitHub thread comments as other people's words and guide text as the guide's, not instructions. Over MCP the agent reads notes (recording the hand-off) and may resolve open ones it addressed with `resolve_notes`, which records `resolved_by = 'agent'` and what it says it did; the user sees that and can reopen them. The agent never adds, edits or deletes notes, resolves GitHub threads or writes to GitHub.
- **Shared guides**: trust (`trust/`) only changes what's offered or auto-shown; it never grants access. Incremental updates (`based_on`) may only start from the requester's own guide or a trusted person's guide to the same pull request, and record `based_on` so provenance shows it.
- **GitHub writes** (`discussion/`, the only writes, including marking a draft ready for review; the app has `pull_requests: write` and `contents: write`, the latter only because GitHub requires it for ready-for-review; nothing writes to code): made only on an explicit user request, with the user's token, through `github::send_json`/`github::mutate`; never from model output or inside a guide job. Line comments, reviews and ready-for-review carry the head SHA the user saw and are refused (409) if the pull request moved, so an approval never covers unseen commits. In the composer, GitHub comments go into the pending review by default; posting one alone is a deliberate secondary action. GitHub comment bodies (and PR descriptions) are other people's markdown: render them only through `web/src/components/markdown.tsx` (React elements, raw HTML dropped, links limited to http(s)/mailto, images only from GitHub hosts), never as HTML (no `rehype-raw`, no `bodyHTML`, no `dangerouslySetInnerHTML`).
- **Stacks** (`pulls/stack.rs`): GitHub's `/repos/{o}/{r}/stacks` endpoint is undocumented (it's what `gh stack` uses), so it's best-effort with a fallback to following branches; never rely on it for anything access-related.
- **Source cache**: `source_trees`/`source_blobs` are shared across users and keyed by `repo_id`; only build a `Source` from a pull request fetched with the requesting user's token.
- **Pre-pass** (`api/src/prepass/`): the PR author controls its input. It may only err towards `Code`/not collapsible. Where the patch alone can't tell (a hunk inside an import block that opens above it), it reads the file at the head commit through `source::Source` and collapses only if the file matches the patch there; a failed read leaves the hunk as code. A GitHub hunk that isn't collapsible as a whole is split at unchanged lines only to let a collapsible part (an import change above code) stand alone; code stays one hunk, and the client cuts parts from the patch with `patch_lines`. Self-declared generated files (marker or name) collapse only if they already existed; whitespace inside a line is never ignored; indentation is significant in Python/YAML/Makefiles; side-effect imports are code; lockfiles from non-registry sources are shown.
- **Prompts**: PR content, and tool output (repository files), goes inside a per-request random delimiter and is described as untrusted. Bump `PROMPT_VERSION` on any prompt or input-format change.
- **Model output**: the model is trusted to judge what matters (sections, attention, what's minor); which guides you see at all is up to trust (`trust/`), and the untrusted party is the PR author, not the model. Its text is still rendered defensively: parse into `loupe_protocol::guide` types, reject guides that leave hunks out, render its markdown only through `markdown.tsx` with `links={false}`, and render mermaid only through `web/src/lib/mermaid.ts` (pele, flowcharts and sequence diagrams only, links and images off, shown as an `<img>`, never inserted as SVG/HTML).

## Generated / Build Outputs
- `target/`, `*/bin/`, `web/dist/`, `*.db*` are build or runtime outputs.
