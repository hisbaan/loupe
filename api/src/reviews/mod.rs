//! Reviews: generation (streamed over SSE), reviews submitted by the user's own
//! coding agent (`agent`), and the shared cache.

pub mod agent;
mod job;
mod output;
mod prompt;
mod tools;

use std::{collections::HashSet, convert::Infallible};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::sse::{Event, Sse},
    routing::{get, put},
};
use futures_util::Stream;
use loupe_protocol::review::{Review, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};

use self::job::Effort;
use crate::{
    auth::CurrentUser,
    error::{AppError, AppResult},
    github,
    inference::Credential,
    pulls::{self, Author, PullResponse},
    source::Source,
    state::AppState,
    trust::{self, Trusted},
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/repos/{owner}/{repo}/pulls/{number}/reviews",
            get(list_reviews).post(create_review),
        )
        .route(
            "/repos/{owner}/{repo}/pulls/{number}/reviews/{id}/shared",
            put(set_shared),
        )
}

#[derive(Serialize)]
pub struct ReviewRecord {
    id: i64,
    model: String,
    prompt_version: i64,
    base_sha: String,
    head_sha: String,
    created_at: i64,
    effort: String,
    /// Repository files the model read.
    files_read: Vec<String>,
    requested_by: Author,
    /// Covers the pull request's current base and head commits.
    current: bool,
    trust: Trust,
    /// The viewer has chosen to see this requester's reviews without asking.
    auto_load: bool,
    /// The pull request's author asked for this review of their own change.
    requested_by_author: bool,
    updated_from: Option<UpdatedFrom>,
    source: ReviewSource,
    /// Agent reviews start private to their submitter; Loupe's are always shared.
    shared: bool,
    review: Review,
}

/// Who ran the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ReviewSource {
    /// Loupe, with its own prompt.
    Loupe,
    /// The submitter's own coding agent, through the MCP endpoint. Its prompt
    /// and model are self-reported, so it's only as trustworthy as the submitter.
    Agent,
}

impl ReviewSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Loupe => "loupe",
            Self::Agent => "agent",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Trust {
    Mine,
    Trusted,
    Other,
}

#[derive(Serialize)]
struct UpdatedFrom {
    login: String,
    head_sha: String,
}

#[derive(sqlx::FromRow)]
struct ReviewRow {
    id: i64,
    model: String,
    prompt_version: i64,
    base_sha: String,
    head_sha: String,
    created_at: i64,
    effort: String,
    files_read: String,
    requested_by: i64,
    login: String,
    avatar_url: Option<String>,
    review_json: String,
    based_on_login: Option<String>,
    based_on_head_sha: Option<String>,
    source: String,
    shared: bool,
}

/// Who is looking at reviews of which pull request.
struct Viewer<'a> {
    user: &'a CurrentUser,
    trusted: &'a [Trusted],
    pr: &'a PullResponse,
}

impl Viewer<'_> {
    fn trust(&self, user_id: i64, login: &str) -> (Trust, bool) {
        if user_id == self.user.id {
            return (Trust::Mine, true);
        }
        match self.trusted.iter().find(|t| t.login.eq_ignore_ascii_case(login)) {
            Some(t) => (Trust::Trusted, t.auto_load),
            None => (Trust::Other, false),
        }
    }
}

impl ReviewRow {
    fn into_record(self, viewer: &Viewer) -> AppResult<ReviewRecord> {
        let (trust, auto_load) = viewer.trust(self.requested_by, &self.login);
        let pull = &viewer.pr.pull;
        Ok(ReviewRecord {
            id: self.id,
            model: self.model,
            prompt_version: self.prompt_version,
            current: self.base_sha == pull.base.sha && self.head_sha == pull.head.sha,
            base_sha: self.base_sha,
            head_sha: self.head_sha,
            created_at: self.created_at,
            effort: self.effort,
            files_read: serde_json::from_str(&self.files_read).unwrap_or_default(),
            trust,
            auto_load,
            requested_by_author: self.login.eq_ignore_ascii_case(&pull.user.login),
            requested_by: Author {
                login: self.login,
                avatar_url: self.avatar_url,
            },
            updated_from: self
                .based_on_login
                .zip(self.based_on_head_sha)
                .map(|(login, head_sha)| UpdatedFrom { login, head_sha }),
            source: match self.source.as_str() {
                "agent" => ReviewSource::Agent,
                _ => ReviewSource::Loupe,
            },
            shared: self.shared,
            review: serde_json::from_str(&self.review_json).map_err(anyhow::Error::from)?,
        })
    }
}

