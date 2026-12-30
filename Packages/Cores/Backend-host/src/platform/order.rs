//! The name comparisons that the Swift host does with Foundation. The order of
//! repository names is in `gh_platform`.

use std::cmp::Ordering;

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
