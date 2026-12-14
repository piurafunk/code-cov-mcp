//! Compression and expansion of line-number lists.
//!
//! Tools report uncovered lines as ranges to keep responses small:
//!
//! - Input is treated as a set: order does not matter and duplicates are
//!   dropped.
//! - Runs of three or more consecutive numbers collapse into an inclusive
//!   `start-end` range.
//! - Runs of one or two numbers stay as singles, because `12-13` reads worse
//!   than `12, 13`.
//! - Segments are joined with `", "`. The empty input compresses to `""`.
//!
//! [`parse_ranges`] is the exact inverse: it accepts the output of
//! [`compress_ranges`] (and any string built from the same segment grammar)
//! and returns the sorted, deduplicated line numbers.

use crate::error::RangeError;

/// Compress sorted, deduplicated line numbers into `"12-45, 78, 102-110"`.
#[must_use]
pub fn compress_ranges(lines: &[u32]) -> String {
    let mut numbers: Vec<u32> = lines.to_vec();
    numbers.sort_unstable();
    numbers.dedup();

    let mut segments: Vec<String> = Vec::new();
    for run in consecutive_runs(&numbers) {
        match run {
            [single] => segments.push(single.to_string()),
            [start, end] => segments.push(format!("{start}, {end}")),
            _ => {
                let start = run[0];
                let end = run[run.len() - 1];
                segments.push(format!("{start}-{end}"));
            }
        }
    }

    segments.join(", ")
}

/// Expand `"12-45, 78, 102-110"` back into sorted, deduplicated line
/// numbers. An empty (or whitespace-only) string expands to no lines.
pub fn parse_ranges(text: &str) -> std::result::Result<Vec<u32>, RangeError> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }

    let mut numbers: Vec<u32> = Vec::new();
    for segment in text.split(',') {
        let segment = segment.trim();
        if segment.is_empty() {
            return Err(RangeError::InvalidSegment {
                segment: segment.to_string(),
            });
        }

        if let Some((start, end)) = segment.split_once('-') {
            let start = parse_number(start, segment)?;
            let end = parse_number(end, segment)?;
            if end < start {
                return Err(RangeError::Reversed {
                    segment: segment.to_string(),
                });
            }
            numbers.extend(start..=end);
        } else {
            numbers.push(parse_number(segment, segment)?);
        }
    }

    numbers.sort_unstable();
    numbers.dedup();
    Ok(numbers)
}

/// Split sorted numbers into runs of consecutive values.
fn consecutive_runs(numbers: &[u32]) -> Vec<&[u32]> {
    let mut runs: Vec<&[u32]> = Vec::new();
    let mut start = 0;

    for index in 1..numbers.len() {
        // checked_add guards the u32::MAX boundary: a line number of u32::MAX
        // has no successor, so it can never extend a run.
        let is_consecutive = numbers[index - 1].checked_add(1) == Some(numbers[index]);
        if !is_consecutive {
            runs.push(&numbers[start..index]);
            start = index;
        }
    }

    if !numbers.is_empty() {
        runs.push(&numbers[start..]);
    }
    runs
}

fn parse_number(text: &str, segment: &str) -> std::result::Result<u32, RangeError> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(RangeError::InvalidSegment {
            segment: segment.to_string(),
        });
    }

    text.parse::<u32>().map_err(|_| RangeError::OutOfRange {
        number: text.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::{compress_ranges, parse_ranges};

    #[test]
    fn empty_input_compresses_to_an_empty_string() {
        assert_eq!(compress_ranges(&[]), "");
        assert_eq!(parse_ranges("").unwrap(), Vec::<u32>::new());
        assert_eq!(parse_ranges("   ").unwrap(), Vec::<u32>::new());
    }

    #[test]
    fn singles_and_pairs_stay_as_singles() {
        assert_eq!(compress_ranges(&[7]), "7");
        assert_eq!(compress_ranges(&[7, 9]), "7, 9");
        assert_eq!(compress_ranges(&[12, 13]), "12, 13");
    }

    #[test]
    fn runs_of_three_or_more_collapse() {
        assert_eq!(compress_ranges(&[12, 13, 14]), "12-14");
        assert_eq!(compress_ranges(&[12, 45]), "12, 45");
        assert_eq!(
            compress_ranges(&[12, 13, 14, 45, 78, 102, 103, 104, 110]),
            "12-14, 45, 78, 102-104, 110"
        );
    }

    #[test]
    fn unordered_and_duplicated_input_behaves_like_a_set() {
        assert_eq!(compress_ranges(&[3, 1, 2, 3, 2]), "1-3");
    }

    #[test]
    fn the_u32_ceiling_neither_overflows_nor_merges_a_pair() {
        // A pair stays singles even at the ceiling.
        assert_eq!(
            compress_ranges(&[u32::MAX - 1, u32::MAX]),
            format!("{}, {}", u32::MAX - 1, u32::MAX)
        );
        // A run of three collapses; MAX has no successor, so no panic.
        assert_eq!(
            compress_ranges(&[u32::MAX - 2, u32::MAX - 1, u32::MAX]),
            format!("{}-{}", u32::MAX - 2, u32::MAX)
        );
    }

    #[test]
    fn every_compressed_form_round_trips() {
        let cases: [&str; 6] = [
            "",
            "7",
            "12, 13",
            "12-14",
            "12-14, 45, 78, 102-104, 110",
            "1, 3-5, 10",
        ];

        for case in cases {
            let numbers = parse_ranges(case).unwrap();
            assert_eq!(
                compress_ranges(&numbers),
                case,
                "round trip failed for {case:?}"
            );
        }
    }

    #[test]
    fn parsing_rejects_garbage() {
        assert!(parse_ranges("12-").is_err());
        assert!(parse_ranges("12-4-8").is_err());
        assert!(parse_ranges("12-5").is_err()); // ends before it starts
        assert!(parse_ranges("twelve").is_err());
        assert!(parse_ranges("1, , 3").is_err());
        assert!(parse_ranges("4294967296").is_err()); // exceeds u32
    }

    #[test]
    fn parsing_expands_and_deduplicates() {
        assert_eq!(
            parse_ranges("5, 1-5, 9, 9").unwrap(),
            vec![1, 2, 3, 4, 5, 9]
        );
    }
}