/// A macro so queries can `concat!` onto it and stay `&'static str`.
macro_rules! select_review {
    () => {
        "SELECT r.id, r.model, r.prompt_version, r.base_sha, r.head_sha, r.created_at, r.effort, r.files_read,
            r.requested_by,
            u.login, u.avatar_url, r.review_json, bu.login AS based_on_login, b.head_sha AS based_on_head_sha,
            r.source, r.shared
         FROM reviews r JOIN users u ON u.id = r.requested_by
         LEFT JOIN reviews b ON b.id = r.based_on LEFT JOIN users bu ON bu.id = b.requested_by "
    };
}

/// Which reviews a viewer may see, given the viewer's id, the pull request
/// author's login and the viewer's id again. Loupe's reviews are shared with
/// everyone who can see the pull request. An agent review is the submitter's
/// own JSON, so others see it only if the submitter shared it, the viewer
/// trusts them, and they didn't write the pull request (an author vouching for
/// their own change is exactly what a review must not be).
macro_rules! visible_review {
    () => {
        "(r.source = 'loupe' OR r.requested_by = ?
          OR (r.shared = 1 AND u.login <> ? COLLATE NOCASE
              AND EXISTS (SELECT 1 FROM trusted_users t WHERE t.user_id = ? AND t.login = u.login)))"
    };
}

/// How many reviews of earlier commits to return.
const MAX_OUTDATED: i64 = 20;

#[derive(Serialize)]
struct ReviewList {
    /// Reviews of the current commits first, then of earlier commits, newest first.
    reviews: Vec<ReviewRecord>,
}

/// Cached reviews of this pull request. Fetching the pull request with the
/// user's own token is the access check.
async fn list_reviews(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((owner, repo, number)): Path<(String, String, u64)>,
) -> AppResult<Json<ReviewList>> {
    let token = github::user_token(&state, user.id).await?;
    let pr = pulls::fetch_pull(&state, &token, &owner, &repo, number).await?;
    let trusted = trust::trusted_by(&state.db, user.id).await?;

    let rows: Vec<ReviewRow> = sqlx::query_as(concat!(
        select_review!(),
        "WHERE r.repo_id = ? AND r.pr_number = ? AND r.prompt_version = ? AND r.schema_version = ? AND ",
        visible_review!(),
        " ORDER BY (r.base_sha = ? AND r.head_sha = ?) DESC, r.created_at DESC
         LIMIT ?"
    ))
    .bind(pr.pull.repo_id()?)
    .bind(number as i64)
    .bind(prompt::PROMPT_VERSION)
    .bind(SCHEMA_VERSION as i64)
    .bind(user.id)
    .bind(&pr.pull.user.login)
    .bind(user.id)
    .bind(&pr.pull.base.sha)
    .bind(&pr.pull.head.sha)
    .bind(MAX_OUTDATED + 50)
    .fetch_all(&state.db)
    .await?;

    let viewer = Viewer {
        user: &user,
        trusted: &trusted,
        pr: &pr,
    };
    let mut reviews: Vec<ReviewRecord> = rows
        .into_iter()
        .map(|r| r.into_record(&viewer))
        .collect::<AppResult<_>>()?;
    let current = reviews.iter().filter(|r| r.current).count();
    reviews.truncate(current + MAX_OUTDATED as usize);
    Ok(Json(ReviewList { reviews }))
}

#[derive(Deserialize)]
struct CreateReview {
    credential: Credential,
    model: String,
    #[serde(default)]
    effort: Effort,
    /// An earlier review of this pull request (yours or a trusted reviewer's)
    /// to update: unchanged hunks keep their assessments.
    based_on: Option<i64>,
}

/// Generates a review and streams progress as server-sent events. The job runs
/// in its own task so the cache is still filled if the browser goes away.
async fn create_review(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((owner, repo, number)): Path<(String, String, u64)>,
    Json(body): Json<CreateReview>,
) -> AppResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    let model = body.model.trim().to_owned();
    if model.is_empty() || model.len() > 100 {
        return Err(AppError::BadRequest("choose a model".into()));
    }

    Ok(job::stream(move |reporter| async move {
        Job {
            state,
            user,
            owner,
            repo,
            number,
            model,
            effort: body.effort,
            credential: body.credential,
            based_on: body.based_on,
            reporter,
        }
        .run()
        .await
    }))
}

