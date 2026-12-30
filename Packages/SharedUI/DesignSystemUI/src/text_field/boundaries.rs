//! Where the caret can stand, and where words begin and end. Byte offsets.
//!
// ponytail: steps by `char` and splits words at white space, so the caret can
// stand inside an emoji or a composed letter. Correct boundaries need a
// segmentation dependency. Only this module changes then.

use std::ops::Range;

pub fn previous_grapheme(text: &str, at: usize) -> usize {
    text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
}

pub fn next_grapheme(text: &str, at: usize) -> usize {
    text[at..]
        .chars()
        .next()
        .map_or(text.len(), |c| at + c.len_utf8())
}

/// The closest caret position at or before `at`.
pub fn snap(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn words(text: &str) -> impl DoubleEndedIterator<Item = Range<usize>> {
    text.split_whitespace().map(|word| {
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        start..start + word.len()
    })
}

/// The start of the word before `at`.
pub fn previous_word(text: &str, at: usize) -> usize {
    words(text)
        .rev()
        .find(|word| word.start < at)
        .map_or(0, |word| word.start)
}

/// Windows stops at the start of the next word, Linux at its end.
pub fn next_word(text: &str, at: usize) -> usize {
    let stop = |word: Range<usize>| {
        if cfg!(target_os = "windows") {
            word.start
        } else {
            word.end
        }
    };
    words(text)
        .map(stop)
        .find(|stop| *stop > at)
        .unwrap_or(text.len())
}

/// The word or the gap that holds `at`.
pub fn word_at(text: &str, at: usize) -> Range<usize> {
    let mut gap = 0..text.len();
    for word in words(text) {
        if at < word.start {
            gap.end = word.start;
            break;
        }
        if at < word.end {
            return word;
        }
        gap.start = word.end;
    }
    gap
}
