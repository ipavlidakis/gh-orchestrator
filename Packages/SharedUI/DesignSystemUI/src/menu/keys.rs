//! Which row the keyboard goes to. `rows` holds the title of each entry that
//! can be chosen, and `None` for the others.

/// The next row that can be chosen, wrapping at the ends.
pub fn step(rows: &[Option<&str>], from: Option<usize>, forward: bool) -> Option<usize> {
    let count = rows.len();
    let start = from.unwrap_or(if forward { count.wrapping_sub(1) } else { 0 });
    (1..=count)
        .map(|distance| {
            let distance = if forward { distance } else { count - distance };
            (start + distance) % count
        })
        .find(|&index| rows[index].is_some())
}

/// The row that the typed text names. One letter, also when repeated, goes to
/// the next row that starts with it. More letters narrow from the current row.
pub fn find(rows: &[Option<&str>], from: Option<usize>, typed: &str) -> Option<usize> {
    let typed = typed.to_lowercase();
    let first = typed.chars().next()?;
    let (prefix, skip) = if typed.chars().all(|letter| letter == first) {
        (first.to_string(), 1)
    } else {
        (typed, 0)
    };
    let start = from.map_or(0, |from| from + skip);
    (0..rows.len())
        .map(|distance| (start + distance) % rows.len())
        .find(|&index| rows[index].is_some_and(|title| title.to_lowercase().starts_with(&prefix)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: [Option<&str>; 5] = [None, Some("Refresh"), None, Some("Repair"), Some("Quit")];

    #[test]
    fn steps_over_rows_that_cannot_be_chosen_and_wraps() {
        assert_eq!(step(&ROWS, None, true), Some(1));
        assert_eq!(step(&ROWS, None, false), Some(4));
        assert_eq!(step(&ROWS, Some(1), true), Some(3));
        assert_eq!(step(&ROWS, Some(4), true), Some(1));
        assert_eq!(step(&ROWS, Some(1), false), Some(4));
        assert_eq!(step(&[None], None, true), None);
        assert_eq!(step(&[], None, false), None);
    }

    #[test]
    fn typing_cycles_on_one_letter_and_narrows_on_more() {
        assert_eq!(find(&ROWS, None, "r"), Some(1));
        assert_eq!(find(&ROWS, Some(1), "rr"), Some(3));
        assert_eq!(find(&ROWS, Some(3), "r"), Some(1));
        assert_eq!(find(&ROWS, Some(1), "rep"), Some(3));
        assert_eq!(find(&ROWS, Some(3), "Re"), Some(3));
        assert_eq!(find(&ROWS, None, "x"), None);
    }
}
