use gpui::{Rgba, rgb};

/// The colour tokens every shared component draws with.
#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Rgba,
    pub foreground: Rgba,
    pub secondary: Rgba,
    pub border: Rgba,
    pub card: Rgba,
    pub accent: Rgba,
    pub success: Rgba,
    pub danger: Rgba,
    pub warning: Rgba,
    pub solid: bool,
}

impl Palette {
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
                success: rgb(0x56d364),
                danger: rgb(0xff7b72),
                warning: rgb(0xf0a050),
                solid,
            }
        } else {
            Self {
                background: rgb(0xf7f7f8),
                foreground: rgb(0x202026),
                secondary: rgb(0x5c5c63),
                border: rgb(0xdcdbe1),
                card: rgb(0xffffff),
                accent: rgb(0x3b2f88),
                success: rgb(0x1a7f37),
                danger: rgb(0xb4202b),
                warning: rgb(0x8a4a00),
                solid,
            }
        }
    }
}
