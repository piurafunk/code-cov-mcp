//! The stateless HTTP MCP transport: a thin, JSON-only adapter over the
//! shared frame handler.
//!
//! [`json_body`] guards the request before the handler sees it. A POST
//! whose content type is not `application/json` is refused with `415`;
//! a body that fails to load — malformed JSON included — is answered
//! with a JSON-RPC `-32700` parse error under a `400`, never the
//! framework's own error shape. Only once the body loads does the
//! request reach [`frame`], which reads the exact bytes and hands them
//! to the same [`handle_frame`](super::handler::handle_frame) the STDIO
//! transport uses, so both paths agree on every protocol verdict by
//! construction.
//!
//! The transport is stateless: no `Mcp-Session-Id`, no termination, and
//! `GET`/`DELETE` on the endpoint answer `405` from the router. Every
//! JSON-RPC verdict travels under `200` in the response body; only the
//! pre-JSON-RPC rejections — `-32700`, `415`, `405` — surface as HTTP
//! errors. A frame that owes no reply, such as a bare notification,
//! gets an empty `202`. Streaming (`text/event-stream`) and sessions
//! were considered and rejected: there is no long-running work to
//! stream, so there is nothing for a session to carry.

use laravel::http::{IntoResponse, Json, Next, Request, Response, StatusCode, header, middleware};
use serde_json::{Value, json};

use super::handler::{PARSE_ERROR, handle_frame};
use crate::config::Config;

/// Guard the endpoint's body: refuse foreign content types, and turn a
/// body that fails to load into a `-32700` parse error instead of the
/// framework's own rejection.
#[middleware]
pub async fn json_body(mut request: Request, next: Next) -> Response {
    if !is_json(request.header(header::CONTENT_TYPE)) {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }

    if request.load_input().await.is_err() {
        return parse_error();
    }

    next.run(request).await
}

/// Answer one JSON-RPC frame carried by the request body with a single
/// JSON response frame.
pub async fn frame(request: Request) -> Response {
    let config = Config::from_env();

    let frame = request
        .content()
        .and_then(|bytes| std::str::from_utf8(bytes).ok());
    let Some(frame) = frame else {
        return parse_error();
    };

    match handle_frame(frame, &config) {
        Some(response) => {
            // Once the envelope parsed, the JSON-RPC layer owns the
            // semantics: only its parse failure surfaces as an HTTP
            // error, and every other verdict rides a 200.
            let parse_failure =
                response.pointer("/error/code").and_then(Value::as_i64) == Some(PARSE_ERROR);
            let status = if parse_failure {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::OK
            };

            Json(response).with_status(status)
        }
        // A notification owes no reply; 202 says the frame was accepted.
        None => StatusCode::ACCEPTED.into_response(),
    }
}

/// Whether a content-type header names `application/json`, ignoring
/// parameters such as a charset.
fn is_json(content_type: Option<&str>) -> bool {
    content_type.is_some_and(|value| {
        value
            .split(';')
            .next()
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
    })
}

/// The `-32700` parse error every pre-JSON-RPC rejection shares.
fn parse_error() -> Response {
    Json(json!({
        "jsonrpc": "2.0",
        "id": Value::Null,
        "error": {
            "code": PARSE_ERROR,
            "message": "Parse error: the request body is not valid JSON.",
        },
    }))
    .with_status(StatusCode::BAD_REQUEST)
}
