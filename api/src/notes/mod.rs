//! Agent notes: your private comments on a pull request's lines, or on what a
//! guide to it says (its overview, a question, a section), handed to your
//! coding agent as markdown (`export.rs`), copied from the browser or read by
//! the agent over MCP. The agent can resolve them once it has addressed them.
//! Also what you decided about a guide's findings. Every query is scoped to the
//! requesting user; nothing here reaches GitHub.

mod export;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch, post, put},
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::CurrentUser,
    discussion,
    error::{AppError, AppResult},
    github, guides, pulls,
    state::AppState,
};

const MAX_BODY_CHARS: usize = 65_536;
const MAX_PATH_CHARS: usize = 4_096;
const MAX_SNIPPET_BYTES: usize = 32 * 1024;
const MAX_QUOTE_BYTES: usize = 32 * 1024;
const MAX_RESOLUTION_CHARS: usize = 4_096;
/// Notes one `resolve_notes` call can resolve.
const MAX_RESOLVED_AT_ONCE: usize = 100;
const MAX_KEY_CHARS: usize = 512;
const MAX_NOTES_PER_PULL: i64 = 500;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/repos/{owner}/{repo}/pulls/{number}/notes", get(list).post(create))
        .route(
            "/repos/{owner}/{repo}/pulls/{number}/guide-notes",
            post(create_on_guide),
        )
        .route("/repos/{owner}/{repo}/pulls/{number}/notes/hand-off", post(hand_off))
        .route("/repos/{owner}/{repo}/pulls/{number}/finding-decisions", put(decide))
        .route("/notes/{id}", patch(update).delete(remove))
}

/// A note on lines (`path` to `end_line` set) or on a guide (`guide_target`
/// and `quote` set); the table's checks keep it one or the other.
#[derive(Debug, Serialize, sqlx::FromRow)]
struct Note {
    id: i64,
    /// 1, 2, 3... among your notes on this pull request, never reused: what
    /// you and your agent call it.
    number: i64,
    path: Option<String>,
    /// `new` or `old`.
    side: Option<String>,
    start_line: Option<i64>,
    end_line: Option<i64>,
    /// The commit the lines refer to, or that the guide was written for.
    head_sha: String,
    /// The hunk the lines were in; while it's still in the diff, so are they.
    hunk_id: Option<String>,
    snippet: Option<String>,
    body: String,
    finding_key: Option<String>,
    /// The guide the note answers, while it exists.
    guide_id: Option<i64>,
    /// Which part of the guide: `summary`, `question:<n>` or `section:<n>`.
    guide_target: Option<String>,
    /// That part's text, as the guide had it.
    quote: Option<String>,
    resolved: bool,
    /// `user` or `agent`, when resolved.
    resolved_by: Option<String>,
    /// What the agent said it did, if it resolved the note.
    resolution: Option<String>,
    handed_off_sha: Option<String>,
    handed_off_at: Option<i64>,
    created_at: i64,
    updated_at: i64,
}

/// What a note is about.
enum Anchor<'a> {
    Lines {
        path: &'a str,
        old_side: bool,
        start: i64,
        end: i64,
    },
    Guide {
        /// `None` if it can't be read (it always can, as written here).
        target: Option<GuideTarget>,
        quoted: &'a str,
    },
}

impl Note {
    fn anchor(&self) -> Anchor<'_> {
        match (
            &self.guide_target,
            &self.path,
            &self.side,
            self.start_line,
            self.end_line,
        ) {
            (None, Some(path), Some(side), Some(start), Some(end)) => Anchor::Lines {
                path,
                old_side: side == "old",
                start,
                end,
            },
            _ => Anchor::Guide {
                target: self.guide_target.as_deref().and_then(GuideTarget::parse),
                quoted: self.quote.as_deref().unwrap_or(""),
            },
        }
    }
}

/// A macro so queries can `concat!` onto it and stay `&'static str`.
macro_rules! columns {
    () => {
        "id, number, path, side, start_line, end_line, head_sha, hunk_id, snippet, body, finding_key, guide_id, guide_target,
         quote, resolved, resolved_by, resolution, handed_off_sha, handed_off_at, created_at, updated_at"
    };
}

/// The part of a guide a note answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuideTarget {
    Summary,
    /// 0-based.
    Question(usize),
    /// 0-based.
    Section(usize),
}