struct Job {
    state: AppState,
    user: CurrentUser,
    owner: String,
    repo: String,
    number: u64,
    model: String,
    effort: Effort,
    credential: Credential,
    based_on: Option<i64>,
    reporter: job::Reporter,
}

impl Job {
    /// Errors are returned as messages safe to show the user.
    async fn run(self) -> Result<ReviewRecord, String> {
        let app_err = job::user_error;

        self.reporter.status("Fetching pull request").await;
        let token = github::user_token(&self.state, self.user.id).await.map_err(app_err)?;
        let pr = pulls::fetch_pull(&self.state, &token, &self.owner, &self.repo, self.number)
            .await
            .map_err(app_err)?;
        let repo_id = pr.pull.repo_id().map_err(app_err)?;

        let trusted = trust::trusted_by(&self.state.db, self.user.id).await.map_err(app_err)?;
        let viewer = Viewer {
            user: &self.user,
            trusted: &trusted,
            pr: &pr,
        };

        let base = match self.based_on {
            Some(id) => Some(self.load_base(id, repo_id, &viewer).await?),
            None => None,
        };
        let carried = base.as_ref().map(|b| carry(&b.review, &pr)).unwrap_or_default();
        let previous = base.as_ref().map(|base| prompt::Previous {
            head_sha: &base.head_sha,
            summary: &base.review.summary,
            carried: &carried,
        });

        // Context only: a review still works without it.
        let stack = pulls::fetch_stack(&self.state, &token, &self.owner, &self.repo, self.number)
            .await
            .unwrap_or_else(|err| {
                tracing::warn!("reading the pull request's stack: {err}");
                None
            });

        let prompt = prompt::build(&pr, previous.as_ref(), stack.as_ref()).map_err(|chars| {
            format!(
                "This pull request is too large for a single-pass review ({chars} characters of diff, limit {}).",
                prompt::MAX_INPUT_CHARS
            )
        })?;
        if prompt.hunks.is_empty() {
            return Err("Nothing to review: every change was collapsed by the pre-pass.".into());
        }

        let use_tools = prompt.input.len() <= prompt::MAX_TOOL_INPUT_CHARS;
        let mut instructions = format!("{}{}", prompt::INSTRUCTIONS, prompt::OUTPUT_INSTRUCTIONS);
        if use_tools {
            instructions.push_str(&prompt::tool_instructions(self.effort.budget().calls));
        }
        if previous.is_some() {
            instructions.push_str(prompt::UPDATE_INSTRUCTIONS);
        }
        let toolbox = match use_tools {
            true => Some(tools::Toolbox::new(
                Source::new(self.state.clone(), token, &pr).map_err(app_err)?,
                self.effort.budget(),
            )),
            false => None,
        };
        let output = job::Generation {
            state: &self.state,
            credential: &self.credential,
            model: &self.model,
            effort: self.effort,
            reporter: &self.reporter,
            instructions: &instructions,
            tag: &prompt.tag,
            input: &prompt.input,
            schema_name: output::SCHEMA_NAME,
            schema: output::schema(),
            toolbox,
        }
        .run(|raw| output::parse(raw, &pr, &prompt, &carried).map_err(output::Invalid::rejection))
        .await?;
        let review = output.value;

        self.reporter.status("Saving").await;
        let id = save(
            &self.state.db,
            NewReview {
                pr: &pr,
                model: &self.model,
                requested_by: self.user.id,
                based_on: base.as_ref().map(|b| b.id),
                review: &review,
                effort: self.effort.as_str(),
                files_read: &output.files_read,
                source: ReviewSource::Loupe,
            },
        )
        .await
        .map_err(app_err)?;
        load(&self.state.db, id, &viewer).await.map_err(app_err)
    }

