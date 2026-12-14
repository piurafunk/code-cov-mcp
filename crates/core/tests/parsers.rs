//! End-to-end parser tests over the on-disk fixtures.

use std::path::Path;

use code_cov_core::model::Metrics;
use code_cov_core::{CloverParser, FormatId, LcovParser, LineKind, Report};
use code_cov_core::{CoverageFormatParser, default_registry};

fn fixture(relative: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(relative)
}

fn parse_clover(relative: &str, root: &Path) -> Report {
    CloverParser.parse(&fixture(relative), root).unwrap()
}

fn parse_lcov(relative: &str, root: &Path) -> Report {
    LcovParser.parse(&fixture(relative), root).unwrap()
}

#[test]
fn clover_normal_reports_files_and_metrics() {
    let root = Path::new("/ci/checkout");
    let report = parse_clover("clover/normal.xml", root);

    assert_eq!(report.files.len(), 2);

    let foo = report.find(Path::new("src/Foo.php")).unwrap();
    assert_eq!(
        foo.metrics,
        Metrics {
            statements: 3,
            covered: 2
        }
    );
    assert_eq!(foo.uncovered_statements(), 1);
    assert_eq!(foo.uncovered_lines(), vec![5]);
    assert_eq!(
        foo.line(9),
        Some(&code_cov_core::model::LineCoverage {
            num: 9,
            hits: 1,
            kind: LineKind::Cond,
        })
    );
    assert_eq!(foo.line(4).unwrap().hits, 1);

    let baz = report.find(Path::new("src/Bar/Baz.php")).unwrap();
    assert_eq!(baz.uncovered_lines(), vec![3]);

    // Project-level totals are ignored; report totals come from files.
    assert_eq!(
        report.totals(),
        Metrics {
            statements: 5,
            covered: 3
        }
    );
    assert_eq!(report.totals().percent(), Some(60.0));
}

#[test]
fn clover_windows_paths_normalize_against_the_root() {
    let root = Path::new(r"C:\repo\app");
    let report = parse_clover("clover/windows-paths.xml", root);

    assert!(report.find(Path::new("src/Foo.php")).is_some());
    assert!(report.find(Path::new("src/Nested/Deep.php")).is_some());
    // Metrics missing on the second file: derived from its stmt lines.
    let deep = report.find(Path::new("src/Nested/Deep.php")).unwrap();
    assert_eq!(
        deep.metrics,
        Metrics {
            statements: 1,
            covered: 0
        }
    );
}

#[test]
fn clover_crlf_input_parses_like_lf_input() {
    let report = parse_clover("clover/crlf.xml", Path::new("/ci"));

    let foo = report.find(Path::new("src/Foo.php")).unwrap();
    assert_eq!(
        foo.metrics,
        Metrics {
            statements: 2,
            covered: 1
        }
    );
    assert_eq!(foo.uncovered_lines(), vec![2]);
}

#[test]
fn clover_edge_cases_cover_zero_statement_missing_metrics_and_no_lines() {
    let report = parse_clover("clover/edge-cases.xml", Path::new("/ci"));

    let zero = report.find(Path::new("src/Zero.php")).unwrap();
    assert_eq!(zero.metrics, Metrics::default());
    assert_eq!(zero.metrics.percent(), None);
    assert!(zero.lines.is_empty());

    // No <metrics> child: derived from stmt lines; the cond line is ignored
    // for statement totals.
    let no_metrics = report.find(Path::new("src/NoMetrics.php")).unwrap();
    assert_eq!(
        no_metrics.metrics,
        Metrics {
            statements: 2,
            covered: 1
        }
    );
    assert_eq!(no_metrics.uncovered_lines(), vec![2]);

    // Self-closing <file/> with no children at all.
    let no_lines = report.find(Path::new("src/NoLines.php")).unwrap();
    assert_eq!(no_lines.metrics, Metrics::default());
}