impl GuideTarget {
    fn parse(s: &str) -> Option<Self> {
        let index = |n: &str| {
            n.parse()
                .ok()
                .filter(|_| n.len() <= 4 && n.bytes().all(|b| b.is_ascii_digit()))
        };
        match s.split_once(':') {
            None if s == "summary" => Some(Self::Summary),
            Some(("question", n)) => index(n).map(Self::Question),
            Some(("section", n)) => index(n).map(Self::Section),
            _ => None,
        }
    }

    fn key(self) -> String {
        match self {
            Self::Summary => "summary".into(),
            Self::Question(n) => format!("question:{n}"),
            Self::Section(n) => format!("section:{n}"),
        }
    }

    /// What it is, for the agent.
    fn describe(self) -> &'static str {
        match self {
            Self::Summary => "the guide's overview of the pull request",
            Self::Question(_) => "a question the guide asks the pull request's author",
            Self::Section(_) => "a section of the guide (its title, then its overview)",
        }
    }

    /// Its text in a guide's JSON. Read loosely, so it works on any schema version.
    fn text(self, guide: &serde_json::Value) -> Option<String> {
        let text = match self {
            Self::Summary => guide.get("summary")?.as_str()?.to_owned(),
            Self::Question(n) => guide.get("questions")?.get(n)?.as_str()?.to_owned(),
            Self::Section(n) => {
                let section = guide.get("sections")?.get(n)?;
                let title = section.get("title")?.as_str()?;
                let overview = section.get("overview")?.as_str()?;
                format!("{title}\n\n{overview}")
            }
        };
        Some(truncate(text.trim(), MAX_QUOTE_BYTES))
    }
}

/// At most `max` bytes, cut at a character boundary, marked if cut.
fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct Decision {
    finding_key: String,
    /// `dismissed` or `github`.
    decision: String,
}

#[derive(Serialize)]
struct NoteList {
    /// Oldest first.
    notes: Vec<Note>,
    decisions: Vec<Decision>,
}

/// The repository id for a pull request, fetched with the user's token: the
/// access check for everything here that names a pull request.
async fn repo_id(state: &AppState, user: &CurrentUser, owner: &str, repo: &str, number: u64) -> AppResult<i64> {
    let token = github::user_token(state, user.id).await?;
    pulls::fetch_pull_only(state, &token, owner, repo, number)
        .await?
        .repo_id()
}

async fn list(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((owner, repo, number)): Path<(String, String, u64)>,
) -> AppResult<Json<NoteList>> {
    let repo_id = repo_id(&state, &user, &owner, &repo, number).await?;
    let notes: Vec<Note> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM agent_notes WHERE user_id = ? AND repo_id = ? AND pr_number = ? ORDER BY created_at, id"
    ))
    .bind(user.id)
    .bind(repo_id)
    .bind(number as i64)
    .fetch_all(&state.db)
    .await?;
    let decisions: Vec<Decision> = sqlx::query_as(
        "SELECT finding_key, decision FROM finding_decisions WHERE user_id = ? AND repo_id = ? AND pr_number = ?",
    )
    .bind(user.id)
    .bind(repo_id)
    .bind(number as i64)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(NoteList { notes, decisions }))
}

#[derive(Deserialize)]
struct NewNote {
    path: String,
    side: String,
    start_line: i64,
    end_line: i64,
    head_sha: String,
    hunk_id: Option<String>,
    snippet: Option<String>,
    body: String,
    finding_key: Option<String>,
}

