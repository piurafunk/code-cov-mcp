//! The shared data model: what every parser produces and every tool reads.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// The coverage-report format a parser understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FormatId {
    /// A Clover XML report (`coverage/clover.xml` and friends).
    Clover,
    /// An LCOV tracefile (`lcov.info` and friends).
    Lcov,
}

impl FormatId {
    /// The lower-case name used in tool output and configuration.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FormatId::Clover => "clover",
            FormatId::Lcov => "lcov",
        }
    }
}

/// What an instrumented line measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineKind {
    /// An executable statement.
    Stmt,
    /// A branch or condition.
    Cond,
}

/// One instrumented line and how many times it ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LineCoverage {
    /// The 1-based line number in the source file.
    pub num: u32,
    /// How many times the line executed; `0` means uncovered.
    pub hits: u32,
    /// Whether the line measures a statement or a condition.
    pub kind: LineKind,
}

impl LineCoverage {
    /// Whether the line was never executed.
    #[must_use]
    pub fn uncovered(&self) -> bool {
        self.hits == 0
    }
}

/// Statement-level coverage totals for one file (or a whole report).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Metrics {
    /// Instrumented statements.
    pub statements: u32,
    /// Statements that ran at least once.
    pub covered: u32,
}

impl Metrics {
    /// Statements that never ran.
    #[must_use]
    pub fn uncovered(&self) -> u32 {
        self.statements.saturating_sub(self.covered)
    }

    /// Coverage as a percentage rounded to one decimal, or `None` when the
    /// file has no instrumented statements.
    #[must_use]
    pub fn percent(&self) -> Option<f64> {
        coverage_percent(self.covered, self.statements)
    }
}

/// Coverage percentage from covered/statement counts, rounded to one
/// decimal place. A zero-statement denominator yields `None`.
#[must_use]
pub fn coverage_percent(covered: u32, statements: u32) -> Option<f64> {
    if statements == 0 {
        return None;
    }

    Some(((covered as u64 * 1_000) / u64::from(statements)) as f64 / 10.0)
}

/// One source file's coverage: its repo-relative path, every instrumented
/// line, and its statement totals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileCoverage {
    /// Repo-relative, normalized path (see [`crate::normalize`]).
    pub path: PathBuf,
    /// Instrumented lines, in ascending line order.
    pub lines: Vec<LineCoverage>,
    /// Statement totals as reported (or derived, when the report omits them).
    pub metrics: Metrics,
}

impl FileCoverage {
    /// The statements in this file that never ran.
    #[must_use]
    pub fn uncovered_statements(&self) -> u32 {
        self.metrics.uncovered()
    }

    /// The uncovered statement lines, sorted ascending.
    #[must_use]
    pub fn uncovered_lines(&self) -> Vec<u32> {
        let mut lines: Vec<u32> = self
            .lines
            .iter()
            .filter(|line| line.kind == LineKind::Stmt && line.uncovered())
            .map(|line| line.num)
            .collect();
        lines.sort_unstable();
        lines
    }

    /// The instrumented line at `num`, if any.
    #[must_use]
    pub fn line(&self, num: u32) -> Option<&LineCoverage> {
        self.lines.iter().find(|line| line.num == num)
    }
}

/// A whole coverage report: every file the report describes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Report {
    /// The report's files, in report order.
    pub files: Vec<FileCoverage>,
}

impl Report {
    /// Statement totals across every file.
    #[must_use]
    pub fn totals(&self) -> Metrics {
        let mut totals = Metrics::default();
        for file in &self.files {
            totals.statements = totals.statements.saturating_add(file.metrics.statements);
            totals.covered = totals.covered.saturating_add(file.metrics.covered);
        }
        totals
    }

    /// The file recorded under exactly this (normalized) path.
    #[must_use]
    pub fn find(&self, path: &Path) -> Option<&FileCoverage> {
        self.files.iter().find(|file| file.path == path)
    }
}
