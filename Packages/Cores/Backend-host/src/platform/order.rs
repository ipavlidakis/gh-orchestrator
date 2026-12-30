//! The name comparisons that the Swift host does with Foundation. The order of
//! repository names is in `gh_platform`.

use icu_normalizer::ComposingNormalizerBorrowed;
use std::cmp::Ordering;

/// NFC.
pub(super) fn canonical(name: &str) -> String {
    ComposingNormalizerBorrowed::new_nfc()
        .normalize(name)
        .into_owned()
}

/// The key that makes two names the same name.
pub(super) fn key(name: &str) -> String {
    canonical(&name.to_lowercase())
}

/// By [`key`], then by the code points of the NFC form, so that both forms of a name keep their
/// order. Foundation sorts an accented letter beside its plain one.
pub(super) fn names(left: &str, right: &str) -> Ordering {
    key(left)
        .cmp(&key(right))
        .then_with(|| canonical(left).cmp(&canonical(right)))
}
