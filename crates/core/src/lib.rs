//! Format-agnostic coverage-report parsing core for code-cov-mcp.
//!
//! This crate turns a coverage report on disk (Clover XML today, LCOV next)
//! into the shared [`Report`] model, and offers the pure analysis utilities
//! the MCP server's tools are built from. It has **no** web, HTTP, or MCP
//! dependencies: everything here is a plain library, testable without a
//! transport.
//!
//! # Layout
//!
//! - [`model`] — the shared data model ([`Report`], [`FileCoverage`],
//!   [`Metrics`], [`LineCoverage`]).
//! - [`error`] — the parse-error taxonomy every parser returns.
//! - [`registry`] — the [`CoverageFormatParser`] trait and the parser
//!   registry that picks a parser by sniffing a report's contents.
//! - [`ranges`] — uncovered-line compression (`compress_ranges`) and its
//!   inverse (`parse_ranges`).
//! - [`normalize`] — the path-normalization rule shared by every parser.
//! - [`clover`] / [`lcov`] — the concrete parsers.

pub mod clover;
pub mod error;
pub mod lcov;
pub mod model;
pub mod normalize;
pub mod ranges;
pub mod registry;

pub use clover::CloverParser;
pub use error::{ParseError, RangeError, Result};
pub use lcov::LcovParser;
pub use model::{FileCoverage, FormatId, LineCoverage, LineKind, Metrics, Report};
pub use registry::{CoverageFormatParser, ParserRegistry, default_registry};
