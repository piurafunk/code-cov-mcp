//! The MCP tool definitions this server advertises.
//!
//! The JSON below is the tool contract documented in `docs/mcp-tools.md`,
//! kept verbatim so both transports advertise exactly what the docs
//! promise. A test asserts the embedded schemas equal the documented ones,
//! fence for fence.

use std::sync::OnceLock;

use serde_json::Value;

/// The `coverage_summary` contract.
const COVERAGE_SUMMARY_JSON: &str = r#"{
  "name": "coverage_summary",
  "description": "Coverage totals for the whole report plus the least-covered files. This is the cheapest way to orient: it never returns per-line data. Paths are repo-relative.",
  "inputSchema": {
    "type": "object",
    "additionalProperties": false,
    "properties": {
      "limit": {
        "type": "integer",
        "minimum": 1,
        "description": "How many least-covered files to list. Defaults to the server's configured limit (10); values above the server's hard cap (50) are clamped."
      }
    }
  }
}"#;

/// The `priority_targets` contract.
const PRIORITY_TARGETS_JSON: &str = r#"{
  "name": "priority_targets",
  "description": "Files ranked by how many uncovered statements they carry, most first: where testing effort pays off most. Never returns per-line data.",
  "inputSchema": {
    "type": "object",
    "additionalProperties": false,
    "properties": {
      "limit": {
        "type": "integer",
        "minimum": 1,
        "description": "How many files to rank. Defaults to the server's configured limit (10); values above the server's hard cap (50) are clamped."
      }
    }
  }
}"#;

/// The `get_uncovered` contract.
const GET_UNCOVERED_JSON: &str = r#"{
  "name": "get_uncovered",
  "description": "For one file: the uncovered statement lines as compressed ranges (like \"12-45, 78\") plus short source snippets around each gap. Snippets are dropped, with a note, when they would exceed the server's line budget. An unknown file errors with the closest known paths.",
  "inputSchema": {
    "type": "object",
    "additionalProperties": false,
    "required": ["file"],
    "properties": {
      "file": {
        "type": "string",
        "description": "Repo-relative path (e.g. \"src/Foo.php\"). A unique path suffix or bare filename also resolves."
      },
      "context_lines": {
        "type": "integer",
        "minimum": 0,
        "description": "Source lines of context around each uncovered line for the snippets. Defaults to 1; clamped to 3."
      }
    }
  }
}"#;

/// The `check_coverage` contract.
const CHECK_COVERAGE_JSON: &str = r#"{
  "name": "check_coverage",
  "description": "The cheapest call: one file's statement counts and percent, or — with a line number — that line's status, distinguishing \"uncovered\" (instrumented, never ran) from \"not_instrumented\" (the report has no record of the line).",
  "inputSchema": {
    "type": "object",
    "additionalProperties": false,
    "required": ["file"],
    "properties": {
      "file": {
        "type": "string",
        "description": "Repo-relative path (e.g. \"src/Foo.php\"). A unique path suffix or bare filename also resolves."
      },
      "line": {
        "type": "integer",
        "minimum": 1,
        "description": "Check this specific line instead of only the file totals."
      }
    }
  }
}"#;

/// Every tool definition, in advertisement order.
#[must_use]
pub fn tool_definitions() -> Vec<Value> {
    static DEFINITIONS: OnceLock<Vec<Value>> = OnceLock::new();

    DEFINITIONS
        .get_or_init(|| {
            [
                COVERAGE_SUMMARY_JSON,
                PRIORITY_TARGETS_JSON,
                GET_UNCOVERED_JSON,
                CHECK_COVERAGE_JSON,
            ]
            .iter()
            .map(|definition| {
                serde_json::from_str(definition).expect("embedded tool definition is valid JSON")
            })
            .collect()
        })
        .clone()
}

/// The tool names, in advertisement order.
#[must_use]
pub fn tool_names() -> Vec<&'static str> {
    vec![
        "coverage_summary",
        "priority_targets",
        "get_uncovered",
        "check_coverage",
    ]
}

#[cfg(test)]
mod tests {
    use super::tool_definitions;
    use serde_json::Value;

    #[test]
    fn every_definition_parses_with_a_name_and_schema() {
        for definition in tool_definitions() {
            assert!(definition.get("name").and_then(Value::as_str).is_some());
            assert!(definition.get("inputSchema").is_some());
        }
    }
}
