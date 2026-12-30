//! Shared type, spacing and shape values in logical points.

pub mod typography {
    pub const CAPTION: f32 = 11.;
    pub const COMPACT_METADATA: f32 = 11.5;
    pub const METADATA: f32 = 12.;
    pub const BODY: f32 = 12.5;
    pub const TOOLBAR_TITLE: f32 = 13.;
    pub const SECTION_TITLE: f32 = 14.;
    pub const PAGE_TITLE: f32 = 15.;
    pub const DISPLAY_TITLE: f32 = 21.;
}

pub mod spacing {
    pub const CONTROL_GAP: f32 = 8.;
    pub const TOOLBAR_INSET: f32 = 14.;
    pub const CONTENT_GAP: f32 = 20.;
    pub const CONTENT_INSET: f32 = 28.;
}

pub mod radius {
    pub const CONTROL: f32 = 6.;
    pub const BUTTON: f32 = 7.;
    pub const SETTINGS_CARD: f32 = 10.;
}

/// Font families. GPUI matches a family by its exact name and draws a missing
/// one with a proportional face, so each system names a face that it has.
pub mod family {
    use gpui::{App, FontWeight, font, px};
    use std::sync::OnceLock;

    /// Linux distributions install different faces, and GPUI does not resolve
    /// the fontconfig alias `monospace`. The first installed face wins.
    const LINUX: [&str; 5] = [
        "DejaVu Sans Mono",
        "Noto Sans Mono",
        "Liberation Mono",
        "Adwaita Mono",
        "Ubuntu Mono",
    ];
    static CHOSEN: OnceLock<&str> = OnceLock::new();

    /// The system face, by the name that GPUI takes.
    const SYSTEM: &str = ".SystemUIFont";
    /// On Linux GPUI means "IBM Plex Sans" by that name, which few systems have.
    /// It then takes a fallback face at weight 400, whatever weight was asked,
    /// so nothing is bold. A family that is installed keeps the weight.
    /// Remove this after an update of GPUI that keeps the weight.
    const LINUX_SANS: [&str; 7] = [
        "Ubuntu Sans",
        "Ubuntu",
        "Adwaita Sans",
        "Cantarell",
        "Noto Sans",
        "DejaVu Sans",
        "Liberation Sans",
    ];
    static CHOSEN_SANS: OnceLock<&str> = OnceLock::new();

    fn first_installed(wanted: &[&'static str], installed: &[String]) -> Option<&'static str> {
        wanted
            .iter()
            .copied()
            .find(|face| installed.iter().any(|name| name == face))
    }

    /// Chooses the Linux faces from the installed fonts. Call it once at startup.
    pub fn choose(cx: &App) {
        if cfg!(target_os = "linux") {
            let installed = cx.text_system().all_font_names();
            CHOSEN.get_or_init(|| first_installed(&LINUX, &installed).unwrap_or(LINUX[0]));
            CHOSEN_SANS.get_or_init(|| first_installed(&LINUX_SANS, &installed).unwrap_or(SYSTEM));
        }
    }

    /// The face for text.
    pub fn sans() -> &'static str {
        CHOSEN_SANS.get().copied().unwrap_or(SYSTEM)
    }

    /// The face for emoji. On Linux the text face has its own heart, which would
    /// win over the colour one.
    pub fn emoji() -> &'static str {
        if cfg!(target_os = "linux") {
            "Noto Color Emoji"
        } else {
            sans()
        }
    }

    /// Prints the Linux text face. The capture check reads this line, to see
    /// that bold text is drawn.
    pub fn report(cx: &App) {
        if cfg!(target_os = "linux") {
            let (regular, bold) = sans_widths(cx);
            println!("sans: {}, regular {regular}, bold {bold}", sans());
        }
    }

    /// How wide a word is in the text face, at weight 400 and at weight 600.
    /// The two are the same when the system draws no bold.
    fn sans_widths(cx: &App) -> (f32, f32) {
        let text = cx.text_system();
        let width = |weight| {
            let mut face = font(sans());
            face.weight = weight;
            let id = text.resolve_font(&face);
            "Merging is blocked"
                .chars()
                .filter_map(|letter| text.advance(id, px(100.), letter).ok())
                .map(|advance| f32::from(advance.width))
                .sum()
        };
        (width(FontWeight::NORMAL), width(FontWeight::SEMIBOLD))
    }

    /// The face for code.
    pub fn monospace() -> &'static str {
        if cfg!(target_os = "macos") {
            ".AppleSystemUIFontMonospaced"
        } else if cfg!(target_os = "windows") {
            "Consolas"
        } else {
            CHOSEN.get().copied().unwrap_or(LINUX[0])
        }
    }

    /// The face for a file path in a heading. macOS keeps Menlo there.
    pub fn path() -> &'static str {
        if cfg!(target_os = "macos") {
            "Menlo"
        } else {
            monospace()
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_first_installed_face_wins() {
            let installed =
                |names: &[&str]| names.iter().map(|name| (*name).into()).collect::<Vec<_>>();
            let faces = installed(&["Cantarell", "Ubuntu Mono", "Liberation Mono", "Ubuntu"]);
            let first = |wanted: &[&'static str]| super::first_installed(wanted, &faces);
            assert_eq!(first(&super::LINUX), Some("Liberation Mono"));
            assert_eq!(first(&super::LINUX_SANS), Some("Ubuntu"));
            assert_eq!(super::first_installed(&super::LINUX_SANS, &[]), None);
        }
    }
}
