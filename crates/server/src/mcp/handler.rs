//! MCP JSON-RPC frame handling for both transports.
//!
//! One frame in, at most one frame out: [`handle_frame`] takes a single
//! JSON-RPC message and returns the response to send, or `None` when the
//! frame was a notification and owes no reply. The function is pure with
//! respect to the streams — it never touches stdin or stdout — so the whole
//! protocol surface is testable without spawning a client.
//!
//! ## Scope
//!
//! Implemented: `initialize`, `notifications/initialized`, `ping`,
//! `tools/list`, and `tools/call`. Everything else is refused with
//! `-32601 Method not found`. Resources, prompts, sampling, roots, and
//! completions are deliberately absent: this server exposes four tools and
//! declares no other capability. Batch requests are not supported — the MCP
//! specification dropped them — and an array frame is rejected as an
//! invalid request.
//!
//! ## Errors
//!
//! Protocol-level failures are JSON-RPC errors: malformed frames, unknown
//! methods, and calls that name no tool or an unknown tool. Failures *of a
//! tool* — arguments that do not fit the schema, a file the report does not
//! know — are `isError: true` results instead, because the tool ran and is
//! reporting a bad input back to the model. A missing or unreadable
//! coverage report is an `isError` result too: the server is up, the data
//! is not.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::Config;
use code_cov_core::model::{FormatId, Report};
use code_cov_core::registry::default_registry;

use super::tool::{tool_definitions, tool_names};
use super::tools;

/// The protocol version this server speaks when the client does not name
/// one we support.
const PROTOCOL_VERSION: &str = "2025-06-18";
/// Protocol versions this server understands, newest first.
const SUPPORTED_PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

pub(crate) const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// Handle one JSON-RPC frame, returning the response frame to send.
///
/// `None` means the frame was a notification (or an unknown notification),
/// which owes no reply.
#[must_use]
pub fn handle_frame(frame: &str, config: &Config) -> Option<Value> {
    let parsed: Value = match serde_json::from_str(frame) {
        Ok(value) => value,
        Err(error) => {
            return Some(error_response(
                Value::Null,
                PARSE_ERROR,
                format!("Parse error: {error}"),
            ));
        }
    };

    let object = match parsed.as_object() {
        Some(object) => object,
        None => {
            return Some(error_response(
                Value::Null,
                INVALID_REQUEST,
                "Invalid Request: expected a JSON object.".to_string(),
            ));
        }
    };

    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(error_response(
            id_of(object),
            INVALID_REQUEST,
            "Invalid Request: missing or unsupported jsonrpc version.".to_string(),
        ));
    }

    let id = id_of(object);
    let is_request = object.get("id").is_some();
    let method = match object.get("method").and_then(Value::as_str) {
        Some(method) => method,
        None => {
            return reject(
                is_request,
                id,
                INVALID_REQUEST,
                "Invalid Request: missing method.".to_string(),
            );
        }
    };
    let params = object.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => match initialize(&params) {
            Ok(result) => Some(success_response(id, result)),
            Err((code, message)) => Some(error_response(id, code, message)),
        },
        "ping" => Some(success_response(id, json!({}))),
        "tools/list" => Some(success_response(id, json!({ "tools": tool_definitions() }))),
        "tools/call" => match call_tool(&params, config) {
            Ok(result) => Some(success_response(id, result)),
            Err((code, message)) => Some(error_response(id, code, message)),
        },
        // Known notifications never draw a reply, request or not.
        "notifications/initialized" | "notifications/cancelled" => None,
        _ => reject(
            is_request,
            id,
            METHOD_NOT_FOUND,
            format!("Method not found: {method}."),
        ),
    }
}

/// Refuse a frame: answer with a JSON-RPC error when it was a request,
/// stay silent when it was a notification.
fn reject(is_request: bool, id: Value, code: i64, detail: String) -> Option<Value> {
    if is_request {
        Some(error_response(id, code, detail))
    } else {
        None
    }
}

/// Answer `initialize`, negotiating the protocol version.
fn initialize(params: &Value) -> Result<Value, (i64, String)> {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let version = match requested {
        Some(version) if SUPPORTED_PROTOCOL_VERSIONS.contains(&version) => version,
        _ => PROTOCOL_VERSION,
    };

    Ok(json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "code-cov-mcp", "version": env!("CARGO_PKG_VERSION") },
    }))
}

