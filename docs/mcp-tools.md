# MCP tool reference

`code-cov-mcp` answers targeted code-coverage questions from a coverage
report already on disk (Clover XML or LCOV). It never runs your test suite
and never opens your source files: the report is the only data source, which
keeps every call cheap and safe.

The server advertises four tools. The JSON below is the exact contract each
`tools/list` response carries — a test asserts the two stay identical,
fence for fence, so edit both together or the build fails.

Paths in every response are repo-relative (e.g. `src/Foo.php`), normalized
from whatever form the report recorded (absolute, Windows, or relative).

## `coverage_summary`

Coverage totals for the whole report plus the least-covered files. This is
the cheapest way to orient: it never returns per-line data.

```json
{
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
}
```

A response payload carries `statements`, `covered`, `percent` totals, the
listed files (each with `path`, `statements`, `covered`, `uncovered`,
`percent`), plus the report's `format` and `report` label.

## `priority_targets`

Files ranked by how many uncovered statements they carry, most first: where
testing effort pays off most. Never returns per-line data.

```json
{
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
}
```

## `get_uncovered`

For one file: the uncovered statement lines as compressed ranges (like
`"12-45, 78"`) plus short source snippets around each gap. Snippets are
dropped, with a note, when they would exceed the server's line budget. An
unknown file errors with the closest known paths.

```json
{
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
}
```

`get_uncovered` reads source files under the project root to build its
snippets — it is the one tool that touches anything besides the report, and
even then read-only.

## `check_coverage`

The cheapest call: one file's statement counts and percent, or — with a line
number — that line's status, distinguishing `"uncovered"` (instrumented,
never ran) from `"not_instrumented"` (the report has no record of the line).

```json
{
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
}
```

A line-status response carries `status` of `"covered"`, `"uncovered"`, or
`"not_instrumented"`.

## Errors

Tool-level problems (missing report, unknown file, unparsable report) come
back as a normal tool result with `isError: true` and a human-readable
message — not as JSON-RPC protocol errors — so a client's model can read
them and retry sensibly. Protocol-level problems (malformed JSON, unknown
method) are ordinary JSON-RPC errors.