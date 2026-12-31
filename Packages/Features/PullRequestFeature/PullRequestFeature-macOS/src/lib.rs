#![cfg(target_os = "macos")]

use gh_platform_macos::viewer as native;
use gpui::{Bounds, Pixels};
use pull_request_feature_ui::host::{NativeHost, TextServices};

#[cfg(feature = "render-fixture")]
pub use native::{
    fixture_accessibility, fixture_arm_footer_menu, fixture_click, fixture_close, fixture_copy,
    fixture_drag, fixture_footer, fixture_press_link, fixture_report, fixture_review,
    fixture_space,
};
pub use native::{focus_native, install, retire};

pub fn host(relative_time: fn(f64) -> String) -> NativeHost {
    NativeHost {
        drawn: false,
        writes: pull_request_feature_ui::host::Writes::ALL,
        supports_toolbar_glass: native::supports_toolbar_glass,
        layout_toolbar_glass: |id, leading, bounds, variant| {
            native::layout_toolbar_glass(id, leading, bounds.map(rectangle), variant)
        },
        draw_toolbar_outline: native::draw_toolbar_outline,
        review_sheet: |id, value| native::review_sheet(id, &value.to_string()),
        ask_delete: native::ask_delete,
        layout_file_footer: |id, bounds, value| {
            native::layout_file_footer(id, rectangle(bounds), &value.to_string());
        },
        focus_footer: native::focus_footer,
        focus_native: native::focus_native,
        hide_file_footer: native::hide_file_footer,
        digest: native::digest,
        relative_time,
        thread_title: native::thread_title,
        announce: native::announce,
        load_avatar: native::load_avatar,
        // The composition sets this: the drawn views ask it.
        load_image: |_, _| {},
        copy_rich: Some(gh_platform_macos::copy_rich),
        text_services: Some(TextServices {
            look_up: native::look_up,
            share: native::share,
            speak: native::speak,
            stop_speaking: native::stop_speaking,
            speaking: native::speaking,
        }),
        frame: |content, _, _| content,
        // The composition knows the window.
        tab_bar_height: |_| 0.,
        comment_html: native::comment_html,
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
