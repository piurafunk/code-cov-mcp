//! The Clover XML parser.
//!
//! Clover is PHPUnit/Xdebug's XML coverage format:
//!
//! ```xml
//! <coverage>
//!   <project timestamp="...">
//!     <metrics statements="10" coveredstatements="7" .../>
//!     <file name="src/Foo.php" path="src/Foo.php">
//!       <metrics statements="10" coveredstatements="7" .../>
//!       <line num="12" type="stmt" count="1"/>
//!       <line num="13" type="stmt" count="0"/>
//!     </file>
//!   </project>
//! </coverage>
//! ```
//!
//! This parser reads `<file>` elements (with their `<line>` and
//! `<file>-level <metrics>` children) and ignores everything project-level
//! or package-level: a [`crate::Report`] is always just its files, and the
//! server derives totals from them.
//!
//! Details worth knowing:
//!
//! - `type="stmt"` lines count as statements; `type="cond"` lines are kept
//!   in [`crate::LineCoverage`] (as [`crate::LineKind::Cond`]) but never
//!   count toward statement metrics.
//! - `count="0"` means uncovered.
//! - When a `<file>` has no `<metrics>` child, file metrics are derived
//!   from its `stmt` lines.
//! - Every `<file>` path is normalized via [`crate::normalize`].

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::error::{ParseError, Result};
use crate::model::{FileCoverage, FormatId, LineCoverage, LineKind, Metrics, Report};
use crate::normalize::normalize_reported_path;
use crate::registry::CoverageFormatParser;

/// Bytes read when sniffing whether a file is Clover. The `<coverage` root
/// may sit behind an XML declaration and comments, so the sniff window is
/// generous.
const SNIFF_BYTES: u64 = 4096;

/// Parses Clover XML coverage reports.
#[derive(Debug, Default)]
pub struct CloverParser;

impl CoverageFormatParser for CloverParser {
    fn format(&self) -> FormatId {
        FormatId::Clover
    }

    fn can_parse(&self, path: &Path) -> bool {
        let head = match read_head(path) {
            Some(head) => head,
            None => return false,
        };

        // Look for a `<coverage` start tag after stripping a BOM, an XML
        // declaration, and comments, which may precede the root element.
        let mut scan = head.trim_start_matches('\u{feff}');
        loop {
            let trimmed = scan.trim_start();
            if trimmed.starts_with('<') {
                if trimmed
                    .get(1..9)
                    .is_some_and(|tag| tag.eq_ignore_ascii_case("coverage"))
                {
                    return true;
                }
                if trimmed.starts_with("<!--") {
                    match trimmed.find("-->") {
                        Some(end) => {
                            scan = &trimmed[end + 3..];
                            continue;
                        }
                        None => return false,
                    }
                }
                if trimmed.starts_with("<?") {
                    match trimmed.find("?>") {
                        Some(end) => {
                            scan = &trimmed[end + 2..];
                            continue;
                        }
                        None => return false,
                    }
                }
                return false;
            }
            return false;
        }
    }

    fn parse(&self, path: &Path, root: &Path) -> Result<Report> {
        let file = File::open(path).map_err(|source| ParseError::io(path, source))?;
        let mut reader = Reader::from_reader(BufReader::new(file));
        // Clover documents are machine-generated; a malformed one should
        // fail instead of being silently truncated.
        reader.config_mut().trim_text(true);

        let mut report = Report::default();
        let mut current: Option<PendingFile> = None;
        let mut depth: Vec<bool> = Vec::new(); // true = inside <file>
        let mut buffer: Vec<u8> = Vec::new();

        loop {
            let event = match reader.read_event_into(&mut buffer) {
                Ok(Event::Eof) => break,
                Ok(event) => event,
                Err(error) => {
                    return Err(ParseError::clover(
                        path,
                        format!(
                            "malformed XML at byte {}: {error}",
                            reader.buffer_position()
                        ),
                    ));
                }
            };

            match event {
                Event::Start(element) => match element.name().local_name().as_ref() {
                    b"file" => {
                        let name = attribute(&element, b"name")
                            .or_else(|| attribute(&element, b"path"))
                            .ok_or_else(|| {
                                ParseError::clover(path, "<file> element without a name attribute")
                            })?;
                        depth.push(true);
                        current = Some(PendingFile {
                            path: normalize_reported_path(&name, root),
                            lines: Vec::new(),
                            metrics: None,
                        });
                    }
                    b"metrics" if in_file(&depth) => {
                        if let Some(pending) = current.as_mut() {
                            pending.metrics = parse_metrics(&element);
                        }
                    }
                    b"line" if in_file(&depth) => {
                        if let (Some(pending), Some(line)) =
                            (current.as_mut(), parse_line(&element))
                        {
                            pending.lines.push(line);
                        }
                    }
                    _ => depth.push(false),
                },
                Event::Empty(element) => match element.name().local_name().as_ref() {
                    // Self-closing <metrics/> and <line/> elements still count;
                    // Clover emits <line ... /> for every line it reports.
                    b"metrics" if in_file(&depth) => {
                        if let Some(pending) = current.as_mut() {
                            pending.metrics = parse_metrics(&element);
                        }
                    }
                    b"line" if in_file(&depth) => {
                        if let (Some(pending), Some(line)) =
                            (current.as_mut(), parse_line(&element))
                        {
                            pending.lines.push(line);
                        }
                    }
                    // A self-closing <file name="..."/> is a valid, empty file.
                    b"file" => {
                        if let Some(name) =
                            attribute(&element, b"name").or_else(|| attribute(&element, b"path"))
                        {
                            report.files.push(FileCoverage {
                                path: normalize_reported_path(&name, root),
                                lines: Vec::new(),
                                metrics: Metrics::default(),
                            });
                        }
                    }
                    _ => {}
                },
                Event::End(element) => match element.name().local_name().as_ref() {
                    b"file" if depth.pop() == Some(true) => {
                        if let Some(pending) = current.take() {
                            report.files.push(pending.finish());
                        }
                    }
                    _ => {
                        depth.pop();
                    }
                },
                _ => {}
            }
        }

        if report.files.is_empty() {
            return Err(ParseError::clover(
                path,
                "no <file> elements found; is this really a Clover report?",
            ));
        }

        Ok(report)
    }
}

