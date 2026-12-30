use std::{cmp::Ordering, iter::Peekable, str::Chars};

/// Ignores case and compares digit runs as numbers, as macOS does for names.
// ponytail: code point order, not the locale's collation. Accented letters sort
// after `z`. ICU is the upgrade, and it needs the owner's approval.
pub fn compare_names(left: &str, right: &str) -> Ordering {
    let (mut a, mut b) = (left.chars().peekable(), right.chars().peekable());
    loop {
        let order = match (a.peek(), b.peek()) {
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (x, y) = (number(&mut a), number(&mut b));
                x.len().cmp(&y.len()).then_with(|| x.cmp(&y))
            }
            (Some(_), Some(_)) => {
                let lower = |c: Option<char>| c.into_iter().flat_map(char::to_lowercase);
                lower(a.next()).cmp(lower(b.next()))
            }
            (None, None) => return left.cmp(right),
            (x, y) => x.is_some().cmp(&y.is_some()),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// Takes a digit run and drops its leading zeros.
fn number(chars: &mut Peekable<Chars>) -> String {
    let mut digits = String::new();
    while let Some(c) = chars.next_if(char::is_ascii_digit) {
        if c != '0' || !digits.is_empty() {
            digits.push(c);
        }
    }
    digits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_like_names() {
        let mut names = ["b", "repo10", "A", "repo2", "a", "Repo1", "repo"];
        names.sort_by(|a, b| compare_names(a, b));
        assert_eq!(names, ["A", "a", "b", "repo", "Repo1", "repo2", "repo10"]);
    }
}