async fn create(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((owner, repo, number)): Path<(String, String, u64)>,
    Json(new): Json<NewNote>,
) -> AppResult<Json<Note>> {
    let body = check_body(&new.body)?;
    if new.path.is_empty() || new.path.len() > MAX_PATH_CHARS {
        return Err(AppError::BadRequest("invalid path".into()));
    }
    if !matches!(new.side.as_str(), "new" | "old") {
        return Err(AppError::BadRequest("invalid side".into()));
    }
    if new.start_line < 1 || new.start_line > new.end_line {
        return Err(AppError::BadRequest("invalid line range".into()));
    }
    check_sha(&new.head_sha)?;
    if new.hunk_id.as_deref().is_some_and(|id| !is_token(id, 128)) {
        return Err(AppError::BadRequest("invalid hunk".into()));
    }
    if new.snippet.as_ref().is_some_and(|s| s.len() > MAX_SNIPPET_BYTES) {
        return Err(AppError::BadRequest("snippet too long".into()));
    }
    let finding_key = new.finding_key.as_deref().map(check_key).transpose()?;

    let repo_id = repo_id(&state, &user, &owner, &repo, number).await?;
    check_room(&state, user.id, repo_id, number).await?;

    let mut tx = state.db.begin().await?;
    let note_number = next_number(&mut tx, user.id, repo_id, number).await?;
    let note: Note = sqlx::query_as(concat!(
        "INSERT INTO agent_notes (user_id, repo_id, pr_number, number, path, side, start_line, end_line, head_sha,
                                  hunk_id, snippet, body, finding_key)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         RETURNING ",
        columns!()
    ))
    .bind(user.id)
    .bind(repo_id)
    .bind(number as i64)
    .bind(note_number)
    .bind(&new.path)
    .bind(&new.side)
    .bind(new.start_line)
    .bind(new.end_line)
    .bind(&new.head_sha)
    .bind(&new.hunk_id)
    .bind(&new.snippet)
    .bind(body)
    .bind(finding_key)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(note))
}

/// The next note number on a pull request; never one given out before, even
/// if that note was deleted.
async fn next_number(conn: &mut sqlx::SqliteConnection, user_id: i64, repo_id: i64, number: u64) -> AppResult<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO agent_note_numbers (user_id, repo_id, pr_number, last_number) VALUES (?, ?, ?, 1)
         ON CONFLICT (user_id, repo_id, pr_number) DO UPDATE SET last_number = last_number + 1
         RETURNING last_number",
    )
    .bind(user_id)
    .bind(repo_id)
    .bind(number as i64)
    .fetch_one(conn)
    .await?)
}

async fn check_room(state: &AppState, user_id: i64, repo_id: i64, number: u64) -> AppResult<()> {
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM agent_notes WHERE user_id = ? AND repo_id = ? AND pr_number = ?")
            .bind(user_id)
            .bind(repo_id)
            .bind(number as i64)
            .fetch_one(&state.db)
            .await?;
    if count >= MAX_NOTES_PER_PULL {
        return Err(AppError::BadRequest("too many notes on this pull request".into()));
    }
    Ok(())
}

#[derive(Deserialize)]
struct NewGuideNote {
    guide_id: i64,
    /// `summary`, `question:<n>` or `section:<n>`.
    target: String,
    body: String,
}

/// A note on part of a guide you can see. The text it answers is copied from
/// the guide here, not taken from the request.
async fn create_on_guide(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((owner, repo, number)): Path<(String, String, u64)>,
    Json(new): Json<NewGuideNote>,
) -> AppResult<Json<Note>> {
    let body = check_body(&new.body)?;
    let target = GuideTarget::parse(&new.target).ok_or_else(|| AppError::BadRequest("invalid target".into()))?;
    let token = github::user_token(&state, user.id).await?;
    let pull = pulls::fetch_pull_only(&state, &token, &owner, &repo, number).await?;
    let (head_sha, guide) = guides::visible_guide_json(&state.db, user.id, &pull, new.guide_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let quote = target
        .text(&guide)
        .ok_or_else(|| AppError::BadRequest("the guide has no such part".into()))?;
    let repo_id = pull.repo_id()?;
    check_room(&state, user.id, repo_id, number).await?;

    let mut tx = state.db.begin().await?;
    let note_number = next_number(&mut tx, user.id, repo_id, number).await?;
    let note: Note = sqlx::query_as(concat!(
        "INSERT INTO agent_notes (user_id, repo_id, pr_number, number, head_sha, body, guide_id, guide_target, quote)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         RETURNING ",
        columns!()
    ))
    .bind(user.id)
    .bind(repo_id)
    .bind(number as i64)
    .bind(note_number)
    .bind(&head_sha)
    .bind(body)
    .bind(new.guide_id)
    .bind(target.key())
    .bind(quote)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(note))
}

#[derive(Deserialize)]
struct NoteChange {
    body: Option<String>,
    resolved: Option<bool>,
}

