#![cfg(target_os = "macos")]

use gh_platform_macos::viewer as native;
use gpui::{Bounds, Pixels};
use pull_request_feature_ui::host::{NativeHost, TextServices};

pub use native::{digest, focus_native, install, retire};
#[cfg(feature = "render-fixture")]
pub use native::{
    fixture_accessibility, fixture_arm_footer_menu, fixture_click, fixture_close, fixture_copy,
    fixture_drag, fixture_footer, fixture_press_link, fixture_report, fixture_review,
    fixture_space,
};

pub fn host(relative_time: fn(f64) -> String) -> NativeHost {
    NativeHost {
        drawn: false,
        // Read once, when the app starts.
        pages: !native::web_conversation(),
        writes: pull_request_feature_ui::host::Writes::ALL,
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
        ask_delete: native::ask_delete,
        layout_file_footer: |id, bounds, value| {
            native::layout_file_footer(id, rectangle(bounds), &value.to_string());
        },
        focus: native::focus,
        focus_footer: native::focus_footer,
        focus_native: native::focus_native,
        hide_file_footer: native::hide_file_footer,
        digest: native::digest,
        relative_time,
        thread_title: native::thread_title,
        announce: native::announce,
        load_avatar: native::load_avatar,
        // The composition sets this: the drawn views ask it, and the web page does not.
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
        cards: |id, generation, value| native::cards(id, generation, &value.to_string()),
        card,
        draw_card,
        drop_card: native::drop_card,
    }
}

fn card(
    (viewer, id, file_level): (u64, &str, bool),
    width: f32,
    slot: &mut Option<gpui::NativeView>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> Option<f32> {
    let (view, height) = native::card(viewer, id, file_level, width.into())?;
    if slot.is_none() {
        // SAFETY: The view is live, no other view contains it, and the Swift side leaves its
        // frame and its superview to GPUI.
        *slot = unsafe { gpui::NativeView::new(view, window, cx) }.ok();
    }
    slot.is_some().then_some(height as f32)
}

fn draw_card(
    viewer: u64,
    id: &str,
    size: [f32; 2],
    scale: f32,
) -> Option<std::sync::Arc<gpui::RenderImage>> {
    let pixels = size.map(|side| (side * scale).round() as u32);
    let data = native::draw_card(viewer, id, size.map(f64::from), pixels)?;
    let image = image::RgbaImage::from_raw(pixels[0], pixels[1], data)?;
    let image = gpui::RenderImage::new([image::Frame::new(image)]);
    Some(std::sync::Arc::new(image))
}

fn rectangle(bounds: Bounds<Pixels>) -> [f64; 4] {
    [
        bounds.origin.x.into(),
        bounds.origin.y.into(),
        bounds.size.width.into(),
        bounds.size.height.into(),
    ]
}
