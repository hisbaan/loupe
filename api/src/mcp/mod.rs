//! An MCP server (Streamable HTTP, stateless, JSON responses only) for the
//! user's own coding agent. It can write a guide to a pull request with its own
//! model and tools: `start_guide` hands it Loupe's prompt and input,
//! `submit_guide` takes the JSON back (see `guides/agent.rs`). And it can read
//! the user's agent notes on a pull request with `read_notes`, and resolve the
//! ones it addressed with `resolve_notes` (`notes/`).
//!
//! Authenticated with an agent token (`tokens.rs`), which acts as its user here
//! and nowhere else. The tools only read the pull request (with the user's own
//! GitHub token), store the user's own guide, record that notes were handed off
//! and mark the user's notes resolved (which the user can undo); they never
//! write to GitHub.

mod tokens;

use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{auth::CurrentUser, error::AppError, guides::agent, notes, state::AppState};

/// Newest first; the first is offered when a client asks for one we don't know.
const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

const SERVER_INSTRUCTIONS: &str = "Loupe helps people review GitHub pull requests with a guide: what the change does, \
what deserves attention and in what order, and the problems found in it. To write a guide for the user, call \
start_guide with the pull request, read every page of the input it returns (read_guide_input), write the guide \
following those instructions, and send it with submit_guide. The user reads the guide in Loupe. The user can also \
leave notes for you on a pull request's lines, or on what a guide says, in Loupe: to work on them, call read_notes \
with the pull request, and once you've addressed some, call resolve_notes with their numbers.";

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
            "name": "start_guide",
            "title": "Start a Loupe guide",
            "description": "Starts a guide to a GitHub pull request, which the user reads in Loupe to review it. \
                Returns Loupe's instructions and the pull request's diff, split into hunks with ids, as page 1 of \
                the input. Read the remaining pages with read_guide_input, then write the guide and call \
                submit_guide.",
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
            "name": "read_guide_input",
            "title": "Read more of a Loupe guide's input",
            "description": "Returns a page of a started guide's input.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "guide_id": { "type": "string", "description": "From start_guide." },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["guide_id", "page"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        },
        {
            "name": "submit_guide",
            "title": "Submit a Loupe guide",
            "description": "Submits the finished guide. Loupe checks it against the pull request: if it's \
                rejected, fix what the error says and submit again. It's saved privately for the user, who reads \
                it in Loupe.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "guide_id": { "type": "string", "description": "From start_guide." },
                    "model": {
                        "type": "string",
                        "description": "The model that wrote the guide, e.g. claude-opus-4-5 or gpt-5.1-codex."
                    },
                    "guide": agent::guide_schema()
                },
                "required": ["guide_id", "model", "guide"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false }
        },
        {
            "name": "read_notes",
            "title": "Read the user's Loupe notes",
            "description": "Returns the user's open notes for you on a pull request in Loupe, and its unresolved \
                GitHub review threads, as markdown pinned to the pull request's head commit. A note is either on \
                lines, shown with the code it's about, or on part of a guide to the pull request (an answer to one \
                of its questions, say), shown with the text it's about. Address them, then resolve the notes you \
                addressed with resolve_notes. Loupe records that you were given them, so after you push, the user \
                can see which ones your changes touched.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pull_request": {
                        "type": "string",
                        "description": "The pull request's GitHub URL (https://github.com/owner/repo/pull/123), its \
                            Loupe URL, or owner/repo#123."
                    },
                    "include_threads": {
                        "type": "boolean",
                        "description": "Include unresolved review threads from GitHub. Defaults to true."
                    },
                    "page": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Long notes come in pages; defaults to 1."
                    }
                },
                "required": ["pull_request"],
                "additionalProperties": false
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": true
            }
        },
        {
            "name": "resolve_notes",
            "title": "Resolve the user's Loupe notes",
            "description": "Marks notes from read_notes as resolved once you've addressed them, each with a \
                sentence on what you did. The user sees that you resolved them and what you said, and can reopen \
                them. Only resolve notes you actually addressed. GitHub review threads can't be resolved here.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pull_request": {
                        "type": "string",
                        "description": "The pull request's GitHub URL (https://github.com/owner/repo/pull/123), its \
                            Loupe URL, or owner/repo#123."
                    },
                    "notes": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 100,
                        "items": {
                            "type": "object",
                            "properties": {
                                "number": { "type": "integer", "description": "The note's number, from its heading." },
                                "resolution": {
                                    "type": "string",
                                    "description": "What you did about it, in a sentence or two."
                                }
                            },
                            "required": ["number", "resolution"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["pull_request", "notes"],
                "additionalProperties": false
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            }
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
        "start_guide" => agent::start(state, user, string("pull_request")?).await,
        "read_guide_input" => {
            let page = arguments
                .get("page")
                .and_then(Value::as_u64)
                .ok_or("Missing the page argument.")?;
            agent::read(state, user, string("guide_id")?, page as usize)
        }
        "submit_guide" => {
            let guide = arguments.get("guide").ok_or("Missing the guide argument.")?;
            agent::submit(state, user, string("guide_id")?, string("model")?, guide).await
        }
        "read_notes" => {
            let include_threads = arguments
                .get("include_threads")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let page = arguments.get("page").and_then(Value::as_u64).unwrap_or(1) as usize;
            read_notes(state, user, string("pull_request")?, include_threads, page).await
        }
        "resolve_notes" => {
            let notes = arguments.get("notes").ok_or("Missing the notes argument.")?;
            resolve_notes(state, user, string("pull_request")?, notes).await
        }
        _ => Err(format!("Unknown tool {name}.")),
    }
}

