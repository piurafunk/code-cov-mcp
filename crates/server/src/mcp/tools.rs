//! The four coverage tools, as pure functions over a parsed [`Report`].
//!
//! Each function takes what it needs — the report, the [`Config`], and the
//! call's arguments — and returns either the JSON payload to send as the
//! tool result or the error message for an `isError` result. Nothing here
//! touches JSON-RPC, the file streams, or the environment beyond `Config`,
//! so the whole tool surface is testable with an in-memory report.

use std::path::Path;

use serde_json::{Value, json};

use code_cov_core::model::{FileCoverage, Metrics, Report};
use code_cov_core::ranges::compress_ranges;

use crate::config::Config;
use code_cov_core::normalize::normalize_reported_path;

/// Context lines a snippet may ask for at most; more is never useful.
const MAX_CONTEXT_LINES: u32 = 3;

/// How many candidate paths an unknown-file error may suggest.
const MAX_SUGGESTIONS: usize = 5;

/// `coverage_summary`: report totals plus the least-covered files.
#[must_use]
pub fn coverage_summary(
    report: &Report,
    config: &Config,
    limit: Option<usize>,
) -> (Value, Option<String>) {
    let listed = limit
        .unwrap_or(config.max_listed_files)
        .min(config.max_listed_files);
    let totals = report.totals();
    let note = list_note(report, |file| file.metrics.statements > 0);

    let mut least_covered: Vec<&FileCoverage> = report
        .files
        .iter()
        .filter(|file| file.metrics.statements > 0)
        .collect();
    // Least-covered first: by percent, then by raw uncovered statements.
    least_covered.sort_by(|a, b| {
        a.metrics
            .percent()
            .unwrap_or(0.0)
            .total_cmp(&b.metrics.percent().unwrap_or(0.0))
            .then_with(|| b.uncovered_statements().cmp(&a.uncovered_statements()))
            .then_with(|| a.path.cmp(&b.path))
    });
    least_covered.truncate(listed);

    let payload = json!({
        "totals": file_entry_metrics(&totals),
        "files": report.files.len(),
        "listed": least_covered.len(),
        "least_covered": least_covered.iter().map(|file| file_entry(file)).collect::<Vec<_>>(),
    });

    (payload, note)
}

/// `priority_targets`: files ranked by uncovered statement count.
#[must_use]
pub fn priority_targets(
    report: &Report,
    config: &Config,
    limit: Option<usize>,
) -> (Value, Option<String>) {
    let listed = limit
        .unwrap_or(config.max_listed_files)
        .min(config.max_listed_files);
    let note = list_note(report, |file| file.metrics.statements > 0);

    let mut ranked: Vec<&FileCoverage> = report
        .files
        .iter()
        .filter(|file| file.uncovered_statements() > 0)
        .collect();
    ranked.sort_by(|a, b| {
        b.uncovered_statements()
            .cmp(&a.uncovered_statements())
            .then_with(|| a.path.cmp(&b.path))
    });
    ranked.truncate(listed);

    let payload = json!({
        "limit": listed,
        "targets": ranked.iter().map(|file| file_entry(file)).collect::<Vec<_>>(),
    });

    (payload, note)
}

/// `get_uncovered`: compressed uncovered-line ranges for one file, with
/// optional source snippets.
pub fn get_uncovered(
    report: &Report,
    config: &Config,
    file: &str,
    context_lines: Option<u32>,
) -> Result<Value, String> {
    let file = resolve_file(report, file)?;
    let uncovered = file.uncovered_lines();

    let mut payload = json!({
        "path": file.path.to_string_lossy(),
        "percent": file.metrics.percent(),
        "uncovered_statements": file.uncovered_statements(),
        "uncovered_ranges": compress_ranges(&uncovered),
        "uncovered_count": uncovered.len(),
    });

    // Snippets are best-effort: the ranges above are the answer, the code
    // is a courtesy that gets dropped when it would not fit the budget.
    let requested_context = context_lines.unwrap_or(1);
    let context = requested_context.min(MAX_CONTEXT_LINES);
    match snippets(config, file, &uncovered, context) {
        Ok(snippets) => {
            payload["snippets"] = Value::Array(snippets);
            if requested_context > MAX_CONTEXT_LINES {
                payload["note"] = json!(format!("context_lines clamped to {MAX_CONTEXT_LINES}."));
            }
        }
        Err(note) => {
            payload["snippet_note"] = json!(note);
        }
    }

    Ok(payload)
}

/// `check_coverage`: file-level counts, or one line's status.
pub fn check_coverage(report: &Report, file: &str, line: Option<u32>) -> Result<Value, String> {
    let found = resolve_file(report, file)?;

    let mut payload = json!({
        "path": found.path.to_string_lossy(),
        "statements": found.metrics.statements,
        "covered": found.metrics.covered,
        "uncovered": found.uncovered_statements(),
        "percent": found.metrics.percent(),
    });

    if let Some(num) = line {
        match found.line(num) {
            Some(line) => {
                let status = if line.uncovered() {
                    "uncovered"
                } else {
                    "covered"
                };
                payload["line"] = json!({
                    "num": line.num,
                    "kind": format!("{:?}", line.kind).to_lowercase(),
                    "status": status,
                    "hits": line.hits,
                });
            }
            None => {
                payload["line"] = json!({
                    "num": num,
                    "status": "not_instrumented",
                    "note": "The report has no coverage record for this line: it is not executable, or it is excluded from coverage.",
                });
            }
        }
    }

    Ok(payload)
}

