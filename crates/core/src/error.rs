//! The error taxonomy every parser and utility in this crate returns.

use std::path::PathBuf;

use thiserror::Error;

/// Anything that can go wrong while reading a coverage report.
#[derive(Debug, Error)]
pub enum ParseError {
    /// The report could not be read from disk.
    #[error("could not read the coverage report {path}: {source}")]
    Io {
        /// The report path.
        path: PathBuf,
        /// The underlying I/O failure.
        source: std::io::Error,
    },

    /// The file is not well-formed Clover XML.
    #[error("could not parse the Clover report {path}: {message}")]
    Clover {
        /// The report path.
        path: PathBuf,
        /// What was wrong with the document.
        message: String,
    },

    /// The file is not a well-formed LCOV tracefile.
    #[error("could not parse the LCOV report {path}: {message}")]
    Lcov {
        /// The report path.
        path: PathBuf,
        /// What was wrong with the file.
        message: String,
    },
}

impl ParseError {
    /// Wrap an I/O failure against a report path.
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        ParseError::Io {
            path: path.into(),
            source,
        }
    }

    /// A malformed Clover document.
    pub(crate) fn clover(path: impl Into<PathBuf>, message: impl Into<String>) -> Self {
        ParseError::Clover {
            path: path.into(),
            message: message.into(),
        }
    }

    /// A malformed LCOV record.
    pub(crate) fn lcov(path: impl Into<PathBuf>, message: impl Into<String>) -> Self {
        ParseError::Lcov {
            path: path.into(),
            message: message.into(),
        }
    }
}

/// Anything that can go wrong while parsing a compressed range string.
#[derive(Debug, Error)]
pub enum RangeError {
    /// A segment was not a line number or an `a-b` range.
    #[error("invalid range segment {segment:?}")]
    InvalidSegment {
        /// The offending segment, verbatim.
        segment: String,
    },

    /// A range's end was below its start.
    #[error("range {segment:?} ends before it starts")]
    Reversed {
        /// The offending segment, verbatim.
        segment: String,
    },

    /// A number did not fit a `u32` line number.
    #[error("line number {number:?} is out of range")]
    OutOfRange {
        /// The offending number, verbatim.
        number: String,
    },
}

/// The crate-wide result alias.
pub type Result<T> = std::result::Result<T, ParseError>;
