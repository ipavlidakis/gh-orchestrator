use gpui::{App, Context, Div, FocusHandle, Stateful, Window, prelude::*};

gpui::actions!(gh_frontend, [Tab, BackTab, Press]);
gpui::actions!(gh_native_edit, [Cut, Copy, Paste, SelectAll]);

pub fn root<T: 'static>(body: Div, focus: &FocusHandle, cx: &Context<T>) -> Stateful<Div> {
    body.id("root")
        .track_focus(focus)
        .font_family(crate::family::sans())
        .child(crate::menu_layer())
        .on_action(cx.listener(|_, _: &Tab, window, cx| window.focus_next(cx)))
        .on_action(cx.listener(|_, _: &BackTab, window, cx| window.focus_prev(cx)))
}

pub fn focus_first(focus: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(focus, cx);
    window.on_next_frame(|window, cx| window.focus_next(cx));
}
