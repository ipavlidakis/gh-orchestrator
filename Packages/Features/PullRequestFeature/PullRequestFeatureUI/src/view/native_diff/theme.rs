//! Colours of the pierre-light and pierre-dark themes (Apache-2.0), as the web view shows them.
use gpui::{Hsla, Rgba, rgb};
use rune_highlights::Token;

pub(super) struct Theme {
    pub dark: bool,
    pub text: Hsla,
    /// The number of an unchanged line, and the text of a separator.
    pub number: Rgba,
    pub base: Rgba,
    pub separator: Rgba,
    /// The space beside a comment card.
    pub slot: Rgba,
    /// The lines of a selection and their numbers, for unchanged lines.
    pub context: Shade,
    pub selected_number: Rgba,
    /// The stripes of a line that only the other side has.
    pub hatch: Rgba,
    pub addition: Side,
    pub deletion: Side,
    tokens: Vec<Hsla>,
}

/// The colours of the code and of the number, first without and then with a selection.
type Shade = [[Rgba; 2]; 2];

pub(super) struct Side {
    pub mark: Rgba,
    pub shade: Shade,
    pub word: Rgba,
}

impl Theme {
    pub fn new(dark: bool) -> Self {
        let pick = |light: u32, night: u32| rgb(if dark { night } else { light });
        let side = |mark: Rgba, shade| Side {
            mark,
            shade,
            word: mark.opacity(if dark { 0.2 } else { 0.15 }),
        };
        let text = pick(0x0a0a0a, 0xfafafa);
        let mut tokens = vec![text.into(); Token::all().count()];
        for token in Token::all() {
            if let Some((light, night)) = token_color(token.name()) {
                tokens[token.index()] = pick(light, night).into();
            }
        }
        Self {
            dark,
            text: text.into(),
            number: pick(0x575757, 0x9d9d9d),
            base: pick(0xffffff, 0x0a0a0a),
            separator: pick(0xf3f3f3, 0x2b2b2b),
            slot: pick(0xfafafa, 0x1a1a1a),
            context: [
                [pick(0xffffff, 0x0a0a0a); 2],
                [pick(0xe0edff, 0x1f2d3f), pick(0xd4e6ff, 0x234163)],
            ],
            selected_number: pick(0x1a5c95, 0x67adff),
            hatch: pick(0xe7e7e7, 0x1a1a1b),
            addition: side(
                pick(0x18a46c, 0x07c480),
                [
                    [pick(0xe7f4ec, 0x182d22), pick(0xedf7f1, 0x16241c)],
                    [pick(0xcee4f0, 0x234753), pick(0xc8e1f5, 0x255370)],
                ],
            ),
            deletion: side(
                pick(0xd52c36, 0xff2e3f),
                [
                    [pick(0xffe8e4, 0x381917), pick(0xffeeeb, 0x2d1714)],
                    [pick(0xe2dbea, 0x46374a), pick(0xd6daf1, 0x42496a)],
                ],
            ),
            tokens,
        }
    }

    pub fn token(&self, index: u8) -> Hsla {
        self.tokens
            .get(usize::from(index))
            .copied()
            .unwrap_or(self.text)
    }
}

/// The theme colour of a capture name, or of its nearest parent.
fn token_color(name: &str) -> Option<(u32, u32)> {
    let color = match name {
        "comment" | "hint" => (0x737373, 0x737373),
        "string" | "text.literal" => (0x199f43, 0x5ecc71),
        "string.escape" => (0x16a994, 0x61d5c0),
        "string.regex" => (0x17a5af, 0x64d1db),
        "number" | "boolean" | "constant.builtin" => (0x1ca1c7, 0x68cdf2),
        "constant" | "enum" | "variant" => (0xd5a910, 0xffd452),
        "keyword" | "preproc" | "punctuation.special" => (0xd32a61, 0xff678d),
        "variable" | "property" | "embedded" => (0xd47628, 0xffa359),
        "variable.special" | "namespace" | "label" => (0xd5901c, 0xffab16),
        "variable.parameter" => (0x636363, 0xa3a3a3),
        "punctuation" => (0x636363, 0x636363),
        "function" => (0x693acf, 0x9d6afb),
        "type" | "constructor" => (0xa631be, 0xd568ea),
        "operator" => (0x08c0ef, 0x08c0ef),
        "attribute" => (0x1a85d4, 0x69b1ff),
        "tag" | "title" => (0xd5512f, 0xff855e),
        _ => return token_color(name.rsplit_once('.')?.0),
    };
    Some(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_without_a_colour_uses_its_parent() {
        assert_eq!(token_color("keyword.control"), token_color("keyword"));
        assert_ne!(token_color("string.escape"), token_color("string"));
        assert_eq!(token_color("none"), None);
    }
}
