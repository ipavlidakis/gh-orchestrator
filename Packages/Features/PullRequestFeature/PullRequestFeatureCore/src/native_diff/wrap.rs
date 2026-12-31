//! Where a long line breaks. The face is monospaced, so columns give the breaks without shaping.

/// The columns of a tab stop.
pub const TAB: usize = 2;

/// The byte and the column at which each visual line of a line starts. A line breaks after its
/// last space that fits, or at the character that does not fit.
pub fn wrap_points(line: &str, width: usize) -> Vec<(usize, usize)> {
    let mut points = vec![(0, 0)];
    breaks(line, width, |byte, column| points.push((byte, column)));
    points
}

/// Gives each start of a visual line after the first one.
fn breaks(line: &str, width: usize, mut found: impl FnMut(usize, usize)) {
    let mut last = 0;
    let (mut column, mut used, mut space) = (0, 0, None);
    for (at, character) in line.char_indices() {
        let columns = match character {
            '\t' => TAB - column % TAB,
            _ if wide(character) => 2,
            _ => 1,
        };
        if used > 0 && used + columns > width {
            let (byte, start) = space
                .take()
                .filter(|(byte, _)| *byte > last)
                .unwrap_or((at, column));
            found(byte, start);
            last = byte;
            used = column - start;
            // The word after the space is wider than a line.
            if used > 0 && used + columns > width {
                found(at, column);
                last = at;
                used = 0;
            }
        }
        column += columns;
        used += columns;
        if matches!(character, ' ' | '\t') {
            space = Some((at + character.len_utf8(), column));
        }
    }
}

/// The number of visual lines of a line.
pub(super) fn visual_lines(line: &str, width: usize) -> usize {
    // No character takes more than two columns for each of its bytes.
    if line.len() * 2 <= width {
        return 1;
    }
    let mut count = 1;
    breaks(line, width, |_, _| count += 1);
    count
}

/// East Asian wide characters and emoji. They come from a fallback face that is wider than one
/// column. ponytail: a short table; take `char_width` of a Unicode crate if a script overflows.
fn wide(character: char) -> bool {
    matches!(u32::from(character),
        0x1100..=0x115F | 0x2600..=0x27BF | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF
        | 0x20000..=0x3FFFD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_diff::{FileDiff, LINE_HEIGHT, Layout};
    use crate::review::Side;

    fn lines(line: &str, width: usize) -> Vec<&str> {
        let points = wrap_points(line, width);
        let ends = points
            .iter()
            .skip(1)
            .map(|point| point.0)
            .chain([line.len()]);
        points
            .iter()
            .zip(ends)
            .map(|(from, to)| &line[from.0..to])
            .collect()
    }

    #[test]
    fn a_line_breaks_after_a_space_or_at_the_column_that_does_not_fit() {
        assert_eq!(lines("let value = other", 10), ["let value ", "= other"]);
        assert_eq!(lines("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(lines("ab cdefgh", 4), ["ab ", "cdef", "gh"]);
        // A tab goes to the next even column.
        assert_eq!(wrap_points("a\tbc\td", 4), [(0, 0), (2, 2), (5, 6)]);
        assert_eq!(lines("\t\t\tx", 4), ["\t\t", "\tx"]);
        // A wide character takes two columns and is not split.
        assert_eq!(lines("日本語ab", 5), ["日本", "語ab"]);
        assert_eq!(wrap_points("é日", 2), [(0, 0), (2, 1)]);
        assert_eq!(lines("", 1), [""]);
        assert_eq!(lines("日x", 1), ["日", "x"]);
    }

    #[test]
    fn wrapped_lines_take_their_height_in_both_layouts() {
        let diff = FileDiff::parse("@@ -1,2 +1,2 @@\n-abcdefghij\n+ab\n c").unwrap();
        let line = |count: usize| count as f32 * LINE_HEIGHT;
        let unified = Layout::with(&diff, false, Some(4));
        assert_eq!(
            [0, 1, 2].map(|at| unified.line_height(at)),
            [3, 1, 1].map(line)
        );
        assert_eq!(unified.top(2) - unified.top(0), line(4));
        // A point on the third visual line is still the first line.
        let third = unified.top(0) + line(2) + 1.;
        assert_eq!(unified.line_at(third), Some(0));
        assert_eq!((unified.nearest(third), unified.part_at(0, third)), (0, 2));
        assert_eq!(unified.line_at(unified.top(1)), Some(1));
        let band = &unified.bands[0];
        assert_eq!(unified.lines_in(band, third, third + 1.), 0..1);
        assert_eq!(unified.lines_in(band, unified.top(1), unified.top(2)), 1..2);
        // Both sides of a pair take the height of the taller one.
        let split = Layout::with(&diff, true, Some(4));
        assert_eq!([0, 1].map(|at| split.line_height(at)), [3, 1].map(line));
        assert_eq!(split.line_of(&diff, Side::Right, 1), Some(0));
        assert_eq!(split.height, unified.height - line(1));
        assert_eq!(Layout::new(&diff, false).line_height(0), LINE_HEIGHT);
    }
}
