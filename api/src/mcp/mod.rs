//! An MCP server (Streamable HTTP, stateless, JSON responses only) that lets the
//! user's own coding agent review a pull request with its own model and tools:
//! `start_review` hands it Loupe's prompt and input, `submit_review` takes the
//! JSON back. See `reviews/agent.rs`.
//!
//! Authenticated with an agent token (`tokens.rs`), which acts as its user here
//! and nowhere else. The tools only read the pull request (with the user's own
//! GitHub token) and store the user's own review; they never write to GitHub.

mod tokens;

use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde_json::{Value, json};

use crate::{auth::CurrentUser, error::AppError, reviews::agent, state::AppState};

/// Newest first; the first is offered when a client asks for one we don't know.
const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

const SERVER_INSTRUCTIONS: &str = "Loupe shows guided reviews of GitHub pull requests. To review one for the user, \
call start_review with the pull request, read every page of the input it returns (read_review_input), review the \
change following those instructions, and send the result with submit_review. The user reads the review in Loupe.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mcp", post(handle).get(no_stream).delete(no_stream))
        .route("/agent-tokens", get(tokens::list).post(tokens::create))
        .route("/agent-tokens/{id}", delete(tokens::revoke))
}

/// Stateless: no server-sent event stream and no sessions to end.
async fn no_stream() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

async fn handle(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    // Agents don't send an Origin; a browser page on another site would.
    if let Some(origin) = headers.get(header::ORIGIN)
        && origin.as_bytes() != state.config.public_url.as_bytes()
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let user = match tokens::authenticate(&state, &headers).await {
        Ok(user) => user,
        Err(AppError::Unauthorized) => {
            let mut response = (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "missing or unknown agent token; create one in Loupe's settings" })),
            )
                .into_response();
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static("Bearer error=\"invalid_token\""),
            );
            return response;
        }
        Err(err) => return err.into_response(),
    };

    let message: Value = match serde_json::from_slice(&body) {
        Ok(message) => message,
        Err(_) => return Json(rpc_error(Value::Null, -32700, "Parse error")).into_response(),
    };
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        // A response to a request we never make, or a batch (no longer part of MCP).
        return match message.is_object() {
            true => StatusCode::ACCEPTED.into_response(),
            false => Json(rpc_error(Value::Null, -32600, "Invalid request")).into_response(),
        };
    };
    // Notifications get no answer.
    let Some(id) = message.get("id").cloned() else {
        return StatusCode::ACCEPTED.into_response();
    };
    let params = message.get("params").cloned().unwrap_or(Value::Null);

    let reply = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|v| PROTOCOL_VERSIONS.contains(v))
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            rpc_result(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "loupe", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": SERVER_INSTRUCTIONS,
                }),
            )
        }
        "ping" => rpc_result(id, json!({})),
        "tools/list" => rpc_result(id, json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
            let result = call_tool(&state, &user, name, &arguments).await;
            let (text, is_error) = match result {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            rpc_result(
                id,
                json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }),
            )
        }
        _ => rpc_error(id, -32601, "Method not found"),
    };
    Json(reply).into_response()
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "start_review",
            "title": "Start a Loupe review",
            "description": "Starts a guided review of a GitHub pull request. Returns Loupe's review instructions and \
                the pull request's diff, split into hunks with ids, as page 1 of the input. Read the remaining pages \
                with read_review_input, then review and call submit_review.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pull_request": {
                        "type": "string",
                        "description": "The pull request's GitHub URL (https://github.com/owner/repo/pull/123), its \
                            Loupe URL, or owner/repo#123."
                    }
                },
                "required": ["pull_request"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        },
        {
            "name": "read_review_input",
            "title": "Read more of a Loupe review's input",
            "description": "Returns a page of a started review's input.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "review_id": { "type": "string", "description": "From start_review." },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["review_id", "page"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        },
        {
            "name": "submit_review",
            "title": "Submit a Loupe review",
            "description": "Submits the finished review. Loupe checks it against the pull request: if it's \
                rejected, fix what the error says and submit again. It's saved privately for the user, who reads \
                it in Loupe.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "review_id": { "type": "string", "description": "From start_review." },
                    "model": {
                        "type": "string",
                        "description": "The model that wrote the review, e.g. claude-opus-4-5 or gpt-5.1-codex."
                    },
                    "review": agent::review_schema()
                },
                "required": ["review_id", "model", "review"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false }
        }
    ])
}

/// Errors are messages for the agent: safe to show, and specific enough to act on.
async fn call_tool(state: &AppState, user: &CurrentUser, name: &str, arguments: &Value) -> Result<String, String> {
    let string = |key: &str| {
        arguments
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("Missing the {key} argument."))
    };
    match name {
        "start_review" => agent::start(state, user, string("pull_request")?).await,
        "read_review_input" => {
            let page = arguments
                .get("page")
                .and_then(Value::as_u64)
                .ok_or("Missing the page argument.")?;
            agent::read(state, user, string("review_id")?, page as usize)
        }
        "submit_review" => {
            let review = arguments.get("review").ok_or("Missing the review argument.")?;
            agent::submit(state, user, string("review_id")?, string("model")?, review).await
        }
        _ => Err(format!("Unknown tool {name}.")),
    }
}
