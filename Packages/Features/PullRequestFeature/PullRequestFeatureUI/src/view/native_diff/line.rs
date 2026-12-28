//! The text of a line as it is drawn: tabs become spaces, and a very long line is cut to its
//! visible columns.
use pull_request_feature_core::native_diff::MAX_STYLED_LINE;
use std::ops::Range;

pub(super) const TAB: usize = 2;

pub(super) struct Display {
    pub text: String,
    /// The first drawn column.
    pub column: usize,
    /// The drawn position of each source byte, if a tab moves the text.
    positions: Option<Vec<usize>>,
}

impl Display {
    pub fn new(line: &str, visible: Range<usize>) -> Self {
        let cut = line.len() > MAX_STYLED_LINE;
        if !cut && !line.contains('\t') {
            return Self {
                text: line.to_owned(),
                column: 0,
                positions: None,
            };
        }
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
            if !cut {
                positions.extend(std::iter::repeat_n(text.len(), character.len_utf8()));
            }
            if !cut || column >= visible.start {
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
            positions: (!cut).then_some(positions),
        }
    }

    pub fn position(&self, source: usize) -> usize {
        self.positions
            .as_ref()
            .map_or(source, |positions| positions[source])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_stop_at_even_columns_and_long_lines_show_the_visible_part() {
        let display = Display::new("a\tb\té", 0..9);
        assert_eq!(display.text, "a b é");
        assert_eq!(
            [0, 1, 2, 3, 4, 6].map(|at| display.position(at)),
            [0, 1, 2, 3, 4, 6]
        );
        assert_eq!(Display::new("\tx", 0..9).position(1), 2);
        let long = "0123456789".repeat(200);
        let display = Display::new(&long, 1_005..1_010);
        assert_eq!((display.text.as_str(), display.column), ("56789", 1_005));
    }
}
