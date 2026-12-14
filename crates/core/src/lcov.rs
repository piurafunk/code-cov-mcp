//! The LCOV tracefile parser.
//!
//! LCOV is GNU/lcov's line-oriented format, one record per source file:
//!
//! ```text
//! TN:
//! SF:src/Foo.php
//! DA:12,1
//! DA:13,0
//! LF:2
//! LH:1
//! end_of_record
//! ```
//!
//! Parsing rules:
//!
//! - `SF:` opens a record; `end_of_record` closes it. A second `SF:` before
//!   `end_of_record` closes the previous record implicitly.
//! - `DA:num,hits[,checksum]` records a line. Repeated `DA:` lines for the
//!   same line keep the **maximum** hit count.
//! - `LF:`/`LH:` are the record's statement totals. When absent, totals are
//!   derived from the `DA:` lines. When present, `LH:` is capped at `LF:`.
//! - Any other record line (`TN:`, `BRDA:`, `FNF:`, ...) is ignored.
//! - `SF:` paths go through the same [`crate::normalize`] rule as Clover.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use crate::error::{ParseError, Result};
use crate::model::{FileCoverage, FormatId, LineCoverage, LineKind, Metrics, Report};
use crate::normalize::normalize_reported_path;
use crate::registry::CoverageFormatParser;

/// Parses LCOV tracefiles.
#[derive(Debug, Default)]
pub struct LcovParser;

impl CoverageFormatParser for LcovParser {
    fn format(&self) -> FormatId {
        FormatId::Lcov
    }

    fn can_parse(&self, path: &Path) -> bool {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(_) => return false,
        };

        // LCOV records open with SF:, but files often start with comments or
        // a TN: header first, so scan the first few meaningful lines.
        for line in BufReader::new(file)
            .lines()
            .take(8)
            .map_while(|line| line.ok())
        {
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("TN:") {
                continue;
            }
            return trimmed.starts_with("SF:");
        }

        false
    }

    fn parse(&self, path: &Path, root: &Path) -> Result<Report> {
        let file = File::open(path).map_err(|source| ParseError::io(path, source))?;
        let reader = BufReader::new(file);

        let mut report = Report::default();
        let mut current: Option<PendingRecord> = None;

        for (index, line) in reader.lines().enumerate() {
            let line_number = index + 1;
            let line = line.map_err(|source| ParseError::io(path, source))?;
            let line = line.trim_end_matches('\r').trim();

            if line.is_empty() || line.starts_with('#') || line.starts_with("TN:") {
                continue;
            }

            if let Some(rest) = line.strip_prefix("SF:") {
                // An SF: without end_of_record closes the previous record.
                if let Some(previous) = current.take() {
                    report.files.push(previous.finish(path)?);
                }
                current = Some(PendingRecord {
                    path: normalize_reported_path(rest.trim(), root),
                    lines: BTreeMap::new(),
                    found: None,
                    hit: None,
                });
                continue;
            }

            let pending = current.as_mut().ok_or_else(|| {
                ParseError::lcov(
                    path,
                    format!("line {line_number}: {line} outside of a record"),
                )
            })?;

            if let Some(rest) = line.strip_prefix("DA:") {
                let (num, hits) = parse_da(rest).ok_or_else(|| {
                    ParseError::lcov(
                        path,
                        format!("line {line_number}: malformed DA record {rest:?}"),
                    )
                })?;
                // Keep the maximum hit count for repeated lines.
                pending
                    .lines
                    .entry(num)
                    .and_modify(|existing| {
                        if hits > *existing {
                            *existing = hits;
                        }
                    })
                    .or_insert(hits);
            } else if let Some(rest) = line.strip_prefix("LF:") {
                pending.found = rest.trim().parse().ok();
            } else if let Some(rest) = line.strip_prefix("LH:") {
                pending.hit = rest.trim().parse().ok();
            }
            // Everything else (BRDA:, FNF:, ...) is ignored.
        }

        if let Some(last) = current.take() {
            report.files.push(last.finish(path)?);
        }

        if report.files.is_empty() {
            return Err(ParseError::lcov(
                path,
                "no SF:/end_of_record records found; is this really an LCOV file?",
            ));
        }

        Ok(report)
    }
}

/// A record being accumulated.
struct PendingRecord {
    path: std::path::PathBuf,
    lines: BTreeMap<u32, u32>,
    found: Option<u32>,
    hit: Option<u32>,
}

impl PendingRecord {
    fn finish(self, report_path: &Path) -> Result<FileCoverage> {
        if self.path.as_os_str().is_empty() {
            return Err(ParseError::lcov(
                report_path,
                "SF: record with an empty path",
            ));
        }

        let metrics = match (self.found, self.hit) {
            (Some(statements), Some(covered)) => Metrics {
                statements,
                covered: covered.min(statements),
            },
            (Some(statements), None) => Metrics {
                statements,
                covered: 0,
            },
            // LF: absent -> derive totals from the DA: lines.
            _ => {
                let statements = self.lines.len() as u32;
                let covered = self.lines.values().filter(|hits| **hits > 0).count() as u32;
                Metrics {
                    statements,
                    covered,
                }
            }
        };

        let lines = self
            .lines
            .into_iter()
            .map(|(num, hits)| LineCoverage {
                num,
                hits,
                kind: LineKind::Stmt,
            })
            .collect();

        Ok(FileCoverage {
            path: self.path,
            lines,
            metrics,
        })
    }
}

/// Parse `DA:` payload `num,hits[,checksum]`.
fn parse_da(rest: &str) -> Option<(u32, u32)> {
    let mut fields = rest.split(',');
    let num = fields.next()?.trim().parse().ok()?;
    let hits = fields.next()?.trim().parse().ok()?;
    Some((num, hits))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::LcovParser;
    use crate::registry::CoverageFormatParser;

    #[test]
    fn sniffing_needs_an_sf_record() {
        let dir = std::env::temp_dir().join("code-cov-core-lcov-sniff");
        std::fs::create_dir_all(&dir).unwrap();

        let yes = dir.join("yes.info");
        std::fs::write(
            &yes,
            "# created by lcov\nTN:\nSF:src/Foo.php\nDA:1,1\nend_of_record\n",
        )
        .unwrap();
        assert!(LcovParser.can_parse(&yes));

        let no = dir.join("no.info");
        std::fs::write(&no, "<coverage><project/></coverage>").unwrap();
        assert!(!LcovParser.can_parse(&no));
        assert!(!LcovParser.can_parse(&dir.join("missing.info")));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_fixture_parses() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lcov/normal.info");
        let root = Path::new("/somewhere/else");

        let report = LcovParser.parse(&path, root).unwrap();
        let foo = report.find(Path::new("src/Foo.php")).expect("src/Foo.php");
        assert_eq!(foo.metrics.statements, 3);
        assert_eq!(foo.metrics.covered, 2);
    }
}
