# Loupe

AI-guided GitHub pull request review. Loupe surfaces what matters in a pull request and collapses what doesn't, then walks you through it.

- **Guides**: a summary, a reading order, importance and concerns on every hunk, problems pinned to lines, and diagrams where the flow is hard to follow. The same guide whether it's your pull request or someone else's.
- **Review without leaving Loupe**: comment on lines, reply to and resolve threads, and approve or request changes. Stacked pull requests show the whole stack.
- **Work with your coding agent**: every comment goes either to GitHub or into private notes for your agent (the choice sticks). Copy your notes, plus any unresolved GitHub threads, as markdown for the agent; after it pushes, see which notes' lines changed, then mark the draft ready for review.
- **Bring your own model**: sign in with ChatGPT to use your plan, use an OpenAI API key, or have your own coding agent (Claude Code, Codex, Cursor…) write the guide through Loupe's MCP server.

## How your data is handled

- **GitHub**: every request uses your own GitHub token, so you only ever see what you could see on github.com. Shared guides are re-checked against your access before they're shown.
- **Inference credentials** (ChatGPT sign-in, API keys) live in a vault encrypted in your browser with a passkey or passphrase. The server stores the ciphertext but can't decrypt it; your browser sends a short-lived token with each guide and the server keeps it in memory only for that job.
- **ChatGPT sign-in** happens on your own computer with `loupe-gateway`, which hands the tokens to your browser in a URL fragment (never sent to the server).
- **Coding agents** connect with a token you create in Settings (only its hash is stored) that works on the MCP endpoint and nowhere else. Loupe hands the agent the same guide prompt it uses itself and checks what comes back, but can't know which model ran or whether it followed the prompt, so agent guides are labelled as such, start private, and once shared are only shown to people who trust you (never if you wrote the pull request).
- **The model never runs anything.** It can only read the pull request's repository through read-only GitHub API calls pinned to the reviewed commits. Pull request content is treated as untrusted input throughout.

## Self-hosting

You need Docker, a domain with HTTPS in front of port 3000, and a GitHub account or organization to own Loupe's GitHub App.

1. Copy [`api/.env.example`](api/.env.example) to `.env` next to [`docker-compose.yml`](docker-compose.yml). Set `LOUPE_PUBLIC_URL` to your domain and `LOUPE_SECRET_KEY` to the output of `openssl rand -base64 32`. Leave the `GITHUB_*` lines empty.
2. `docker compose up -d`, then find the setup token in the log: `docker compose logs loupe | grep "setup token"`.
3. Open `https://your-domain/setup`, enter the token, and create the GitHub App. GitHub sends you back with three `GITHUB_*` lines: add them to `.env` and `docker compose up -d` again.
4. Install the app (the setup page links to it) on the accounts and organizations whose repositories you want to review. Public repositories can be read without installing it, but commenting and approving from Loupe needs the app installed.

The app writes only to pull requests (`pull_requests: write`), for comments, reviews and marking drafts ready; every write is something you clicked, made with your own GitHub token. It also asks for `contents: write`, because GitHub refuses to mark a draft ready for review without it; Loupe only ever reads code. Apps created earlier asked for less: in the app's settings on GitHub, under **Permissions & events**, set **Pull requests** and **Contents** to **Read and write**, then accept the new permissions on each installation.

The image is published to `ghcr.io/hisbaan/loupe`: `latest` and version tags on each release, and `canary` when you run the workflow by hand from `main`. It runs read-only, unprivileged and within 256 MB.

## Connecting ChatGPT

Install `loupe-gateway` on your own computer:

- **homebrew**: `brew install hisbaan/tap/loupe-gateway`
- **cargo**: `cargo install --git https://github.com/hisbaan/loupe loupe-gateway --locked`
- **nix**: `nix run github:hisbaan/loupe#gateway -- login --server https://your-domain`

Then run `loupe-gateway login --server https://your-domain`, sign in with ChatGPT in the browser window that opens, and save the sign-in to your vault when Loupe asks.

## Guides from your coding agent

In **Settings → Coding agents**, create a token and add the server to your agent; for Claude Code:

```sh
claude mcp add --transport http loupe https://your-domain/api/mcp --header "Authorization: Bearer <token>"
```

Then ask the agent to "write a Loupe guide to https://github.com/owner/repo/pull/123". It reads Loupe's instructions and the diff, uses its own tools to read the repository, and submits the guide, which appears on the pull request's page in Loupe.

The same connection lets the agent pick up the notes you leave for it on a pull request: ask it to "address my Loupe notes on https://github.com/owner/repo/pull/123" instead of copying them over.

## Development

```sh
cp api/.env.example api/.env   # set LOUPE_SECRET_KEY; leave GITHUB_* empty to try setup
make dev                       # API on :3000, web on http://localhost:5173
make test && make lint
```

`nix develop` gives you the toolchain (Rust, Node, pnpm, overmind, cargo-watch). [`AGENTS.md`](AGENTS.md) covers the layout, conventions and security invariants; [`PLAN.md`](PLAN.md) the design and roadmap.

### Releasing

Publish a GitHub release (e.g. tag `v0.2.0`). That builds and publishes the Docker image to `ghcr.io/hisbaan/loupe` and uploads `loupe-gateway` binaries for macOS (Apple Silicon) and Linux (x86-64) with a `SHA256SUMS` file to the release. Bump `version` in [`gateway/Cargo.toml`](gateway/Cargo.toml) first so `loupe-gateway --version` matches. Both workflows can also be run by hand from the Actions tab: the image workflow publishes `canary` from `main` (or the version tags from a release tag), and the gateway workflow only builds, leaving the binaries as artifacts on the run.

Then update the formula in [hisbaan/homebrew-tap](https://github.com/hisbaan/homebrew-tap) with the new version, the macOS archive's URL and its checksum from `SHA256SUMS`.
