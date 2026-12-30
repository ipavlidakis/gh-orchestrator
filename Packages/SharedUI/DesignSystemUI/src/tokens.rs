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
/// one with a proportional face, so each system names a face that it ships.
pub mod family {
    // ponytail: most Linux desktops have DejaVu, but not all. The Linux package
    // must depend on it.
    pub const MONOSPACE: &str = if cfg!(target_os = "macos") {
        ".AppleSystemUIFontMonospaced"
    } else if cfg!(target_os = "windows") {
        "Consolas"
    } else {
        "DejaVu Sans Mono"
    };

    /// The face for a file path in a heading. macOS keeps Menlo there.
    pub const PATH: &str = if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        MONOSPACE
    };
}
