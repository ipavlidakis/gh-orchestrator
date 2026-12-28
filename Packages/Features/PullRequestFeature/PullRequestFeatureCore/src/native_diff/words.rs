use std::ops::Range;

/// The words that differ between two versions of a line, as byte ranges of each version.
/// The word boundaries match `diffWordsWithSpace` from jsdiff, which the web view uses.
pub fn changed_words(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let (left, right) = (words(old), words(new));
    let same = |a: &Range<usize>, b: &Range<usize>| old[a.clone()] == new[b.clone()];
    let prefix = left
        .iter()
        .zip(&right)
        .take_while(|(a, b)| same(a, b))
        .count();
    let suffix = left[prefix..]
        .iter()
        .rev()
        .zip(right[prefix..].iter().rev())
        .take_while(|(a, b)| same(a, b))
        .count();
    let left = &left[prefix..left.len() - suffix];
    let right = &right[prefix..right.len() - suffix];
    // ponytail: a full table is O(n*m). The caller compares lines of at most 1,000 bytes.
    let width = right.len() + 1;
    let mut common = vec![0u16; (left.len() + 1) * width];
    for (i, a) in left.iter().enumerate().rev() {
        for (j, b) in right.iter().enumerate().rev() {
            common[i * width + j] = if same(a, b) {
                common[(i + 1) * width + j + 1] + 1
            } else {
                common[(i + 1) * width + j].max(common[i * width + j + 1])
            };
        }
    }
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    while i < left.len() || j < right.len() {
        if i < left.len() && j < right.len() && same(&left[i], &right[j]) {
            i += 1;
            j += 1;
        } else if j == right.len()
            || (i < left.len() && common[(i + 1) * width + j] >= common[i * width + j + 1])
        {
            join(&mut removed, left[i].clone());
            i += 1;
        } else {
            join(&mut added, right[j].clone());
            j += 1;
        }
    }
    (removed, added)
}

fn join(ranges: &mut Vec<Range<usize>>, next: Range<usize>) {
    match ranges.last_mut() {
        Some(last) if last.end == next.start => last.end = next.end,
        _ => ranges.push(next),
    }
}

#[derive(PartialEq)]
enum Class {
    Word,
    Space,
    Mark,
}

fn class(character: char) -> Class {
    match character {
        'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '\u{ad}' => Class::Word,
        '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{2c6}' => Class::Word,
        '\u{2c8}'..='\u{2d7}' | '\u{2de}'..='\u{2ff}' | '\u{1e00}'..='\u{1eff}' => Class::Word,
        _ if character.is_whitespace() => Class::Space,
        _ => Class::Mark,
    }
}

fn words(line: &str) -> Vec<Range<usize>> {
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut previous = Class::Mark;
    for (start, character) in line.char_indices() {
        let end = start + character.len_utf8();
        let class = class(character);
        match words.last_mut() {
            Some(word) if class != Class::Mark && class == previous => word.end = end,
            _ => words.push(start..end),
        }
        previous = class;
    }
    words
}
