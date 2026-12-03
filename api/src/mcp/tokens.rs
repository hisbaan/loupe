//! Tokens for coding agents: created and revoked in the browser with a session,
//! used only as bearer tokens on the MCP endpoint. Only their hash is stored.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::CurrentUser,
    crypto::{random_token, sha256},
    error::{AppError, AppResult},
    state::AppState,
};

const MAX_TOKENS: i64 = 20;
const MAX_NAME_CHARS: usize = 60;
/// Distinguishes Loupe's tokens in config files and secret scanners.
const PREFIX: &str = "loupe_";

#[derive(Serialize, sqlx::FromRow)]
pub struct AgentToken {
    id: i64,
    name: String,
    created_at: i64,
    last_used_at: Option<i64>,
}

#[derive(Serialize)]
pub struct TokenList {
    tokens: Vec<AgentToken>,
}

pub async fn list(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<TokenList>> {
    let tokens = sqlx::query_as(
        "SELECT id, name, created_at, last_used_at FROM agent_tokens WHERE user_id = ? ORDER BY created_at DESC",
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(TokenList { tokens }))
}

#[derive(Deserialize)]
pub struct NewToken {
    name: String,
}

#[derive(Serialize)]
pub struct CreatedToken {
    /// Shown once; only its hash is kept.
    token: String,
    record: AgentToken,
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(body): Json<NewToken>,
) -> AppResult<Json<CreatedToken>> {
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(AppError::BadRequest(format!(
            "name the token (at most {MAX_NAME_CHARS} characters)"
        )));
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM agent_tokens WHERE user_id = ?")
        .bind(user.id)
        .fetch_one(&state.db)
        .await?;
    if count >= MAX_TOKENS {
        return Err(AppError::BadRequest(format!(
            "you already have {MAX_TOKENS} agent tokens; revoke one first"
        )));
    }
    let token = format!("{PREFIX}{}", random_token());
    let record = sqlx::query_as(
        "INSERT INTO agent_tokens (user_id, name, token_hash) VALUES (?, ?, ?)
         RETURNING id, name, created_at, last_used_at",
    )
    .bind(user.id)
    .bind(name)
    .bind(sha256(&token))
    .fetch_one(&state.db)
    .await?;
    Ok(Json(CreatedToken { token, record }))
}

pub async fn revoke(State(state): State<AppState>, user: CurrentUser, Path(id): Path<i64>) -> AppResult<StatusCode> {
    let deleted = sqlx::query("DELETE FROM agent_tokens WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    match deleted.rows_affected() {
        0 => Err(AppError::NotFound),
        _ => Ok(StatusCode::NO_CONTENT),
    }
}

/// The user an `Authorization: Bearer` agent token belongs to. Deliberately not
/// an extractor: only the MCP endpoint accepts these tokens.
pub async fn authenticate(state: &AppState, headers: &HeaderMap) -> AppResult<CurrentUser> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
        .filter(|token| token.starts_with(PREFIX))
        .ok_or(AppError::Unauthorized)?;
    let (token_id, user): (i64, CurrentUser) = sqlx::query_as::<_, (i64, i64, String, Option<String>)>(
        "SELECT t.id, u.id, u.login, u.avatar_url FROM agent_tokens t JOIN users u ON u.id = t.user_id
         WHERE t.token_hash = ?",
    )
    .bind(sha256(token))
    .fetch_optional(&state.db)
    .await?
    .map(|(token_id, id, login, avatar_url)| (token_id, CurrentUser { id, login, avatar_url }))
    .ok_or(AppError::Unauthorized)?;
    // At most once a minute, so a busy agent doesn't write on every call.
    sqlx::query(
        "UPDATE agent_tokens SET last_used_at = unixepoch()
         WHERE id = ? AND (last_used_at IS NULL OR last_used_at < unixepoch() - 60)",
    )
    .bind(token_id)
    .execute(&state.db)
    .await?;
    Ok(user)
}
