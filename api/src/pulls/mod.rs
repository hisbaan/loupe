//! Pull request data for the diff view, its stack, and the home page list.

mod list;
pub mod stack;

pub use list::PullListCache;
pub use stack::{Stack, fetch_stack};

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::CurrentUser,
    error::{AppError, AppResult},
    github::{self, get_json},
    prepass::{self, FileAnalysis, FileInput},
    source::{self, Reader, Source},
    state::AppState,
};

/// GitHub stops returning files after 3000 (30 pages of 100).
const MAX_FILE_PAGES: u32 = 30;
/// Files read in full to finish the pre-pass, per pull request.
const MAX_HEAD_FILES: usize = 50;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/pulls", get(list::list))
        .route("/repos/{owner}/{repo}/pulls/{number}", get(get_pull))
        .route("/repos/{owner}/{repo}/pulls/{number}/stack", get(stack::get_stack))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Repo {
    pub id: i64,
    pub full_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitRef {
    #[serde(rename = "ref")]
    pub name: String,
    pub sha: String,
    pub repo: Option<Repo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Author {
    pub login: String,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub body: Option<String>,
    pub state: String,
    pub draft: Option<bool>,
    pub html_url: String,
    pub user: Author,
    pub base: GitRef,
    pub head: GitRef,
    /// Totals for the whole pull request, including files past the 3000 GitHub lists.
    #[serde(default)]
    pub additions: u64,
    #[serde(default)]
    pub deletions: u64,
    #[serde(default)]
    pub changed_files: u64,
    #[serde(default)]
    pub commits: u64,
    /// ISO 8601.
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    /// People and teams asked to review who haven't yet.
    #[serde(default)]
    pub requested_reviewers: Vec<Author>,
    #[serde(default)]
    pub requested_teams: Vec<Team>,
    #[serde(default)]
    pub labels: Vec<Label>,
    /// Whether it merges cleanly. GitHub works this out in the background, so
    /// it's `None` until it has (and once it's merged).
    #[serde(default)]
    pub mergeable: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Team {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Label {
    pub name: String,
    /// Hex without `#`, chosen by whoever made the label.
    pub color: String,
}

impl Pull {
    /// The repository the pull request targets; guides are keyed by it.
    pub fn repo_id(&self) -> AppResult<i64> {
        self.base
            .repo
            .as_ref()
            .map(|r| r.id)
            .ok_or_else(|| AppError::Internal(anyhow::anyhow!("pull request has no base repository")))
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PullFile {
    pub filename: String,
    pub previous_filename: Option<String>,
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    /// Absent for binary files and diffs GitHub considers too large.
    pub patch: Option<String>,
    /// The file's blob at the head commit.
    #[serde(default, skip_serializing)]
    pub sha: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AnalyzedFile {
    #[serde(flatten)]
    pub file: PullFile,
    pub analysis: FileAnalysis,
}

#[derive(Debug, Serialize)]
pub struct PullResponse {
    pub pull: Pull,
    pub files: Vec<AnalyzedFile>,
    pub truncated: bool,
}

/// Fetches a pull request and its files with `token` and runs the pre-pass.
/// Because the token is the requesting user's, a successful fetch is also the
/// access check for anything cached about this pull request.
pub async fn fetch_pull(
    state: &AppState,
    token: &str,
    owner: &str,
    repo: &str,
    number: u64,
) -> AppResult<PullResponse> {
    let pull = fetch_pull_only(state, token, owner, repo, number).await?;
    let base = format!("/repos/{owner}/{repo}/pulls/{number}");

    let mut files = Vec::new();
    let mut truncated = true;
    for page in 1..=MAX_FILE_PAGES {
        let batch: Vec<PullFile> = get_json(state, token, &format!("{base}/files?per_page=100&page={page}")).await?;
        let last = batch.len() < 100;
        files.extend(batch);
        if last {
            truncated = false;
            break;
        }
    }

    let mut files: Vec<AnalyzedFile> = files
        .into_iter()
        .map(|file| {
            let analysis = prepass::analyze(FileInput {
                filename: &file.filename,
                status: &file.status,
                patch: file.patch.as_deref(),
            });
            AnalyzedFile { file, analysis }
        })
        .collect();
    recheck_with_head(state, token, &pull, &mut files).await;

    Ok(PullResponse { pull, files, truncated })
}

/// Finishes the pre-pass where the patch alone isn't enough (a hunk inside an
/// import block that opens above it) by reading those files at the head commit.
/// Best effort: a file that can't be read just keeps its hunks as code.
async fn recheck_with_head(state: &AppState, token: &str, pull: &Pull, files: &mut [AnalyzedFile]) {
    let wanted: Vec<&mut AnalyzedFile> = files
        .iter_mut()
        .filter(|f| f.file.status != "removed" && f.file.sha.is_some() && f.analysis.wants_head(&f.file.filename))
        .take(MAX_HEAD_FILES)
        .collect();
    if wanted.is_empty() {
        return;
    }
    let Ok(source) = Source::new(state.clone(), token.to_owned(), pull) else {
        return;
    };
    let reads = wanted.into_iter().map(|f| {
        let source = &source;
        async move {
            let entry = source::Entry {
                path: f.file.filename.clone(),
                sha: f.file.sha.clone().unwrap_or_default(),
                size: 0,
            };
            match source.blob(&entry).await {
                Ok(content) if content.len() as u64 <= source::MAX_BLOB_BYTES => {
                    if let Ok(text) = std::str::from_utf8(&content) {
                        f.analysis.recheck_with_head(&f.file.filename, text);
                    }
                }
                Ok(_) => {}
                Err(err) => tracing::warn!("reading {} for the pre-pass: {err}", f.file.filename),
            }
        }
    });
    futures_util::future::join_all(reads).await;
}

/// Fetches just the pull request, without its files. Like [`fetch_pull`], a
/// successful fetch with the user's token is the access check.
pub async fn fetch_pull_only(state: &AppState, token: &str, owner: &str, repo: &str, number: u64) -> AppResult<Pull> {
    if !is_github_name(owner) || !is_github_name(repo) {
        return Err(AppError::BadRequest("invalid owner or repo".into()));
    }
    get_json(state, token, &format!("/repos/{owner}/{repo}/pulls/{number}")).await
}

async fn get_pull(
    user: CurrentUser,
    State(state): State<AppState>,
    Path((owner, repo, number)): Path<(String, String, u64)>,
) -> AppResult<Json<PullResponse>> {
    let token = github::user_token(&state, user.id).await?;
    Ok(Json(fetch_pull(&state, &token, &owner, &repo, number).await?))
}

/// GitHub owner/repo names: alphanumerics, `-`, `_`, `.`; keeps arbitrary
/// path segments out of API URLs.
pub(crate) fn is_github_name(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}