/// One file's list entry, shared by the list-shaped tools.
fn file_entry(file: &FileCoverage) -> Value {
    json!({
        "path": file.path.to_string_lossy(),
        "statements": file.metrics.statements,
        "covered": file.metrics.covered,
        "uncovered": file.uncovered_statements(),
        "percent": file.metrics.percent(),
    })
}

/// The metrics block, shared by totals.
fn file_entry_metrics(metrics: &Metrics) -> Value {
    json!({
        "statements": metrics.statements,
        "covered": metrics.covered,
        "uncovered": metrics.uncovered(),
        "percent": metrics.percent(),
    })
}

/// The exclusion note list-shaped tools append when files were left out.
fn list_note(report: &Report, include: impl Fn(&FileCoverage) -> bool) -> Option<String> {
    let excluded = report.files.iter().filter(|file| !include(file)).count();
    if excluded > 0 {
        return Some(format!(
            "{excluded} file(s) without instrumented statements were excluded."
        ));
    }
    None
}

/// Resolve a requested file against the report: exact match first, then a
/// unique path-suffix match (`src/Foo.php` matches `app/src/Foo.php`), then
/// a unique bare filename (`Foo` matches `app/src/Foo.php`).
fn resolve_file<'a>(report: &'a Report, requested: &str) -> Result<&'a FileCoverage, String> {
    let normalized = normalize_reported_path(requested, Path::new(""));
    let normalized_str = normalized.to_string_lossy();

    if let Some(file) = report.find(&normalized) {
        return Ok(file);
    }

    let wanted: Vec<&str> = normalized_str
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let suffixes: Vec<&FileCoverage> = report
        .files
        .iter()
        .filter(|file| {
            let rendered = file.path.to_string_lossy().into_owned();
            let parts: Vec<&str> = rendered.split('/').collect();
            parts.len() >= wanted.len() && parts[parts.len() - wanted.len()..] == wanted[..]
        })
        .collect();

    match suffixes.len() {
        1 => Ok(suffixes[0]),
        0 => {
            // A bare filename (no separator) may also name the file by its
            // stem: `Gateway` resolves `src/Payment/Gateway.php`, as long
            // as exactly one file answers to it.
            if !normalized_str.contains('/') {
                let stems: Vec<&FileCoverage> = report
                    .files
                    .iter()
                    .filter(|file| file_stem(&file.path.to_string_lossy()) == normalized_str)
                    .collect();
                if stems.len() == 1 {
                    return Ok(stems[0]);
                }
            }
            Err(unknown_file_error(report, requested))
        }
        many => {
            let mut message = format!("`{requested}` matches {many} files; be more specific:");
            for file in suffixes.iter().take(MAX_SUGGESTIONS) {
                message.push_str("\n- ");
                message.push_str(&file.path.to_string_lossy());
            }
            Err(message)
        }
    }
}

/// The filename with its extension dropped (`src/Foo.php` → `Foo`).
fn file_stem(rendered: &str) -> &str {
    let name = rendered.rsplit('/').next().unwrap_or(rendered);
    name.split('.').next().unwrap_or(name)
}

/// The unknown-file error: say what is wrong and suggest near paths.
fn unknown_file_error(report: &Report, requested: &str) -> String {
    let wanted: Vec<String> = requested
        .split('/')
        .filter(|part| !part.is_empty())
        .map(|part| part.to_lowercase())
        .collect();

    // Score each file by how many trailing path components it shares with
    // the request, best first.
    let mut scored: Vec<(usize, &FileCoverage)> = report
        .files
        .iter()
        .map(|file| {
            let parts: Vec<String> = file
                .path
                .to_string_lossy()
                .split('/')
                .map(|part| part.to_lowercase())
                .collect();
            let shared = wanted
                .iter()
                .rev()
                .zip(parts.iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            (shared, file)
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));

    let mut message = if scored.is_empty() {
        "The coverage report contains no files.".to_string()
    } else {
        format!("`{requested}` is not in the coverage report. Closest matches:")
    };
    for (_, file) in scored.into_iter().take(MAX_SUGGESTIONS) {
        message.push_str("\n- ");
        message.push_str(&file.path.to_string_lossy());
    }

    message
}

/// Source snippets around uncovered lines, dropped when over budget.
fn snippets(
    config: &Config,
    file: &FileCoverage,
    uncovered: &[u32],
    context: u32,
) -> Result<Vec<Value>, String> {
    if uncovered.is_empty() {
        return Ok(Vec::new());
    }

    let path = config.root.join(&file.path);
    let source = std::fs::read_to_string(&path).map_err(|_| {
        format!(
            "Source file {} is not readable on disk; returning ranges only.",
            file.path.display()
        )
    })?;
    let source_lines: Vec<&str> = source.lines().collect();

    // Merge the [line-context, line+context] windows into spans.
    let mut spans: Vec<(u32, u32)> = Vec::new();
    for num in uncovered {
        let start = num.saturating_sub(context).max(1);
        let end = num.saturating_add(context);
        match spans.last_mut() {
            Some(last) if start <= last.1 + 1 => last.1 = last.1.max(end),
            _ => spans.push((start, end)),
        }
    }

    let total: usize = spans
        .iter()
        .map(|(start, end)| (end - start + 1) as usize)
        .sum();
    if total > config.snippet_budget {
        return Err(format!(
            "Source snippets ({total} lines) exceed the budget ({} lines); returning ranges only.",
            config.snippet_budget
        ));
    }

    let mut snippets = Vec::new();
    for (start, end) in spans {
        let mut lines = Vec::new();
        for num in start..=end {
            lines.push(json!({
                "num": num,
                "text": source_lines.get(num as usize - 1).copied().unwrap_or(""),
            }));
        }
        snippets.push(json!({ "start": start, "end": end, "lines": lines }));
    }

    Ok(snippets)
}
