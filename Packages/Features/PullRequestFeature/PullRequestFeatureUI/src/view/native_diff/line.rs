//! The text of a line as it is drawn: tabs become spaces, and a very long line is cut to its
//! visible columns.
use pull_request_feature_core::native_diff::{MAX_STYLED_LINE, TAB, wrap_points};
use std::ops::Range;

pub(super) struct Display {
    pub text: String,
    /// The first drawn column.
    pub column: usize,
    /// The first drawn byte of the source.
    first: usize,
    /// The drawn position of each source byte after the first one.
    positions: Vec<usize>,
}

/// The visual lines of a wrapped line: the bytes of each one, and its drawn text.
pub(super) fn parts(line: &str, width: usize) -> Vec<(Range<usize>, Display)> {
    let points = wrap_points(line, width);
    let ends = points.iter().skip(1).map(|point| point.0);
    let ends = ends.chain([line.len()]);
    points
        .iter()
        .zip(ends)
        .map(|(&(start, column), end)| (start..end, Display::part(line, start..end, column)))
        .collect()
}

impl Display {
    /// The bytes of a line that start at a column. They are drawn from the left edge.
    fn part(line: &str, bytes: Range<usize>, mut column: usize) -> Self {
        let first = bytes.start;
        let mut text = String::new();
        let mut positions = Vec::new();
        for character in line[bytes].chars() {
            let width = if character == '\t' {
                TAB - column % TAB
            } else {
                1
            };
            positions.extend(std::iter::repeat_n(text.len(), character.len_utf8()));
            if character == '\t' {
                text.extend(std::iter::repeat_n(' ', width));
            } else {
                text.push(character);
            }
            column += width;
        }
        positions.push(text.len());
        Self {
            text,
            column: 0,
            first,
            positions,
        }
    }

    pub fn new(line: &str, visible: Range<usize>) -> Self {
        let cut = line.len() > MAX_STYLED_LINE;
        let mut first = 0;
        let mut text = String::new();
        let mut positions = Vec::new();
        let mut column = 0;
        // ponytail: this reads a cut line from its start on each frame and counts each character
        // as one column. Keep column marks for each line if megabyte lines become common.
        for character in line.chars() {
            if cut && column >= visible.end {
                break;
            }
            let width = if character == '\t' {
                TAB - column % TAB
            } else {
                1
            };
            if cut && column < visible.start {
                first += character.len_utf8();
            } else {
                positions.extend(std::iter::repeat_n(text.len(), character.len_utf8()));
                if character == '\t' {
                    text.extend(std::iter::repeat_n(' ', width));
                } else {
                    text.push(character);
                }
            }
            column += width;
        }
        positions.push(text.len());
        Self {
            text,
            column: if cut { visible.start.min(column) } else { 0 },
            first,
            positions,
        }
    }

    pub fn position(&self, source: usize) -> usize {
        let index = source.saturating_sub(self.first);
        self.positions[index.min(self.positions.len() - 1)]
    }

    /// The source byte that is drawn at a position. The inside of a tab gives the byte after it.
    pub fn source(&self, position: usize) -> usize {
        self.first + self.positions.partition_point(|at| *at < position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrapped_part_keeps_the_positions_of_the_line() {
        let parts = parts("abc\tde fg", 6);
        let text: Vec<_> = parts.iter().map(|(_, part)| part.text.as_str()).collect();
        assert_eq!(text, ["abc ", "de fg"]);
        let (bytes, second) = &parts[1];
        assert_eq!(
            (bytes.clone(), second.position(5), second.source(1)),
            (4..9, 1, 5)
        );
        // A position before the part is at its start.
        assert_eq!((second.position(0), second.position(99)), (0, 5));
    }

    #[test]
    fn tabs_stop_at_even_columns_and_long_lines_show_the_visible_part() {
        let display = Display::new("a\tb\té", 0..9);
        assert_eq!(display.text, "a b é");
        assert_eq!(
            [0, 1, 2, 3, 4, 6].map(|at| display.position(at)),
            [0, 1, 2, 3, 4, 6]
        );
        assert_eq!([0, 2, 3, 6].map(|at| display.source(at)), [0, 2, 3, 6]);
        let tab = Display::new("\tx", 0..9);
        assert_eq!((tab.position(1), tab.source(1), tab.source(2)), (2, 1, 1));
        let long = "0123456789".repeat(200);
        let display = Display::new(&long, 1_005..1_010);
        assert_eq!((display.text.as_str(), display.column), ("56789", 1_005));
        assert_eq!((display.position(3), display.source(2)), (0, 1_007));
    }
}
