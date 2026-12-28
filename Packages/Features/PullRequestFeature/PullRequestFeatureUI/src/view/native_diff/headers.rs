use super::{HEADER, INSET, NativeDiff, viewed::viewed_button};
use crate::commands::update;
use gh_design_system::{Palette, Press, icon, label, row, tooltip, typography};
use gpui::{
    AccessibleAction, App, Div, ElementId, FontWeight, Role, SharedString, Stateful, Window, div,
    prelude::*, px, rgb,
};

/// A button without a hover fill, as in the web view. A disabled button keeps the focus.
pub(super) fn header_button(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    enabled: bool,
    action: impl Fn(&mut App) + Clone + 'static,
) -> Stateful<Div> {
    let run = move |cx: &mut App| {
        if enabled {
            cx.defer(action.clone());
        }
    };
    let (keyboard, accessibility) = (run.clone(), run.clone());
    row()
        .id(id)
        .focusable()
        .tab_stop(true)
        .aria_label(name)
        .aria_keyshortcuts("Space Enter")
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            run(cx);
        })
        .on_action(move |_: &Press, _, cx| {
            cx.stop_propagation();
            keyboard(cx);
        })
        .on_a11y_action(AccessibleAction::Click, move |_, _, cx| accessibility(cx))
}

impl NativeDiff {
    /// The headers of the visible files. The header of the first one stays at the top.
    pub(super) fn headers(&self, window: &Window, p: Palette) -> Vec<gpui::AnyElement> {
        // The window is never smaller than this view, so no layout pass is necessary.
        let end = self.scroll + f64::from(window.viewport_size().height);
        let Some(first) = self.file_at(self.scroll) else {
            return Vec::new();
        };
        let visible = self.files.iter().enumerate().skip(first);
        visible
            .take_while(|(index, _)| self.tops[*index] < end)
            .map(|(index, _)| self.header(index, p).into_any_element())
            .collect()
    }

    fn header(&self, index: usize, p: Palette) -> impl IntoElement + use<> {
        let file = &self.files[index];
        let dark = self.theme.dark;
        let top = self.tops[index] - self.scroll;
        let last = top + file.height();
        let pick = |light: u32, night: u32| rgb(if dark { night } else { light });
        let text = pick(0x000000, 0xffffff);
        let counts = |text: String, count: u32, color| {
            let color = if count == 0 { p.secondary } else { color };
            label(text, typography::CAPTION, color).font_weight(FontWeight::MEDIUM)
        };
        let (viewer, path) = (self.viewer, file.path.clone());
        let chevron = if file.collapsed {
            "chevron.right"
        } else {
            "chevron.down"
        };
        let toggle = header_button(
            ("native-diff-file", index),
            file.path.clone(),
            true,
            move |cx| update(viewer, cx, |view| view.state.toggle_file(&path)),
        )
        .role(Role::DisclosureTriangle)
        .aria_expanded(!file.collapsed)
        .aria_value(format!(
            "{} additions, {} deletions",
            file.additions, file.deletions
        ))
        .flex_1()
        .min_w_0()
        .h(px(38.))
        .px(px(7.))
        .gap(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.accent.opacity(0.))
        .focus_visible(move |style| style.border_color(p.accent))
        .child(icon(chevron, text.opacity(0.85)).points(13))
        .child(
            label(file.path.clone(), typography::METADATA, text.opacity(0.85))
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_middle(),
        );
        row()
            .absolute()
            .left(INSET)
            .right(INSET)
            .top(px(top.max(0.).min(last.max(top)) as f32))
            .h(px(HEADER as f32))
            .gap_0()
            .bg(p.content)
            // Clicks between the controls do not reach the code below a header at the top.
            .occlude()
            .when(top < 0., |header| {
                header.border_b_1().border_color(pick(0xdcdbe1, 0x53525a))
            })
            .child(tooltip(toggle, file.path.clone(), p))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(6.))
                    .pl(px(6.))
                    .pr(px(10.))
                    .pb(px(2.))
                    .child(counts(
                        format!("+{}", file.additions),
                        file.additions,
                        pick(0x34c759, 0x30d158),
                    ))
                    .child(counts(
                        format!("−{}", file.deletions),
                        file.deletions,
                        pick(0xff383c, 0xff4245),
                    )),
            )
            .child(viewed_button(
                self.viewer,
                index,
                file,
                self.allows_viewed,
                dark,
                p,
            ))
    }
}