async fn update(
    user: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(change): Json<NoteChange>,
) -> AppResult<Json<Note>> {
    let body = change.body.as_deref().map(check_body).transpose()?;
    let note: Option<Note> = sqlx::query_as(concat!(
        // Resolving or reopening it yourself clears what your agent said; a
        // change that leaves it as it was keeps it.
        "UPDATE agent_notes SET body = coalesce(?1, body),
             resolved_by = CASE WHEN ?2 IS NULL OR ?2 = resolved THEN resolved_by WHEN ?2 THEN 'user' END,
             resolution = CASE WHEN ?2 IS NULL OR ?2 = resolved THEN resolution END,
             resolved = coalesce(?2, resolved),
             updated_at = unixepoch()
         WHERE id = ?3 AND user_id = ?4
         RETURNING ",
        columns!()
    ))
    .bind(body)
    .bind(change.resolved)
    .bind(id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await?;
    note.map(Json).ok_or(AppError::NotFound)
}

async fn remove(user: CurrentUser, State(state): State<AppState>, Path(id): Path<i64>) -> AppResult<StatusCode> {
    let deleted = sqlx::query("DELETE FROM agent_notes WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?
        .rows_affected();
    match deleted {
        1 => Ok(StatusCode::NO_CONTENT),
        _ => Err(AppError::NotFound),
    }
}

#[derive(Deserialize)]
struct HandOff {
    /// The head commit on screen.
    head_sha: String,
    /// Add the pull request's unresolved review threads from GitHub.
    include_threads: bool,
}

#[derive(Serialize)]
struct HandedOff {
    markdown: String,
}

/// "Copy for agent": your open notes as markdown, for the commit on screen.
async fn hand_off(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((owner, repo, number)): Path<(String, String, u64)>,
    Json(request): Json<HandOff>,
) -> AppResult<Json<HandedOff>> {
    check_sha(&request.head_sha)?;
    let markdown = for_agent(
        &state,
        &user,
        &owner,
        &repo,
        number,
        request.include_threads,
        Some(&request.head_sha),
        false,
    )
    .await?;
    Ok(Json(HandedOff { markdown }))
}

/// Your open notes on a pull request (and, with `include_threads`, its
/// unresolved review threads) as markdown for your coding agent, at the head
/// commit. With `expected_head`, refuses if the pull request has moved since.
///
/// Records the hand-off on the notes, so the page can tell you which ones the
/// agent's next push touched. With `over_mcp`, the agent is told to resolve
/// the ones it addresses with `resolve_notes`, by their numbers.
#[allow(clippy::too_many_arguments)]
pub async fn for_agent(
    state: &AppState,
    user: &CurrentUser,
    owner: &str,
    repo: &str,
    number: u64,
    include_threads: bool,
    expected_head: Option<&str>,
    over_mcp: bool,
) -> AppResult<String> {
    let token = github::user_token(state, user.id).await?;
    let pr = pulls::fetch_pull(state, &token, owner, repo, number).await?;
    let head_sha = &pr.pull.head.sha;
    if expected_head.is_some_and(|sha| sha != head_sha) {
        return Err(AppError::Conflict(
            "This pull request has new commits since you loaded it. Reload to see them; your notes are kept.".into(),
        ));
    }
    let repo_id = pr.pull.repo_id()?;
    let notes: Vec<Note> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM agent_notes WHERE user_id = ? AND repo_id = ? AND pr_number = ? AND resolved = 0
          ORDER BY created_at, id"
    ))
    .bind(user.id)
    .bind(repo_id)
    .bind(number as i64)
    .fetch_all(&state.db)
    .await?;
    let threads = match include_threads {
        true => Some(discussion::unresolved_threads(state, &token, owner, repo, number).await?),
        false => None,
    };
    let markdown = export::markdown(owner, repo, &pr, &notes, threads.as_ref(), over_mcp);

    if !notes.is_empty() {
        sqlx::query(
            "UPDATE agent_notes SET handed_off_sha = ?, handed_off_at = unixepoch()
             WHERE user_id = ? AND repo_id = ? AND pr_number = ? AND resolved = 0",
        )
        .bind(head_sha)
        .bind(user.id)
        .bind(repo_id)
        .bind(number as i64)
        .execute(&state.db)
        .await?;
    }
    Ok(markdown)
}

/// One note the agent says it has addressed.
pub struct Resolved {
    /// The note's number on the pull request, from `read_notes`.
    pub number: i64,
    /// What it did, in a sentence or two.
    pub resolution: Option<String>,
}

