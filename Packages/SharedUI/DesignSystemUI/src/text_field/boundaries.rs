//! Where the caret can stand, and where words begin and end, as Unicode says
//! (UAX #29). Byte offsets.

use std::ops::Range;
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

// The cursor has the whole text, so it asks for no other part and cannot fail.
pub fn previous_grapheme(text: &str, at: usize) -> usize {
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
}

pub fn next_grapheme(text: &str, at: usize) -> usize {
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    cursor
        .next_boundary(text, 0)
        .ok()
        .flatten()
        .unwrap_or(text.len())
}

/// The closest caret position at or before `at`.
pub fn snap(text: &str, at: usize) -> usize {
    let at = text.floor_char_boundary(at);
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    if cursor.is_boundary(text, 0).unwrap_or(true) {
        at
    } else {
        previous_grapheme(text, at)
    }
}

/// Words, and also each run of punctuation or emoji between them.
fn words(text: &str) -> impl DoubleEndedIterator<Item = Range<usize>> {
    text.split_word_bound_indices()
        .filter(|(_, word)| !word.trim().is_empty())
        .map(|(start, word)| start..start + word.len())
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

#[cfg(test)]
mod tests {
    use super::super::editor::{Editor, Motion};

    /// An emoji with a skin tone, a flag, a family and a letter with a
    /// combining accent: each is one place for the caret and one Backspace.
    #[test]
    fn a_cluster_is_one_step_and_one_backspace() {
        for cluster in [
            "\u{1F44D}\u{1F3FD}",
            "\u{1F1EC}\u{1F1F7}",
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
            "e\u{301}",
        ] {
            let mut editor = Editor::default();
            editor.set_value(&format!("a{cluster}b"));
            editor.motion(Motion::Left, false);
            editor.motion(Motion::Left, false);
            assert_eq!(editor.head(), 1, "{cluster}");
            editor.motion(Motion::Right, false);
            assert_eq!(editor.head(), 1 + cluster.len(), "{cluster}");
            // A click inside it goes to its start.
            editor.move_to(1 + cluster.chars().next().map_or(0, char::len_utf8), false);
            assert_eq!(editor.head(), 1, "{cluster}");
            editor.motion(Motion::Right, false);
            editor.delete(Motion::Left);
            assert_eq!(editor.text(), "ab", "{cluster}");
            editor.undo();
            // Undo puts the caret after the cluster.
            editor.motion(Motion::Left, false);
            editor.delete(Motion::Right);
            assert_eq!(editor.text(), "ab", "{cluster}");
        }
    }

    #[test]
    fn a_word_ends_at_punctuation() {
        let mut editor = Editor::default();
        editor.set_value("one, two");
        editor.motion(Motion::WordLeft, false);
        editor.motion(Motion::WordLeft, false);
        assert_eq!(editor.head(), 3);
        editor.select_word(1);
        assert_eq!(editor.selected(), "one");
    }
}