    /// The earlier review to update. Only your own or a trusted reviewer's
    /// reviews of this same pull request qualify, since its assessments are
    /// carried into a review saved under your name.
    async fn load_base(&self, id: i64, repo_id: i64, viewer: &Viewer<'_>) -> Result<ReviewRecord, String> {
        let row: Option<ReviewRow> = sqlx::query_as(concat!(
            select_review!(),
            "WHERE r.id = ? AND r.repo_id = ? AND r.pr_number = ? AND r.prompt_version = ? AND r.schema_version = ?"
        ))
        .bind(id)
        .bind(repo_id)
        .bind(self.number as i64)
        .bind(prompt::PROMPT_VERSION)
        .bind(SCHEMA_VERSION as i64)
        .fetch_optional(&self.state.db)
        .await
        .map_err(|err| {
            tracing::error!("loading base review failed: {err:#}");
            "Something went wrong".to_owned()
        })?;
        let record = row
            .ok_or("That earlier review no longer exists or was made with an older prompt.")?
            .into_record(viewer)
            .map_err(|_| "Something went wrong".to_owned())?;
        if record.trust == Trust::Other {
            return Err("You can only update your own reviews or a trusted reviewer's.".into());
        }
        // Its assessments would be carried into a review Loupe vouches for.
        if record.source == ReviewSource::Agent && record.trust != Trust::Mine {
            return Err("You can only update your own agent reviews.".into());
        }
        if record.current {
            return Err("That review already covers the latest commits.".into());
        }
        Ok(record)
    }
}

/// A review to store, replacing the requester's earlier one under the same
/// cache key.
struct NewReview<'a> {
    pr: &'a PullResponse,
    model: &'a str,
    requested_by: i64,
    based_on: Option<i64>,
    review: &'a Review,
    effort: &'a str,
    files_read: &'a [String],
    source: ReviewSource,
}

async fn save(db: &sqlx::SqlitePool, new: NewReview<'_>) -> AppResult<i64> {
    let review_json = serde_json::to_string(new.review).map_err(anyhow::Error::from)?;
    // Agent reviews start private, including one that replaces a shared review.
    let shared = new.source == ReviewSource::Loupe;
    Ok(sqlx::query_scalar(
        "INSERT INTO reviews (repo_id, pr_number, base_sha, head_sha, model, prompt_version, schema_version,
                              requested_by, based_on, review_json, effort, files_read, source, shared)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (repo_id, pr_number, base_sha, head_sha, model, prompt_version, schema_version, requested_by)
         DO UPDATE SET based_on = excluded.based_on, review_json = excluded.review_json, effort = excluded.effort,
                       files_read = excluded.files_read, source = excluded.source, shared = excluded.shared,
                       created_at = unixepoch()
         RETURNING id",
    )
    .bind(new.pr.pull.repo_id()?)
    .bind(new.pr.pull.number as i64)
    .bind(&new.pr.pull.base.sha)
    .bind(&new.pr.pull.head.sha)
    .bind(new.model)
    .bind(prompt::PROMPT_VERSION)
    .bind(SCHEMA_VERSION as i64)
    .bind(new.requested_by)
    .bind(new.based_on)
    .bind(&review_json)
    .bind(new.effort)
    .bind(serde_json::to_string(new.files_read).map_err(anyhow::Error::from)?)
    .bind(new.source.as_str())
    .bind(shared)
    .fetch_one(db)
    .await?)
}

async fn load(db: &sqlx::SqlitePool, id: i64, viewer: &Viewer<'_>) -> AppResult<ReviewRecord> {
    let row: ReviewRow = sqlx::query_as(concat!(select_review!(), "WHERE r.id = ?"))
        .bind(id)
        .fetch_one(db)
        .await?;
    row.into_record(viewer)
}

#[derive(Deserialize)]
struct SetShared {
    shared: bool,
}