/// Your agent resolves notes it addressed (`resolve_notes` over MCP). Only open
/// notes of yours on this pull request; you can reopen them. Returns a summary
/// for the agent.
pub async fn resolve_for_agent(
    state: &AppState,
    user: &CurrentUser,
    owner: &str,
    repo: &str,
    number: u64,
    resolved: &[Resolved],
) -> AppResult<String> {
    if resolved.is_empty() {
        return Err(AppError::BadRequest("name at least one note".into()));
    }
    if resolved.len() > MAX_RESOLVED_AT_ONCE {
        return Err(AppError::BadRequest(format!(
            "resolve at most {MAX_RESOLVED_AT_ONCE} notes at once"
        )));
    }
    let mut checked = Vec::with_capacity(resolved.len());
    for note in resolved {
        let resolution = match note.resolution.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(text) if text.chars().count() > MAX_RESOLUTION_CHARS => {
                return Err(AppError::BadRequest(format!(
                    "the resolution for note {} is too long; keep it to a sentence or two",
                    note.number
                )));
            }
            Some(text) => Some(text),
        };
        checked.push((note.number, resolution));
    }

    let repo_id = repo_id(state, user, owner, repo, number).await?;
    let mut tx = state.db.begin().await?;
    let (mut done, mut skipped) = (Vec::new(), Vec::new());
    for (note_number, resolution) in checked {
        let updated = sqlx::query(
            "UPDATE agent_notes SET resolved = 1, resolved_by = 'agent', resolution = ?, updated_at = unixepoch()
             WHERE number = ? AND user_id = ? AND repo_id = ? AND pr_number = ? AND resolved = 0",
        )
        .bind(resolution)
        .bind(note_number)
        .bind(user.id)
        .bind(repo_id)
        .bind(number as i64)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        match updated {
            1 => done.push(note_number),
            _ => skipped.push(note_number),
        }
    }
    tx.commit().await?;

    let list = |numbers: &[i64]| numbers.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
    let mut out = match done.len() {
        0 => "Resolved no notes.".to_owned(),
        1 => format!("Resolved note {}.", done[0]),
        _ => format!("Resolved notes {}.", list(&done)),
    };
    if !skipped.is_empty() {
        out.push_str(&format!(
            " Not resolved, since they aren't open notes on this pull request: {}.",
            list(&skipped)
        ));
    }
    out.push_str(" The user can see what you resolved and reopen it.");
    Ok(out)
}

#[derive(Deserialize)]
struct DecisionRequest {
    finding_key: String,
    /// `dismissed`, `github`, or `None` to undo.
    decision: Option<String>,
}

