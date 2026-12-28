//! Syntax colours and changed words of a part of a hunk. It runs off the main thread.
use pull_request_feature_core::native_diff::{FileDiff, MAX_STYLED_LINE, RowKind, changed_words};
use rune_highlights::{Highlighter, Lang, Token};
use std::{cell::Cell, ops::Range, panic::catch_unwind};

/// The rows of a hunk that one background task styles.
pub(super) const CHUNK: usize = 1_024;
/// ponytail: rows before a chunk that give the lexer its context. A comment or string that starts
/// earlier gets the wrong colour. Keep the lexer state for each chunk if that occurs in practice.
const LEAD_IN: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub start: u16,
    pub end: u16,
    pub token: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RowStyle {
    pub spans: Vec<Span>,
    pub words: Vec<Range<usize>>,
}

pub(super) fn language(path: &str) -> Lang {
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.rsplit_once('.').map_or(name, |(_, end)| end);
    Lang::from_name(name).unwrap_or(Lang::PLAIN)
}

/// The captures that need another colour of the theme. `none` keeps the text colour.
fn captures(lang: Lang) -> &'static [(&'static str, &'static str)] {
    match lang.name() {
        "swift" => &[
            ("variable", "none"),
            ("punctuation.delimiter", "none"),
            ("operator", "punctuation"),
        ],
        "kotlin" => &[
            ("variable", "none"),
            ("property", "none"),
            ("punctuation.delimiter", "none"),
            ("punctuation.bracket", "none"),
        ],
        "shellscript" => &[
            ("operator", "punctuation"),
            ("punctuation.special", "punctuation"),
        ],
        _ => &[],
    }
}

/// The token that each token of a language is drawn as.
fn token_map(lang: Lang) -> Vec<u8> {
    let mut map: Vec<_> = Token::all().map(|token| token.index() as u8).collect();
    for (from, to) in captures(lang) {
        if let Some(from) = Token::from_name(from) {
            map[from.index()] = Token::from_name(to).unwrap_or(Token::NONE).index() as u8;
        }
    }
    map
}

thread_local! {
    static STYLING: Cell<bool> = const { Cell::new(false) };
}

/// True while a panic of this thread only stops the lexers. The app must end on each other panic.
pub fn is_styling() -> bool {
    STYLING.get()
}

/// Shows plain text if the lexers panic. This needs `panic = "unwind"`.
pub(super) fn style_or_plain(
    diff: &FileDiff,
    hunk: usize,
    chunk: Range<usize>,
    lang: Lang,
) -> Vec<RowStyle> {
    let rows = chunk.len();
    STYLING.set(true);
    let styles = catch_unwind(|| style(diff, hunk, chunk, lang));
    STYLING.set(false);
    styles.unwrap_or_else(|_| vec![RowStyle::default(); rows])
}

/// A line with this text makes the fixture panic, to prove that the app stays open.
#[cfg(any(test, feature = "render-fixture"))]
const PANIC: &str = "fixture-force-lexer-panic";

