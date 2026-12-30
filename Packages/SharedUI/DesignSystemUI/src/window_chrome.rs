use crate::{Palette, spacing, typography};
use gpui::{
    Div, FontWeight, MouseButton, Role, SharedString, Stateful, TitlebarOptions,
    WindowBackgroundAppearance, WindowOptions, div, point, prelude::*, px,
};

/// Shared placement for a full-size utility window with native traffic lights.
pub struct WindowChrome;

impl WindowChrome {
    const HEIGHT: f32 = 52.;
    // GPUI takes the top inset of the 14 pt AppKit buttons.
    const TRAFFIC_LIGHT_TOP: f32 = (Self::HEIGHT - 14.) / 2.;
    const TRAFFIC_LIGHT_LANE: f32 = 80.;

    pub fn configure(options: &mut WindowOptions, title: &str) {
        options.titlebar = Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(
                px(spacing::TOOLBAR_INSET),
                px(Self::TRAFFIC_LIGHT_TOP),
            )),
        });
        options.app_owns_titlebar_drag = true;
        options.window_background = WindowBackgroundAppearance::Blurred;
    }

    /// The title row can be split across a sidebar and its adjacent content.
    /// Interactive children should occlude the row to receive clicks without dragging.
    pub fn row() -> Div {
        div()
            .flex()
            .items_center()
            .h(px(Self::HEIGHT))
            .flex_none()
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
    }

    /// Leave space for AppKit's native buttons.
    pub fn traffic_light_lane() -> Div {
        div().w(px(Self::TRAFFIC_LIGHT_LANE)).flex_none()
    }

    pub fn title(text: impl Into<SharedString>, palette: Palette) -> Div {
        div()
            .flex()
            .items_center()
            .min_w_0()
            .text_size(px(typography::TOOLBAR_TITLE))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(palette.foreground)
            .child(div().truncate().child(text.into()))
    }
}

/// A tinted region over GPUI's window material, with an opaque accessible fallback.
pub struct Sidebar;

impl Sidebar {
    pub fn surface(palette: Palette, width: f32) -> Div {
        div()
            .flex()
            .flex_col()
            .w(px(width))
            .flex_none()
            .bg(palette.sidebar)
    }
}

/// The pull request title row hosts the existing controls and native window buttons.
pub struct Toolbar;

impl Toolbar {
    /// `window_buttons` leaves their space, on a system that draws them in the row.
    pub fn row(palette: Palette, window_buttons: bool) -> Stateful<Div> {
        WindowChrome::row()
            .id("pull-request-toolbar")
            .role(Role::Toolbar)
            .aria_label("Pull request toolbar")
            .gap(px(spacing::CONTROL_GAP))
            .pr(px(spacing::TOOLBAR_INSET))
            .border_b_1()
            .border_color(palette.separator)
            .bg(palette.toolbar)
            .map(|row| match window_buttons {
                true => row.child(WindowChrome::traffic_light_lane()),
                false => row.pl(px(spacing::TOOLBAR_INSET)),
            })
    }
}