async fn decide(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((owner, repo, number)): Path<(String, String, u64)>,
    Json(request): Json<DecisionRequest>,
) -> AppResult<StatusCode> {
    let key = check_key(&request.finding_key)?;
    if request
        .decision
        .as_deref()
        .is_some_and(|d| !matches!(d, "dismissed" | "github"))
    {
        return Err(AppError::BadRequest("invalid decision".into()));
    }
    let repo_id = repo_id(&state, &user, &owner, &repo, number).await?;
    match request.decision {
        Some(decision) => {
            sqlx::query(
                "INSERT INTO finding_decisions (user_id, repo_id, pr_number, finding_key, decision)
                 VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT (user_id, repo_id, pr_number, finding_key)
                 DO UPDATE SET decision = excluded.decision, created_at = unixepoch()",
            )
            .bind(user.id)
            .bind(repo_id)
            .bind(number as i64)
            .bind(key)
            .bind(decision)
            .execute(&state.db)
            .await?;
        }
        None => {
            sqlx::query(
                "DELETE FROM finding_decisions WHERE user_id = ? AND repo_id = ? AND pr_number = ? AND finding_key = ?",
            )
            .bind(user.id)
            .bind(repo_id)
            .bind(number as i64)
            .bind(key)
            .execute(&state.db)
            .await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

fn check_body(body: &str) -> AppResult<&str> {
    let body = body.trim();
    if body.is_empty() {
        return Err(AppError::BadRequest("the note is empty".into()));
    }
    if body.chars().count() > MAX_BODY_CHARS {
        return Err(AppError::BadRequest("that note is too long".into()));
    }
    Ok(body)
}

fn check_key(key: &str) -> AppResult<&str> {
    if key.is_empty() || key.chars().count() > MAX_KEY_CHARS {
        return Err(AppError::BadRequest("invalid finding".into()));
    }
    Ok(key)
}

/// A commit SHA: 40 (SHA-1) or 64 (SHA-256) lowercase hex digits.
fn check_sha(sha: &str) -> AppResult<()> {
    let valid = matches!(sha.len(), 40 | 64) && sha.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'));
    if valid {
        Ok(())
    } else {
        Err(AppError::BadRequest("invalid commit".into()))
    }
}

fn is_token(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

#[cfg(test)]
mod tests {
    use sqlx::sqlite::SqlitePoolOptions;

    use super::*;

    #[test]
    fn parses_guide_targets() {
        assert_eq!(GuideTarget::parse("summary"), Some(GuideTarget::Summary));
        assert_eq!(GuideTarget::parse("question:2"), Some(GuideTarget::Question(2)));
        assert_eq!(GuideTarget::parse("section:0"), Some(GuideTarget::Section(0)));
        for bad in [
            "",
            "summary:1",
            "question:",
            "question:-1",
            "question:+1",
            "section:99999",
            "finding:1",
        ] {
            assert_eq!(GuideTarget::parse(bad), None, "{bad}");
        }
        assert_eq!(GuideTarget::Question(3).key(), "question:3");
    }

    #[test]
    fn quotes_parts_of_a_guide() {
        let guide = serde_json::json!({
            "summary": " Adds a checker. ",
            "sections": [{ "title": "Query", "overview": "One UNION ALL." }],
            "questions": ["Is 12h right?"],
        });
        assert_eq!(GuideTarget::Summary.text(&guide).as_deref(), Some("Adds a checker."));
        assert_eq!(GuideTarget::Question(0).text(&guide).as_deref(), Some("Is 12h right?"));
        assert_eq!(GuideTarget::Question(1).text(&guide), None);
        assert_eq!(
            GuideTarget::Section(0).text(&guide).as_deref(),
            Some("Query\n\nOne UNION ALL.")
        );
        assert_eq!(truncate("héllo", 2), "h…");
    }

    #[test]
    fn validates_shas() {
        assert!(check_sha(&"a".repeat(40)).is_ok());
        assert!(check_sha(&"0".repeat(64)).is_ok());
        assert!(check_sha("abc").is_err());
        assert!(check_sha(&"A".repeat(40)).is_err());
    }

    /// 0009 turns self-review comments and accepted findings into agent notes.
    #[tokio::test]
    async fn migration_keeps_self_review_notes() {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        for sql in [
            include_str!("../../migrations/0001_init.sql"),
            include_str!("../../migrations/0002_reviews.sql"),
            include_str!("../../migrations/0003_vault.sql"),
            include_str!("../../migrations/0004_source_cache.sql"),
            include_str!("../../migrations/0005_sharing.sql"),
            include_str!("../../migrations/0006_self_reviews.sql"),
            include_str!("../../migrations/0007_user_settings.sql"),
            include_str!("../../migrations/0008_effort.sql"),
        ] {
            sqlx::raw_sql(sql).execute(&db).await.unwrap();
        }
        let review = serde_json::json!({ "findings": [
            { "id": "f1", "path": "a.rs", "side": "new", "start_line": 3, "end_line": 4, "title": "Kept", "body": "why" },
            { "id": "f2", "path": "b.rs", "side": "new", "start_line": 1, "end_line": 1, "title": "Dropped", "body": "no" },
        ] });
        let notes = serde_json::json!({
            "findings": { "f1": { "status": "accepted", "body": "edited" }, "f2": { "status": "dismissed" } },
            "comments": [{ "id": "c", "path": "c.rs", "side": "old", "start_line": 7, "end_line": 9, "body": "mine" }],
        });
        sqlx::query("INSERT INTO users (id, github_id, login) VALUES (1, 1, 'a')")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO self_reviews (user_id, repo_id, pr_number, base_sha, head_sha, model, prompt_version,
                                       schema_version, review_json, notes_json)
             VALUES (1, 2, 3, 'b', 'h', 'm', 5, 2, ?, ?)",
        )
        .bind(review.to_string())
        .bind(notes.to_string())
        .execute(&db)
        .await
        .unwrap();

        sqlx::raw_sql(include_str!("../../migrations/0009_agent_notes.sql"))
            .execute(&db)
            .await
            .unwrap();

        let rows: Vec<(String, String, i64, i64, String, String)> =
            sqlx::query_as("SELECT path, side, start_line, end_line, head_sha, body FROM agent_notes ORDER BY path")
                .fetch_all(&db)
                .await
                .unwrap();
        assert_eq!(
            rows,
            vec![
                ("a.rs".into(), "new".into(), 3, 4, "h".into(), "Kept\n\nedited".into()),
                ("c.rs".into(), "old".into(), 7, 9, "h".into(), "mine".into()),
            ]
        );
        let gone: Option<i64> =
            sqlx::query_scalar("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'self_reviews'")
                .fetch_optional(&db)
                .await
                .unwrap();
        assert_eq!(gone, None);
    }

    /// 0012 marks the notes resolved so far as resolved by you.
    #[tokio::test]
    async fn resolved_migration_says_who() {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        for sql in [
            include_str!("../../migrations/0001_init.sql"),
            include_str!("../../migrations/0002_reviews.sql"),
            include_str!("../../migrations/0003_vault.sql"),
            include_str!("../../migrations/0004_source_cache.sql"),
            include_str!("../../migrations/0005_sharing.sql"),
            include_str!("../../migrations/0006_self_reviews.sql"),
            include_str!("../../migrations/0007_user_settings.sql"),
            include_str!("../../migrations/0008_effort.sql"),
            include_str!("../../migrations/0009_agent_notes.sql"),
            include_str!("../../migrations/0010_agent_reviews.sql"),
            include_str!("../../migrations/0011_guides.sql"),
        ] {
            sqlx::raw_sql(sql).execute(&db).await.unwrap();
        }
        sqlx::query("INSERT INTO users (id, github_id, login) VALUES (1, 1, 'a')")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO agent_notes (id, user_id, repo_id, pr_number, path, side, start_line, end_line, head_sha,
                                      body, resolved)
             VALUES (5, 1, 2, 3, 'a.rs', 'new', 1, 2, 'h', 'open', 0), (6, 1, 2, 3, 'b.rs', 'old', 4, 4, 'h', 'done', 1)",
        )
        .execute(&db)
        .await
        .unwrap();

        sqlx::raw_sql(include_str!("../../migrations/0012_agent_resolved.sql"))
            .execute(&db)
            .await
            .unwrap();

        let rows: Vec<(i64, bool, Option<String>)> =
            sqlx::query_as("SELECT id, resolved, resolved_by FROM agent_notes ORDER BY id")
                .fetch_all(&db)
                .await
                .unwrap();
        assert_eq!(rows, vec![(5, false, None), (6, true, Some("user".into()))]);
    }
    /// 0013 keeps line notes and who resolved them, and keeps every note
    /// either on lines or on a guide.
    #[tokio::test]
    async fn guide_notes_migration_keeps_notes() {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        for sql in [
            include_str!("../../migrations/0001_init.sql"),
            include_str!("../../migrations/0002_reviews.sql"),
            include_str!("../../migrations/0003_vault.sql"),
            include_str!("../../migrations/0004_source_cache.sql"),
            include_str!("../../migrations/0005_sharing.sql"),
            include_str!("../../migrations/0006_self_reviews.sql"),
            include_str!("../../migrations/0007_user_settings.sql"),
            include_str!("../../migrations/0008_effort.sql"),
            include_str!("../../migrations/0009_agent_notes.sql"),
            include_str!("../../migrations/0010_agent_reviews.sql"),
            include_str!("../../migrations/0011_guides.sql"),
        ] {
            sqlx::raw_sql(sql).execute(&db).await.unwrap();
        }
        sqlx::query("INSERT INTO users (id, github_id, login) VALUES (1, 1, 'a')")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO agent_notes (id, user_id, repo_id, pr_number, path, side, start_line, end_line, head_sha,
                                      body, resolved)
             VALUES (5, 1, 2, 3, 'a.rs', 'new', 1, 2, 'h', 'open', 0), (6, 1, 2, 3, 'b.rs', 'old', 4, 4, 'h', 'done', 1)",
        )
        .execute(&db)
        .await
        .unwrap();

        for sql in [
            include_str!("../../migrations/0012_agent_resolved.sql"),
            include_str!("../../migrations/0013_guide_notes.sql"),
        ] {
            sqlx::raw_sql(sql).execute(&db).await.unwrap();
        }

        let rows: Vec<(i64, String, bool, Option<String>)> =
            sqlx::query_as("SELECT id, body, resolved, resolved_by FROM agent_notes ORDER BY id")
                .fetch_all(&db)
                .await
                .unwrap();
        assert_eq!(
            rows,
            vec![
                (5, "open".into(), false, None),
                (6, "done".into(), true, Some("user".into()))
            ]
        );

        let insert = |sql: &'static str| sqlx::query(sql).execute(&db);
        // On a guide.
        insert(
            "INSERT INTO agent_notes (user_id, repo_id, pr_number, head_sha, body, guide_target, quote)
             VALUES (1, 2, 3, 'h', 'answer', 'question:0', 'Why?')",
        )
        .await
        .unwrap();
        // Both, or neither.
        assert!(
            insert(
                "INSERT INTO agent_notes (user_id, repo_id, pr_number, path, side, start_line, end_line, head_sha,
                                          body, guide_target, quote)
                 VALUES (1, 2, 3, 'a.rs', 'new', 1, 1, 'h', 'x', 'summary', 'q')",
            )
            .await
            .is_err()
        );
        assert!(
            insert("INSERT INTO agent_notes (user_id, repo_id, pr_number, head_sha, body) VALUES (1, 2, 3, 'h', 'x')")
                .await
                .is_err()
        );
        // Only resolved notes say who resolved them.
        assert!(
            insert(
                "INSERT INTO agent_notes (user_id, repo_id, pr_number, head_sha, body, guide_target, quote,
                                          resolved_by)
                 VALUES (1, 2, 3, 'h', 'x', 'summary', 'q', 'agent')",
            )
            .await
            .is_err()
        );
    }

    /// 0014 numbers each pull request's notes in the order they were written,
    /// and a number is never given out again once its note is deleted.
    #[tokio::test]
    async fn numbers_notes_per_pull_request() {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        for sql in [
            include_str!("../../migrations/0001_init.sql"),
            include_str!("../../migrations/0002_reviews.sql"),
            include_str!("../../migrations/0003_vault.sql"),
            include_str!("../../migrations/0004_source_cache.sql"),
            include_str!("../../migrations/0005_sharing.sql"),
            include_str!("../../migrations/0006_self_reviews.sql"),
            include_str!("../../migrations/0007_user_settings.sql"),
            include_str!("../../migrations/0008_effort.sql"),
            include_str!("../../migrations/0009_agent_notes.sql"),
            include_str!("../../migrations/0010_agent_reviews.sql"),
            include_str!("../../migrations/0011_guides.sql"),
            include_str!("../../migrations/0012_agent_resolved.sql"),
            include_str!("../../migrations/0013_guide_notes.sql"),
        ] {
            sqlx::raw_sql(sql).execute(&db).await.unwrap();
        }
        sqlx::query("INSERT INTO users (id, github_id, login) VALUES (1, 1, 'a'), (2, 2, 'b')")
            .execute(&db)
            .await
            .unwrap();
        // Two pull requests of user 1's, one of user 2's, written out of id order.
        sqlx::query(
            "INSERT INTO agent_notes (id, user_id, repo_id, pr_number, head_sha, body, guide_target, quote, created_at)
             VALUES (10, 1, 9, 3, 'h', 'second', 'summary', 'q', 20),
                    (11, 1, 9, 3, 'h', 'first', 'summary', 'q', 10),
                    (12, 2, 9, 3, 'h', 'theirs', 'summary', 'q', 15),
                    (13, 1, 9, 4, 'h', 'other pr', 'summary', 'q', 30),
                    (14, 1, 9, 3, 'h', 'third', 'summary', 'q', 40)",
        )
        .execute(&db)
        .await
        .unwrap();

        sqlx::raw_sql(include_str!("../../migrations/0014_note_numbers.sql"))
            .execute(&db)
            .await
            .unwrap();

        let rows: Vec<(i64, i64)> = sqlx::query_as("SELECT id, number FROM agent_notes ORDER BY id")
            .fetch_all(&db)
            .await
            .unwrap();
        assert_eq!(rows, vec![(10, 2), (11, 1), (12, 1), (13, 1), (14, 3)]);

        sqlx::query("DELETE FROM agent_notes WHERE id = 14")
            .execute(&db)
            .await
            .unwrap();
        let mut conn = db.acquire().await.unwrap();
        assert_eq!(next_number(&mut conn, 1, 9, 3).await.unwrap(), 4);
        assert_eq!(next_number(&mut conn, 1, 9, 3).await.unwrap(), 5);
        assert_eq!(next_number(&mut conn, 2, 9, 3).await.unwrap(), 2);
        assert_eq!(next_number(&mut conn, 1, 9, 5).await.unwrap(), 1);
    }
}