fn style(diff: &FileDiff, hunk: usize, chunk: Range<usize>, lang: Lang) -> Vec<RowStyle> {
    let mut styles = vec![RowStyle::default(); chunk.len()];
    let hunk = &diff.hunks[hunk];
    let lead_in = chunk.start.saturating_sub(LEAD_IN).max(hunk.rows.start);
    let mut highlighter = Highlighter::new();
    let tokens = token_map(lang);
    for changed in [RowKind::Deletion, RowKind::Addition] {
        if changed == RowKind::Deletion
            && !diff.rows[chunk.clone()]
                .iter()
                .any(|row| row.kind == changed)
        {
            continue;
        }
        let mut source = String::new();
        let mut lines = Vec::new();
        for index in lead_in..chunk.end {
            let row = diff.rows[index];
            if row.kind == RowKind::Context || row.kind == changed {
                let line = diff.line(row);
                lines.push((index, source.len()));
                if line.len() <= MAX_STYLED_LINE {
                    source.push_str(line);
                }
                source.push('\n');
            }
        }
        #[cfg(any(test, feature = "render-fixture"))]
        assert!(!source.contains(PANIC), "forced by the fixture");
        let mut line = 0;
        for (range, token) in highlighter.highlight(lang, &source) {
            while lines
                .get(line + 1)
                .is_some_and(|(_, start)| *start <= range.start)
            {
                line += 1;
            }
            // A token can cover more than one line.
            for (position, (index, start)) in lines.iter().enumerate().skip(line) {
                if *start >= range.end {
                    break;
                }
                let end = lines
                    .get(position + 1)
                    .map_or(source.len(), |(_, next)| *next)
                    - 1;
                let (from, to) = (range.start.max(*start), range.end.min(end));
                let owned = changed == RowKind::Addition || diff.rows[*index].kind == changed;
                if from < to && *index >= chunk.start && owned {
                    styles[index - chunk.start].spans.push(Span {
                        start: (from - start) as u16,
                        end: (to - start) as u16,
                        token: tokens[token.index()],
                    });
                }
            }
        }
    }
    for (old, new) in diff.edited_pairs(hunk) {
        if !chunk.contains(&old) && !chunk.contains(&new) {
            continue;
        }
        let (left, right) = (diff.line(diff.rows[old]), diff.line(diff.rows[new]));
        if left.len().max(right.len()) > MAX_STYLED_LINE {
            continue;
        }
        let (removed, added) = changed_words(left, right);
        for (index, words) in [(old, removed), (new, added)] {
            if chunk.contains(&index) {
                styles[index - chunk.start].words = words;
            }
        }
    }
    styles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_capture_changes_name_known_languages_and_tokens() {
        for file in ["a.swift", "a.kt", "a.sh"] {
            let changes = captures(language(file));
            assert!(!changes.is_empty(), "{file}");
            for (from, to) in changes {
                assert!(Token::from_name(from).is_some());
                assert!(*to == "none" || Token::from_name(to).is_some());
            }
        }
    }

    #[test]
    fn common_file_names_have_a_lexer() {
        let names = "swift kt kts js mjs cjs ts tsx jsx json py css html md sh yml yaml rs";
        for name in names.split(' ') {
            assert_ne!(language(&format!("a.{name}")), Lang::PLAIN, "{name}");
        }
    }

    #[test]
    fn a_panic_gives_plain_text() {
        let patch = format!("@@ -1 +1,2 @@\n let a = 1;\n+// {PANIC}");
        let diff = FileDiff::parse(&patch).unwrap();
        let styles = style_or_plain(&diff, 0, 0..2, language("a.rs"));
        assert_eq!(styles, vec![RowStyle::default(); 2]);
    }

    #[test]
    fn each_side_keeps_its_own_colours_and_words() {
        let patch =
            "@@ -1,3 +1,3 @@\n /* one\n-two */ let a = \"é\";\n+two */ let b = \"é\";\n three";
        let diff = FileDiff::parse(patch).unwrap();
        let styles = style(&diff, 0, 0..4, language("a/b.rs"));
        for (index, text) in [(1, "a"), (2, "b")] {
            let line = diff.line(diff.rows[index]);
            let named = |name: &str| -> Vec<&str> {
                let token = rune_highlights::Token::from_name(name).unwrap().index() as u8;
                let spans = styles[index]
                    .spans
                    .iter()
                    .filter(|span| span.token == token);
                spans
                    .map(|span| line[span.start.into()..span.end.into()].trim())
                    .collect()
            };
            assert_eq!(named("comment"), ["two */"]);
            assert_eq!(named("string"), ["\"é\""]);
            assert_eq!(styles[index].words.len(), 1);
            assert_eq!(&line[styles[index].words[0].clone()], text);
        }
        assert_eq!(style(&diff, 0, 2..4, language("a/b.rs")), styles[2..4]);
    }
}
