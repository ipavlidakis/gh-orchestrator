use gpui::{Rgba, WindowAppearance, rgb};

/// The colour tokens every shared component draws with.
#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Rgba,
    pub foreground: Rgba,
    pub secondary: Rgba,
    pub border: Rgba,
    pub card: Rgba,
    pub accent: Rgba,
    /// A link in a page, and the branch chips.
    pub link: Rgba,
    /// Behind code, as AppKit's quaternary label.
    pub code: Rgba,
    /// The header of a comment card and the tiles of a status card.
    pub rail: Rgba,
    pub success: Rgba,
    pub danger: Rgba,
    pub warning: Rgba,
    pub solid: bool,
    pub sidebar: Rgba,
    pub toolbar: Rgba,
    pub content: Rgba,
    pub separator: Rgba,
}

impl Palette {
    pub fn for_window(appearance: WindowAppearance, solid: bool) -> Self {
        Self::new(
            matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            solid,
        )
    }

    /// The colours for a light or dark appearance. `solid` is true when the
    /// person asked the system for opaque surfaces.
    pub fn new(dark: bool, solid: bool) -> Self {
        if dark {
            Self {
                background: rgb(0x232326),
                foreground: rgb(0xeeeeef),
                secondary: rgb(0xb4b3b8),
                border: rgb(0x53525a),
                card: rgb(0x2d2d31),
                accent: rgb(0xb5a6ff),
                link: rgb(0x419cff),
                code: rgb(0xffffff).opacity(0.10),
                rail: rgb(0xffffff).opacity(0.043),
                success: rgb(0x56d364),
                danger: rgb(0xff7b72),
                warning: rgb(0xf0a050),
                solid,
                sidebar: rgb(0x2c2c30).opacity(if solid { 1. } else { 0.78 }),
                toolbar: rgb(0x28282b),
                content: rgb(0x1e1e20),
                separator: rgb(0xffffff).opacity(0.10),
            }
        } else {
            Self {
                background: rgb(0xf7f7f8),
                foreground: rgb(0x202026),
                secondary: rgb(0x5c5c63),
                border: rgb(0xdcdbe1),
                card: rgb(0xffffff),
                accent: rgb(0x3b2f88),
                link: rgb(0x0068da),
                code: rgb(0x000000).opacity(0.10),
                rail: rgb(0x000000).opacity(0.043),
                success: rgb(0x1a7f37),
                danger: rgb(0xb4202b),
                warning: rgb(0x8a4a00),
                solid,
                sidebar: rgb(0xeaeaee).opacity(if solid { 1. } else { 0.78 }),
                toolbar: rgb(0xfafafc),
                content: rgb(0xf4f4f6),
                separator: rgb(0x000000).opacity(0.09),
            }
        }
    }
}
