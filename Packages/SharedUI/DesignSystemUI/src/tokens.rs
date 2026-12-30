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
    use gpui::App;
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

    fn first_installed(installed: &[String]) -> &'static str {
        LINUX
            .into_iter()
            .find(|face| installed.iter().any(|name| name == face))
            .unwrap_or(LINUX[0])
    }

    /// Chooses the Linux face from the installed fonts. Call it once at startup.
    pub fn choose(cx: &App) {
        if cfg!(target_os = "linux") {
            CHOSEN.get_or_init(|| first_installed(&cx.text_system().all_font_names()));
        }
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
            let faces = installed(&["Cantarell", "Ubuntu Mono", "Liberation Mono"]);
            assert_eq!(super::first_installed(&faces), "Liberation Mono");
            assert_eq!(super::first_installed(&[]), "DejaVu Sans Mono");
        }
    }
}