/// A `<file>` element being accumulated.
struct PendingFile {
    path: std::path::PathBuf,
    lines: Vec<LineCoverage>,
    metrics: Option<Metrics>,
}

impl PendingFile {
    fn finish(self) -> FileCoverage {
        let metrics = self.metrics.unwrap_or_else(|| {
            let statements = self
                .lines
                .iter()
                .filter(|line| line.kind == LineKind::Stmt)
                .count() as u32;
            let covered = self
                .lines
                .iter()
                .filter(|line| line.kind == LineKind::Stmt && !line.uncovered())
                .count() as u32;
            Metrics {
                statements,
                covered,
            }
        });

        FileCoverage {
            path: self.path,
            lines: self.lines,
            metrics,
        }
    }
}

fn in_file(depth: &[bool]) -> bool {
    depth.last() == Some(&true)
}

fn attribute<'b>(element: &quick_xml::events::BytesStart<'b>, key: &[u8]) -> Option<String> {
    element.attributes().flatten().find_map(|attribute| {
        if attribute
            .key
            .local_name()
            .as_ref()
            .eq_ignore_ascii_case(key)
        {
            attribute.unescape_value().ok().map(String::from)
        } else {
            None
        }
    })
}

fn parse_line(element: &quick_xml::events::BytesStart<'_>) -> Option<LineCoverage> {
    let num = attribute(element, b"num")?.parse().ok()?;
    let hits = attribute(element, b"count")?.parse().unwrap_or(0);
    let kind = match attribute(element, b"type").as_deref() {
        Some("cond") => LineKind::Cond,
        _ => LineKind::Stmt,
    };

    Some(LineCoverage { num, hits, kind })
}

fn parse_metrics(element: &quick_xml::events::BytesStart<'_>) -> Option<Metrics> {
    let statements = attribute(element, b"statements")?.parse().ok()?;
    let covered = attribute(element, b"coveredstatements")?
        .parse()
        .unwrap_or(0);

    Some(Metrics {
        statements,
        covered: covered.min(statements),
    })
}

/// Read the first `SNIFF_BYTES` of a file as UTF-8, lossily. `None` when
/// the file cannot be opened.
fn read_head(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut head = String::new();
    BufReader::new(file)
        .take(SNIFF_BYTES)
        .read_to_string(&mut head)
        .ok()?;
    Some(head)
}

#[cfg(test)]
mod tests {
    use super::CloverParser;
    use crate::model::{FormatId, LineKind};
    use crate::registry::CoverageFormatParser;
    use std::path::Path;

    #[test]
    fn sniffing_accepts_declarations_comments_and_boms() {
        let dir = std::env::temp_dir().join("code-cov-core-clover-sniff");
        std::fs::create_dir_all(&dir).unwrap();

        let cases = [
            (
                "plain.xml",
                "<coverage>\n  <project></project>\n</coverage>",
            ),
            (
                "declared.xml",
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<coverage>\n</coverage>",
            ),
            (
                "commented.xml",
                "<?xml version=\"1.0\"?>\n<!-- generated by phpunit -->\n<coverage>\n</coverage>",
            ),
            ("bommed.xml", "\u{feff}<coverage>\n</coverage>"),
        ];

        for (name, body) in cases {
            let path = dir.join(name);
            std::fs::write(&path, body).unwrap();
            assert!(
                CloverParser.can_parse(&path),
                "{name} should sniff as Clover"
            );
        }

        let not_clover = dir.join("plain.txt");
        std::fs::write(&not_clover, "SF:src/foo.php\nDA:1,1\nend_of_record\n").unwrap();
        assert!(!CloverParser.can_parse(&not_clover));
        assert!(!CloverParser.can_parse(&dir.join("missing.xml")));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_fixture_parses() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clover/normal.xml");
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));

        let report = CloverParser.parse(&path, root).unwrap();
        assert_eq!(report.files.len(), 2);

        let foo = report.find(Path::new("src/Foo.php")).expect("src/Foo.php");
        assert_eq!(foo.metrics.statements, 3);
        assert_eq!(foo.metrics.covered, 2);
        // The cond line is tracked but not counted as a statement.
        assert!(foo.line(9).is_some_and(|line| line.kind == LineKind::Cond));
    }

    #[test]
    fn format_is_clover() {
        assert_eq!(CloverParser.format(), FormatId::Clover);
    }
}
