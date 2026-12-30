//! The name comparisons that the Swift host does with Foundation.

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
pub(super) fn repositories(left: &str, right: &str) -> Ordering {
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

/// The key that makes two names the same name.
///
/// ponytail: no NFC without `icu_normalizer`, so composed and decomposed names stay apart.
pub(super) fn key(name: &str) -> String {
    name.to_lowercase()
}

/// By [`key`], then by code point. Foundation sorts an accented letter beside its plain one.
pub(super) fn names(left: &str, right: &str) -> Ordering {
    key(left).cmp(&key(right)).then_with(|| left.cmp(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sorted by `localizedStandardCompare` on macOS 27.
    #[test]
    fn repositories_sort_as_foundation_sorts_them() {
        let golden: Vec<&str> = include_str!("../../tests/fixtures/repository_order.txt")
            .lines()
            .collect();
        assert!(golden.len() > 300);
        let mut sorted = golden.clone();
        sorted.sort();
        sorted.sort_by(|left, right| repositories(left, right));
        assert_eq!(sorted, golden);
    }
}
