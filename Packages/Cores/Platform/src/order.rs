//! Name order, shared by the Rust backend host and the Linux and Windows adapters.

use std::cmp::Ordering;

/// What decides first. The order of the variants is Foundation's: marks, numbers, letters.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
    Mark(u32),
    /// The length and the digits of a number without its leading zeros.
    Number(usize, &'a str),
    Letter(char),
}

/// `localizedStandardCompare` for the characters of a repository name: digits count by value.
/// Upper case and then leading zeros decide only between otherwise equal names.
///
/// ponytail: other characters sort by code point, not by the collation of the locale.
pub fn compare_repository_names(left: &str, right: &str) -> Ordering {
    let (first, second) = (elements(left), elements(right));
    let keys = first.iter().map(|e| &e.0).cmp(second.iter().map(|e| &e.0));
    keys.then_with(|| first.iter().map(|e| e.1).cmp(second.iter().map(|e| e.1)))
        .then_with(|| left.cmp(right))
}

/// Each element with its tie-break.
fn elements(name: &str) -> Vec<(Key<'_>, usize)> {
    let mut rest = name;
    let mut elements = Vec::new();
    while let Some(first) = rest.chars().next() {
        let mut used = first.len_utf8();
        elements.push(if first.is_ascii_digit() {
            let end = rest.find(|c: char| !c.is_ascii_digit());
            used = end.unwrap_or(rest.len());
            let digits = rest[..used].trim_start_matches('0');
            (Key::Number(digits.len(), digits), used - digits.len())
        } else if first.is_alphabetic() {
            let lower = first.to_lowercase().next().unwrap_or(first);
            (Key::Letter(lower), usize::from(first.is_uppercase()))
        } else {
            let mark = " _-./".find(first).map(|at| at as u32);
            (Key::Mark(mark.unwrap_or(5 + u32::from(first))), 0)
        });
        rest = &rest[used..];
    }
    elements
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_like_names() {
        let mut names = ["b", "repo10", "A", "repo2", "a", "Repo1", "repo"];
        names.sort_by(|a, b| compare_repository_names(a, b));
        assert_eq!(names, ["a", "A", "b", "repo", "Repo1", "repo2", "repo10"]);
    }
}
