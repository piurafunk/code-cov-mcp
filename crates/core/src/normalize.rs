//! The path-normalization rule every parser shares.
//!
//! Coverage reports record file paths the way the *coverage tool* saw them:
//! absolute (`/home/ci/app/src/Foo.php`), Windows-absolute
//! (`C:\Users\ci\app\src\Foo.php`), or already relative
//! (`src/Foo.php`). Every parser must fold those into one canonical,
//! root-relative form so tool callers can ask for `src/Foo.php` and get an
//! answer regardless of where the report was generated.
//!
//! The rule, in order:
//!
//! 1. Unify separators: every `\` becomes `/`.
//! 2. Strip a Windows drive prefix (`C:/...` -> `...`).
//! 3. Strip a leading slice that equals the project root (lexically).
//! 4. Drop empty, `.` segments and resolve `..` segments where possible.
//!
//! What remains is a `..`-free relative path. Absolute paths that are *not*
//! under the root keep their path after the leading `/` (e.g.
//! `/home/ci/app/...` with root `/other` becomes `home/ci/app/...`) — the
//! server compares those loosely, which is better than losing the file.

use std::path::{Path, PathBuf};

/// Normalize one raw report path against the project root.
#[must_use]
pub fn normalize_reported_path(raw: &str, root: &Path) -> PathBuf {
    let raw_unified = raw.replace('\\', "/");
    let unified = strip_windows_drive(&raw_unified);
    let root_unified = root.to_string_lossy().replace('\\', "/");
    let root_prefix = strip_windows_drive(&root_unified);
    let unified = strip_root_prefix(unified, root_prefix);

    PathBuf::from(clean_components(unified))
}

/// Drop a leading `X:` drive prefix, keeping everything after it:
/// `C:/a/b` -> `/a/b`, `C:a/b` -> `a/b`.
fn strip_windows_drive(path: &str) -> &str {
    let bytes = path.as_bytes();
    if bytes.len() > 2 && bytes[1] == b':' {
        return &path[2..];
    }
    path
}

/// Strip `root_prefix` (already separator-unified) from the front of
/// `path`, keeping the remainder.
fn strip_root_prefix<'a>(path: &'a str, root_prefix: &'a str) -> &'a str {
    let root_prefix = root_prefix.trim_end_matches('/');
    if root_prefix.is_empty() {
        return path;
    }

    match path.strip_prefix(root_prefix) {
        Some(rest) => rest.strip_prefix('/').unwrap_or(rest),
        None => path,
    }
}

/// Collapse `.`, `..` and empty segments; join with `/`.
fn clean_components(path: &str) -> String {
    let mut cleaned: Vec<&str> = Vec::new();

    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => match cleaned.last() {
                Some(&last) if last != ".." => {
                    cleaned.pop();
                }
                _ => cleaned.push(".."),
            },
            other => cleaned.push(other),
        }
    }

    cleaned.join("/")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::normalize_reported_path;

    #[test]
    fn relative_paths_just_get_cleaned() {
        let root = Path::new("/home/ci/app");

        assert_eq!(
            normalize_reported_path("src/Foo.php", root),
            Path::new("src/Foo.php")
        );
        assert_eq!(
            normalize_reported_path("./src/./Foo.php", root),
            Path::new("src/Foo.php")
        );
        assert_eq!(
            normalize_reported_path("src/../src/Foo.php", root),
            Path::new("src/Foo.php")
        );
    }

    #[test]
    fn absolute_paths_under_the_root_become_relative() {
        let root = Path::new("/home/ci/app");

        assert_eq!(
            normalize_reported_path("/home/ci/app/src/Foo.php", root),
            Path::new("src/Foo.php")
        );
        assert_eq!(
            normalize_reported_path("/home/ci/app/", root),
            Path::new("")
        );
    }

    #[test]
    fn windows_separators_and_drives_are_folded() {
        let root = Path::new("C:/Users/ci/app");

        assert_eq!(
            normalize_reported_path(r"C:\Users\ci\app\src\Foo.php", root),
            Path::new("src/Foo.php")
        );
        assert_eq!(
            normalize_reported_path(r"src\Foo.php", root),
            Path::new("src/Foo.php")
        );
    }

    #[test]
    fn absolute_paths_outside_the_root_keep_their_tail() {
        let root = Path::new("/other");

        assert_eq!(
            normalize_reported_path("/home/ci/app/src/Foo.php", root),
            Path::new("home/ci/app/src/Foo.php")
        );
    }

    #[test]
    fn leading_dotdot_is_preserved_when_it_cannot_be_resolved() {
        let root = Path::new("/app");

        assert_eq!(
            normalize_reported_path("../shared/Foo.php", root),
            Path::new("../shared/Foo.php")
        );
    }
}