/// Shares or unshares your own agent review. Shared, it's shown to people who
/// trust you; never if you wrote the pull request.
async fn set_shared(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((owner, repo, number, id)): Path<(String, String, u64, i64)>,
    Json(body): Json<SetShared>,
) -> AppResult<StatusCode> {
    let token = github::user_token(&state, user.id).await?;
    let pull = pulls::fetch_pull_only(&state, &token, &owner, &repo, number).await?;
    if body.shared && pull.user.login.eq_ignore_ascii_case(&user.login) {
        return Err(AppError::Conflict(
            "You wrote this pull request, so your agent's review of it stays private.".into(),
        ));
    }
    let updated = sqlx::query(
        "UPDATE reviews SET shared = ?
         WHERE id = ? AND repo_id = ? AND pr_number = ? AND requested_by = ? AND source = 'agent'",
    )
    .bind(body.shared)
    .bind(id)
    .bind(pull.repo_id()?)
    .bind(number as i64)
    .bind(user.id)
    .execute(&state.db)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// What an earlier review said that still applies. Hunk ids hash the path and
/// hunk text, so an id that's still in the diff means the hunk is unchanged
/// (and so are its line numbers).
fn carry(earlier: &Review, pr: &PullResponse) -> prompt::Carried {
    let current: HashSet<&str> = pr
        .files
        .iter()
        .flat_map(|f| &f.analysis.hunks)
        .filter(|h| !h.collapsible)
        .map(|h| h.id.as_str())
        .collect();
    let still = |id: &str| current.contains(id);
    prompt::Carried {
        findings: earlier.findings.iter().filter(|f| still(&f.hunk_id)).cloned().collect(),
        notes: earlier
            .hunk_notes
            .iter()
            .filter(|(id, _)| still(id))
            .map(|(id, n)| (id.clone(), n.clone()))
            .collect(),
        hunks: earlier
            .sections
            .iter()
            .flat_map(|s| &s.hunk_ids)
            .filter(|id| still(id))
            .cloned()
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use sqlx::sqlite::SqlitePoolOptions;

    /// Agent reviews are only shown to others when shared, trusted, and not by
    /// the pull request's author.
    #[tokio::test]
    async fn agent_reviews_need_sharing_trust_and_a_non_author() {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO users (id, github_id, login) VALUES (1, 1, 'alice'), (2, 2, 'bob'), (3, 3, 'carol'), (4, 4, 'dave');
             INSERT INTO trusted_users (user_id, login) VALUES (1, 'Bob'), (1, 'dave');
             INSERT INTO reviews (repo_id, pr_number, base_sha, head_sha, model, prompt_version, schema_version,
                                  requested_by, review_json, source, shared)
             VALUES (1, 1, 'b', 'h', 'loupe-by-untrusted', 6, 1, 3, '{}', 'loupe', 1),
                    (1, 1, 'b', 'h', 'mine-private', 6, 1, 1, '{}', 'agent', 0),
                    (1, 1, 'b', 'h', 'trusted-shared', 6, 1, 2, '{}', 'agent', 1),
                    (1, 1, 'b', 'h', 'trusted-private', 6, 1, 2, '{}', 'agent', 0),
                    (1, 1, 'b', 'h', 'untrusted-shared', 6, 1, 3, '{}', 'agent', 1),
                    (1, 1, 'b', 'h', 'author-shared', 6, 1, 4, '{}', 'agent', 1);",
        )
        .execute(&db)
        .await
        .unwrap();

        let visible: Vec<String> = sqlx::query_scalar(concat!(
            "SELECT r.model FROM reviews r JOIN users u ON u.id = r.requested_by WHERE ",
            visible_review!(),
            " ORDER BY r.model"
        ))
        .bind(1)
        .bind("DAVE")
        .bind(1)
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(visible, ["loupe-by-untrusted", "mine-private", "trusted-shared"]);
    }

    /// 0005 rebuilds the reviews table; existing reviews must survive it.
    #[tokio::test]
    async fn sharing_migration_keeps_reviews() {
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
        ] {
            sqlx::raw_sql(sql).execute(&db).await.unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO users (id, github_id, login) VALUES (1, 1, 'a');
             INSERT INTO reviews (repo_id, pr_number, base_sha, head_sha, model, prompt_version, schema_version,
                                  requested_by, review_json)
             VALUES (1, 2, 'b', 'h', 'm', 2, 1, 1, '{}');",
        )
        .execute(&db)
        .await
        .unwrap();

        sqlx::raw_sql(include_str!("../../migrations/0005_sharing.sql"))
            .execute(&db)
            .await
            .unwrap();

        let (requested_by, based_on, json): (i64, Option<i64>, String) =
            sqlx::query_as("SELECT requested_by, based_on, review_json FROM reviews")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!((requested_by, based_on, json.as_str()), (1, None, "{}"));
        // Two people can now hold a review under the same cache key.
        sqlx::raw_sql(
            "INSERT INTO users (id, github_id, login) VALUES (2, 2, 'b');
             INSERT INTO reviews (repo_id, pr_number, base_sha, head_sha, model, prompt_version, schema_version,
                                  requested_by, review_json)
             VALUES (1, 2, 'b', 'h', 'm', 2, 1, 2, '{}');",
        )
        .execute(&db)
        .await
        .unwrap();
    }
}