/// Run one `tools/call`, dispatching on the tool name.
fn call_tool(params: &Value, config: &Config) -> Result<Value, (i64, String)> {
    let name = params.get("name").and_then(Value::as_str).ok_or_else(|| {
        (
            INVALID_PARAMS,
            "tools/call requires a tool name.".to_string(),
        )
    })?;
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    match name {
        "coverage_summary" | "priority_targets" => {
            let args: ListArguments = match serde_json::from_value(arguments) {
                Ok(arguments) => arguments,
                Err(error) => return Ok(tool_error(&format!("Invalid arguments: {error}."))),
            };

            match load_report(config) {
                Ok((report, format)) => {
                    let (mut payload, tool_note) = match name {
                        "coverage_summary" => tools::coverage_summary(&report, config, args.limit),
                        _ => tools::priority_targets(&report, config, args.limit),
                    };
                    annotate(&mut payload, &report, format, config);

                    let mut notes: Vec<String> = Vec::new();
                    if let Some(limit) = args.limit
                        && limit > config.max_listed_files
                    {
                        notes.push(format!("limit clamped to {}.", config.max_listed_files));
                    }
                    if let Some(note) = tool_note {
                        notes.push(note);
                    }
                    if !notes.is_empty() {
                        payload["note"] = json!(notes.join(" "));
                    }
                    Ok(tool_result(&payload))
                }
                Err(message) => Ok(tool_error(&message)),
            }
        }
        "get_uncovered" => {
            let args: UncoveredArguments = match serde_json::from_value(arguments) {
                Ok(arguments) => arguments,
                Err(error) => return Ok(tool_error(&format!("Invalid arguments: {error}."))),
            };

            match load_report(config) {
                Ok((report, _)) => {
                    match tools::get_uncovered(&report, config, &args.file, args.context_lines) {
                        Ok(payload) => Ok(tool_result(&payload)),
                        Err(message) => Ok(tool_error(&message)),
                    }
                }
                Err(message) => Ok(tool_error(&message)),
            }
        }
        "check_coverage" => {
            let args: CheckArguments = match serde_json::from_value(arguments) {
                Ok(arguments) => arguments,
                Err(error) => return Ok(tool_error(&format!("Invalid arguments: {error}."))),
            };

            match load_report(config) {
                Ok((report, _)) => match tools::check_coverage(&report, &args.file, args.line) {
                    Ok(payload) => Ok(tool_result(&payload)),
                    Err(message) => Ok(tool_error(&message)),
                },
                Err(message) => Ok(tool_error(&message)),
            }
        }
        other => Err((
            INVALID_PARAMS,
            format!(
                "Unknown tool: {other}. This server exposes {}.",
                tool_names().join(", ")
            ),
        )),
    }
}

/// The `limit` argument shared by the list-shaped tools.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArguments {
    limit: Option<usize>,
}

/// The `get_uncovered` arguments.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UncoveredArguments {
    file: String,
    context_lines: Option<u32>,
}

/// The `check_coverage` arguments.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckArguments {
    file: String,
    line: Option<u32>,
}

/// Load and parse the configured report, mapping every failure to a
/// tool-facing message.
fn load_report(config: &Config) -> Result<(Report, FormatId), String> {
    let path = config
        .report
        .as_ref()
        .ok_or_else(|| missing_report_message(config))?;

    if !path.exists() {
        return Err(format!(
            "The configured coverage report {} does not exist. Point {} at a Clover or LCOV report, or place one of {} under {}.",
            path.display(),
            crate::config::REPORT_ENV,
            crate::config::REPORT_CANDIDATES.join(", "),
            config.root.display()
        ));
    }

    let registry = default_registry();
    let parser = registry.for_path(path).ok_or_else(|| {
        format!(
            "The report {} is not a recognized Clover or LCOV file.",
            path.display()
        )
    })?;

    let report = parser.parse(path, &config.root).map_err(|error| {
        format!(
            "Could not read the coverage report {}: {error}.",
            path.display()
        )
    })?;

    Ok((report, parser.format()))
}

