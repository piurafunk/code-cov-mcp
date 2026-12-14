//! Server configuration, read from the environment.
//!
//! - `CODE_COV_ROOT` — the project root that recorded file paths resolve
//!   against; defaults to the process's working directory.
//! - `CODE_COV_REPORT` — the coverage report to read; defaults to
//!   auto-detecting the first candidate below the root.
//! - `CODE_COV_MAX_LISTED_FILES` — the least-covered/priority lists' length;
//!   defaults to 10, hard-capped at 50.
//! - `CODE_COV_SNIPPET_BUDGET` — the total source-snippet lines one response
//!   may carry; defaults to 300.
//!
//! Unparsable or nonsensical values fall back to the defaults with a
//! warning on stderr — stdout belongs to the MCP protocol alone, and a
//! misconfigured local server should still serve.

use std::path::{Path, PathBuf};

/// Environment variable naming the project root.
pub const ROOT_ENV: &str = "CODE_COV_ROOT";
/// Environment variable naming the coverage report.
pub const REPORT_ENV: &str = "CODE_COV_REPORT";
/// Environment variable for the listed-files limit.
pub const MAX_LISTED_FILES_ENV: &str = "CODE_COV_MAX_LISTED_FILES";
/// Environment variable for the snippet-line budget.
pub const SNIPPET_BUDGET_ENV: &str = "CODE_COV_SNIPPET_BUDGET";

/// Auto-detection candidates, in priority order, below the project root.
pub const REPORT_CANDIDATES: [&str; 5] = [
    "coverage/clover.xml",
    "clover.xml",
    "coverage/lcov.info",
    "lcov.info",
    "coverage.xml",
];

/// The hard ceiling on how many files a list-shaped response may name.
pub const MAX_LISTED_FILES_CEILING: usize = 50;
/// The default listed-files limit.
pub const DEFAULT_MAX_LISTED_FILES: usize = 10;
/// The default total source-snippet-line budget per response.
pub const DEFAULT_SNIPPET_BUDGET: usize = 300;

/// Everything the tools need to know about this server's installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Project root; recorded paths resolve against it.
    pub root: PathBuf,
    /// The coverage report to read (explicit or auto-detected).
    pub report: Option<PathBuf>,
    /// Whether the report was configured explicitly rather than detected.
    pub report_is_explicit: bool,
    /// Listed-files limit for list-shaped tools.
    pub max_listed_files: usize,
    /// Total source-snippet lines one response may carry.
    pub snippet_budget: usize,
}

impl Config {
    /// Build the configuration from the process environment.
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Build the configuration from any environment-like lookup, so tests
    /// never have to touch the process environment.
    pub(crate) fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let root = lookup(ROOT_ENV)
            .map(PathBuf::from)
            .filter(|root| !root.as_os_str().is_empty())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

        let (report, report_is_explicit) =
            match lookup(REPORT_ENV).map(|value| value.trim().to_string()) {
                Some(configured) if !configured.is_empty() => {
                    let path = Path::new(&configured);
                    let path = if path.is_absolute() {
                        path.to_path_buf()
                    } else {
                        root.join(path)
                    };
                    (Some(path), true)
                }
                _ => (detect_report(&root), false),
            };

        Self {
            root,
            report,
            report_is_explicit,
            max_listed_files: positive(
                MAX_LISTED_FILES_ENV,
                DEFAULT_MAX_LISTED_FILES,
                MAX_LISTED_FILES_CEILING,
                &lookup,
            ),
            snippet_budget: positive(SNIPPET_BUDGET_ENV, DEFAULT_SNIPPET_BUDGET, 10_000, &lookup),
        }
    }
}

/// The first [`REPORT_CANDIDATES`] entry that exists below `root`.
#[must_use]
pub fn detect_report(root: &Path) -> Option<PathBuf> {
    REPORT_CANDIDATES
        .iter()
        .map(|candidate| root.join(candidate))
        .find(|candidate| candidate.is_file())
}

/// Read one positive limit from the environment, clamped to `ceiling`,
/// falling back to `fallback`.
fn positive(
    name: &str,
    fallback: usize,
    ceiling: usize,
    lookup: &impl Fn(&str) -> Option<String>,
) -> usize {
    match lookup(name) {
        Some(raw) => match raw.trim().parse::<usize>() {
            Ok(value) if value > 0 => value.min(ceiling),
            Ok(_) => {
                eprintln!("{name} must be greater than zero; using {fallback}.");
                fallback
            }
            Err(_) => {
                eprintln!("{name} is not a positive integer; using {fallback}.");
                fallback
            }
        },
        None => fallback,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Config, MAX_LISTED_FILES_CEILING, MAX_LISTED_FILES_ENV, REPORT_ENV, ROOT_ENV};

    fn config_with(pairs: &[(&str, &str)]) -> Config {
        Config::from_lookup(|name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        })
    }

    #[test]
    fn an_explicit_report_path_joins_the_root() {
        let config = config_with(&[(ROOT_ENV, "/srv/app"), (REPORT_ENV, "build/clover.xml")]);

        assert_eq!(config.root, PathBuf::from("/srv/app"));
        assert_eq!(
            config.report,
            Some(PathBuf::from("/srv/app/build/clover.xml"))
        );
        assert!(config.report_is_explicit);
    }

    #[test]
    fn an_explicit_absolute_report_path_stands() {
        let config = config_with(&[(REPORT_ENV, "/var/cov/lcov.info")]);

        assert_eq!(config.report, Some(PathBuf::from("/var/cov/lcov.info")));
    }

    #[test]
    fn limits_are_parsed_clamped_and_defaulted() {
        let config = config_with(&[(MAX_LISTED_FILES_ENV, "9999")]);
        assert_eq!(config.max_listed_files, MAX_LISTED_FILES_CEILING);

        let config = config_with(&[(MAX_LISTED_FILES_ENV, "0")]);
        assert_eq!(config.max_listed_files, 10);

        let config = config_with(&[(MAX_LISTED_FILES_ENV, "not-a-number")]);
        assert_eq!(config.max_listed_files, 10);
    }

    #[test]
    fn an_empty_report_variable_falls_back_to_detection() {
        let config = config_with(&[(REPORT_ENV, "  ")]);

        // Detection depends on the machine's cwd; the point is it does not
        // become Some("") and that the flag stays false.
        assert!(!config.report_is_explicit);
    }
}