async fn read_notes(
    state: &AppState,
    user: &CurrentUser,
    pull_request: &str,
    include_threads: bool,
    page: usize,
) -> Result<String, String> {
    let (owner, repo, number) = agent::parse_pull_request(pull_request).ok_or(
        "Give the pull request as a GitHub URL (https://github.com/owner/repo/pull/123) or as owner/repo#123.",
    )?;
    let markdown = notes::for_agent(state, user, &owner, &repo, number, include_threads, None, true)
        .await
        .map_err(|err| agent_error("reading notes for an agent", err))?;
    let pages = agent::paginate(&markdown);
    let total = pages.len();
    if page == 0 || page > total {
        return Err(format!("Pages run from 1 to {total}."));
    }
    if total == 1 {
        return Ok(markdown);
    }
    let mut out = format!("Page {page} of {total}.");
    if page < total {
        out.push_str(&format!(
            " Read every page (read_notes with page {}) before starting.",
            page + 1
        ));
    }
    out.push_str("\n\n");
    out.push_str(&pages[page - 1]);
    Ok(out)
}

#[derive(Deserialize)]
struct ResolvedNote {
    number: i64,
    resolution: Option<String>,
}

async fn resolve_notes(
    state: &AppState,
    user: &CurrentUser,
    pull_request: &str,
    notes: &Value,
) -> Result<String, String> {
    let (owner, repo, number) = agent::parse_pull_request(pull_request).ok_or(
        "Give the pull request as a GitHub URL (https://github.com/owner/repo/pull/123) or as owner/repo#123.",
    )?;
    let resolved: Vec<ResolvedNote> = serde_json::from_value(notes.clone())
        .map_err(|_| "Give notes as a list of { number, resolution }, with the numbers from read_notes.")?;
    let resolved: Vec<notes::Resolved> = resolved
        .into_iter()
        .map(|n| notes::Resolved {
            number: n.number,
            resolution: n.resolution,
        })
        .collect();
    notes::resolve_for_agent(state, user, &owner, &repo, number, &resolved)
        .await
        .map_err(|err| agent_error("resolving notes for an agent", err))
}

/// An error as a message for the agent; internal ones are logged, not shown.
fn agent_error(doing: &str, err: AppError) -> String {
    match err {
        AppError::Internal(_) => {
            tracing::error!("{doing}: {err:#}");
            "Something went wrong".to_owned()
        }
        other => other.to_string(),
    }
}