/// The message when no report is configured and auto-detection found none.
fn missing_report_message(config: &Config) -> String {
    format!(
        "No coverage report found. Set CODE_COV_REPORT, or place one of {} under {}.",
        crate::config::REPORT_CANDIDATES.join(", "),
        config.root.display()
    )
}

/// Stamp the report's identity (path label and format) onto a list payload.
fn annotate(payload: &mut Value, report: &Report, format: FormatId, config: &Config) {
    payload["format"] = json!(format.as_str());
    payload["files_in_report"] = json!(report.files.len());
    if let Some(path) = config.report.as_ref() {
        let label = path
            .strip_prefix(&config.root)
            .map(|relative| relative.to_string_lossy().into_owned())
            .unwrap_or_else(|_| path.to_string_lossy().into_owned());
        payload["report"] = json!(label);
    }
}

/// Wrap a payload as a successful tool result.
fn tool_result(payload: &Value) -> Value {
    match serde_json::to_string(payload) {
        Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
        Err(error) => json!({
            "content": [{ "type": "text", "text": format!("Could not serialize the response: {error}.") }],
            "isError": true,
        }),
    }
}

/// Wrap a failure message as an `isError` tool result.
fn tool_error(message: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": message.to_string() }],
        "isError": true,
    })
}

fn id_of(object: &serde_json::Map<String, Value>) -> Value {
    object.get("id").cloned().unwrap_or(Value::Null)
}

fn success_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error_response(id: Value, code: i64, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{PARSE_ERROR, handle_frame};
    use crate::config::Config;

    fn config() -> Config {
        Config::from_lookup(|name| match name {
            crate::config::ROOT_ENV => Some("/tmp".to_string()),
            crate::config::REPORT_ENV => Some("does-not-exist.xml".to_string()),
            _ => None,
        })
    }

    #[test]
    fn initialize_negotiates_the_protocol_version() {
        let response = handle_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
            &config(),
        )
        .unwrap();

        assert_eq!(response["result"]["protocolVersion"], json!("2025-03-26"));
        assert_eq!(
            response["result"]["serverInfo"]["name"],
            json!("code-cov-mcp")
        );
        assert!(response["result"]["capabilities"]["tools"].is_object());
    }

    #[test]
    fn notifications_owe_no_reply() {
        assert!(
            handle_frame(
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                &config()
            )
            .is_none()
        );
    }

    #[test]
    fn arrays_and_bad_versions_are_invalid_requests() {
        let response = handle_frame("[]", &config()).unwrap();
        assert_eq!(response["error"]["code"], json!(super::INVALID_REQUEST));

        let response =
            handle_frame(r#"{"jsonrpc":"1.0","id":2,"method":"ping"}"#, &config()).unwrap();
        assert_eq!(response["error"]["code"], json!(super::INVALID_REQUEST));
    }

    #[test]
    fn malformed_json_is_a_parse_error() {
        let response = handle_frame("{not json", &config()).unwrap();
        assert_eq!(response["error"]["code"], json!(PARSE_ERROR));
    }

    #[test]
    fn unknown_methods_and_tools_are_refused_by_name() {
        let response = handle_frame(
            r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#,
            &config(),
        )
        .unwrap();
        assert_eq!(response["error"]["code"], json!(super::METHOD_NOT_FOUND));

        let response = handle_frame(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#,
            &config(),
        )
        .unwrap();
        assert_eq!(response["error"]["code"], json!(super::INVALID_PARAMS));
        let message = response["error"]["message"].as_str().unwrap();
        assert!(message.contains("coverage_summary"), "{message}");
    }

    #[test]
    fn a_missing_report_surfaces_as_a_tool_error_not_a_protocol_error() {
        let response = handle_frame(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"coverage_summary","arguments":{}}}"#,
            &config(),
        )
        .unwrap();

        assert_eq!(response["result"]["isError"], json!(true));
        let text = response["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("CODE_COV_REPORT"), "{text}");
    }

    #[test]
    fn tools_list_advertises_all_four() {
        let response = handle_frame(
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/list"}"#,
            &config(),
        )
        .unwrap();
        let tools = response["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 4);
    }
}
