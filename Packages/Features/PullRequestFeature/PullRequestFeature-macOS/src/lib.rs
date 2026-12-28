#![cfg(target_os = "macos")]

use gh_platform_macos::viewer as native;
use gpui::{Bounds, Pixels};
use pull_request_feature_ui::host::NativeHost;

pub use native::{digest, focus_native, install, retire};
#[cfg(feature = "render-fixture")]
pub use native::{
    fixture_arm_footer_menu, fixture_click, fixture_close, fixture_footer, fixture_report,
    fixture_review, fixture_scroll_end, fixture_space,
};

pub const fn host(relative_time: fn(f64) -> String) -> NativeHost {
    NativeHost {
        supports_toolbar_glass: native::supports_toolbar_glass,
        layout_toolbar_glass: |id, leading, bounds, variant| {
            native::layout_toolbar_glass(id, leading, bounds.map(rectangle), variant)
        },
        draw_toolbar_outline: native::draw_toolbar_outline,
        layout: |window, id, section, bounds| {
            native::layout(window, id, section, rectangle(bounds))
        },
        document: |window, id, section, generation, value| {
            native::document(window, id, section, generation, &value.to_string());
        },
        review_sheet: |id, value| native::review_sheet(id, &value.to_string()),
        layout_file_footer: |id, bounds, value| {
            native::layout_file_footer(id, rectangle(bounds), &value.to_string());
        },
        focus: native::focus,
        focus_footer: native::focus_footer,
        focus_native: native::focus_native,
        hide_file_footer: native::hide_file_footer,
        retire_file_document: native::retire_file_document,
        digest: native::digest,
        relative_time,
        thread_title: native::thread_title,
        announce: native::announce,
        load_avatar: native::load_avatar,
    }
}

fn rectangle(bounds: Bounds<Pixels>) -> [f64; 4] {
    [
        bounds.origin.x.into(),
        bounds.origin.y.into(),
        bounds.size.width.into(),
        bounds.size.height.into(),
    ]
}
