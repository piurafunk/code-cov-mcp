//! The parser contract and the registry that picks a parser by content.
//!
//! A parser claims a report by *sniffing its contents*, never by trusting a
//! file name: [`CoverageFormatParser::can_parse`] reads enough of the file
//! to recognize the format. [`ParserRegistry`] keeps the registered parsers
//! in order and answers [`ParserRegistry::for_path`] with the first parser
//! whose sniff matches.

use std::path::Path;

use crate::{FormatId, Report, Result, clover::CloverParser, lcov::LcovParser};

/// One coverage format's parser.
///
/// Implementations must be safe to share across threads and must not keep
/// state between calls: [`parse`](CoverageFormatParser::parse) receives the
/// report path and the project root on every call.
pub trait CoverageFormatParser: Send + Sync {
    /// The format this parser produces.
    fn format(&self) -> FormatId;

    /// Whether `path`'s contents look like this format.
    ///
    /// Must not fail loudly: an unreadable or undecodable file simply is
    /// not this format (`false`).
    fn can_parse(&self, path: &Path) -> bool;

    /// Parse the report at `path`, normalizing every recorded file path
    /// against `root`.
    fn parse(&self, path: &Path, root: &Path) -> Result<Report>;
}

/// An ordered list of parsers, matched by content sniffing.
#[derive(Default)]
pub struct ParserRegistry {
    parsers: Vec<Box<dyn CoverageFormatParser>>,
}

impl std::fmt::Debug for ParserRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ParserRegistry")
            .field("parsers", &self.parsers.len())
            .finish_non_exhaustive()
    }
}

impl ParserRegistry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a parser. The first registered parser whose [`can_parse`]
    /// matches wins, so more specific parsers should be registered first.
    pub fn register(&mut self, parser: Box<dyn CoverageFormatParser>) {
        self.parsers.push(parser);
    }

    /// The first parser whose sniff claims `path`, if any.
    #[must_use]
    pub fn for_path(&self, path: &Path) -> Option<&dyn CoverageFormatParser> {
        self.parsers
            .iter()
            .find(|parser| parser.can_parse(path))
            .map(Box::as_ref)
    }
}

/// The registry every code-cov-mcp server serves from: Clover first, then
/// LCOV.
#[must_use]
pub fn default_registry() -> ParserRegistry {
    let mut registry = ParserRegistry::new();
    registry.register(Box::new(CloverParser));
    registry.register(Box::new(LcovParser));
    registry
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{CoverageFormatParser, ParserRegistry, default_registry};
    use crate::{FormatId, Result, model::Report};

    /// A parser that claims any path ending in `.fake`.
    struct FakeParser;

    impl CoverageFormatParser for FakeParser {
        fn format(&self) -> FormatId {
            FormatId::Clover
        }

        fn can_parse(&self, path: &Path) -> bool {
            path.extension()
                .is_some_and(|extension| extension == "fake")
        }

        fn parse(&self, _path: &Path, _root: &Path) -> Result<Report> {
            Ok(Report::default())
        }
    }

    #[test]
    fn an_empty_registry_claims_nothing() {
        let registry = ParserRegistry::new();

        assert!(registry.for_path(Path::new("anything.xml")).is_none());
    }

    #[test]
    fn the_first_registered_parser_that_claims_a_path_wins() {
        let mut registry = ParserRegistry::new();
        registry.register(Box::new(FakeParser));
        registry.register(Box::new(FakeParser));

        assert!(registry.for_path(Path::new("thing.fake")).is_some());
        assert!(registry.for_path(Path::new("thing.xml")).is_none());
    }

    #[test]
    fn the_default_registry_ships_clover_and_lcov() {
        let registry = default_registry();

        // Real fixtures double as sniffing material.
        let clover =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clover/normal.xml");
        let lcov =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lcov/normal.info");

        assert_eq!(
            registry.for_path(&clover).map(|p| p.format()),
            Some(FormatId::Clover)
        );
        assert_eq!(
            registry.for_path(&lcov).map(|p| p.format()),
            Some(FormatId::Lcov)
        );
        assert!(
            registry
                .for_path(Path::new("/nonexistent/report.xml"))
                .is_none()
        );
    }
}