#[test]
fn clover_rejects_a_file_element_without_a_name() {
    let dir = std::env::temp_dir().join("code-cov-core-parsers");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("nameless.xml");
    std::fs::write(
        &path,
        "<coverage><project><file><line num=\"1\" type=\"stmt\" count=\"1\"/></file></project></coverage>",
    )
    .unwrap();

    let error = CloverParser.parse(&path, Path::new("/ci")).unwrap_err();
    assert!(error.to_string().contains("without a name"), "{error}");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn lcov_normal_reports_files_and_metrics() {
    let report = parse_lcov("lcov/normal.info", Path::new("/ci"));

    let foo = report.find(Path::new("src/Foo.php")).unwrap();
    assert_eq!(
        foo.metrics,
        Metrics {
            statements: 3,
            covered: 2
        }
    );
    assert_eq!(foo.uncovered_lines(), vec![5]);

    assert_eq!(
        report.totals(),
        Metrics {
            statements: 5,
            covered: 3
        }
    );
}

#[test]
fn lcov_missing_summary_derives_totals_and_dedupes_da_lines() {
    let report = parse_lcov("lcov/no-summary.info", Path::new("/ci"));

    let foo = report.find(Path::new("src/Foo.php")).unwrap();
    // Derived: two distinct DA lines, one covered. The duplicate DA:3,9
    // kept the max hit count.
    assert_eq!(
        foo.metrics,
        Metrics {
            statements: 2,
            covered: 1
        }
    );
    assert_eq!(foo.line(3).unwrap().hits, 9);
    assert_eq!(foo.lines.len(), 2);
}

#[test]
fn lcov_absolute_paths_normalize_against_the_root() {
    let report = parse_lcov("lcov/abs-paths.info", Path::new("/home/ci/app"));

    let foo = report.find(Path::new("src/Foo.php")).unwrap();
    assert_eq!(
        foo.metrics,
        Metrics {
            statements: 2,
            covered: 1
        }
    );
    assert!(report.find(Path::new("src/Relative.php")).is_some());
}

#[test]
fn lcov_crlf_input_parses_like_lf_input() {
    let report = parse_lcov("lcov/crlf.info", Path::new("/ci"));

    let foo = report.find(Path::new("src/Foo.php")).unwrap();
    assert_eq!(
        foo.metrics,
        Metrics {
            statements: 2,
            covered: 1
        }
    );
}

#[test]
fn each_parser_rejects_the_other_format() {
    let clover = fixture("clover/normal.xml");
    let lcov = fixture("lcov/normal.info");

    assert!(!LcovParser.can_parse(&clover));
    assert!(!CloverParser.can_parse(&lcov));
    assert!(!CloverParser.can_parse(Path::new("/does/not/exist.xml")));
    assert!(!LcovParser.can_parse(Path::new("/does/not/exist.info")));
}

#[test]
fn the_registry_sniffs_fixtures_and_parses_through_the_trait() {
    let registry = default_registry();

    let clover = fixture("clover/normal.xml");
    let parser = registry.for_path(&clover).expect("clover sniff");
    assert_eq!(parser.format(), FormatId::Clover);
    let report = parser.parse(&clover, Path::new("/ci")).unwrap();
    assert_eq!(report.files.len(), 2);

    let lcov = fixture("lcov/normal.info");
    let parser = registry.for_path(&lcov).expect("lcov sniff");
    assert_eq!(parser.format(), FormatId::Lcov);
    let report = parser.parse(&lcov, Path::new("/ci")).unwrap();
    assert_eq!(report.files.len(), 2);
}

#[test]
fn percent_rounds_to_one_decimal() {
    let report = Report::default();
    assert_eq!(report.totals().percent(), None);

    let mut report = parse_clover("clover/normal.xml", Path::new("/ci"));
    report.files.clear();
    assert_eq!(report.totals().percent(), None);

    report.files.push(code_cov_core::FileCoverage {
        path: "a.php".into(),
        lines: vec![],
        metrics: Metrics {
            statements: 3,
            covered: 1,
        },
    });
    assert_eq!(report.totals().percent(), Some(33.3));
}
