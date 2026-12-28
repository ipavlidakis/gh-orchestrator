use super::{HEADER, INSET, NativeDiff};
use crate::commands::{commands, update};
use gh_design_system::{Palette, icon, label, row, typography};
use gpui::{FontWeight, Role, Toggled, Window, div, prelude::*, px};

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
            .map(|(index, file)| {
                let top = self.tops[index] - self.scroll;
                let last = top + file.height();
                let pinned = top < 0.;
                let counts = |text: String, count: u32, color| {
                    let color = if count == 0 { p.secondary } else { color };
                    label(text, typography::CAPTION, color).font_weight(FontWeight::MEDIUM)
                };
                let (viewer, path) = (self.viewer, file.path.clone());
                let toggle = gh_design_system::row_control(
                    ("native-diff-file", index),
                    file.path.clone(),
                    p,
                    move |cx| {
                        update(viewer, cx, |view| view.state.toggle_file(&path));
                    },
                )
                .role(Role::DisclosureTriangle)
                .aria_expanded(!file.collapsed)
                .aria_value(format!(
                    "{} additions, {} deletions",
                    file.additions, file.deletions
                ))
                .flex_1()
                .min_w_0()
                .h_full()
                .px(px(8.))
                .gap(px(4.))
                .child(
                    icon(
                        if file.collapsed {
                            "chevron.right"
                        } else {
                            "chevron.down"
                        },
                        p.foreground,
                    )
                    .points(12),
                )
                .child(
                    label(file.path.clone(), typography::METADATA, p.foreground)
                        .min_w_0()
                        .truncate(),
                );
                let check = div()
                    .size(px(14.))
                    .rounded(px(3.))
                    .border_color(p.secondary)
                    .when(!file.viewed, |check| check.border(px(1.5)))
                    .when(file.viewed, |check| {
                        check
                            .bg(p.accent)
                            .child(icon("checkmark", p.content).points(12))
                    });
                let path = file.path.clone();
                let enabled = self.allows_viewed && !file.pending;
                let viewed = gh_design_system::row_control(
                    ("native-diff-viewed", index),
                    format!("Viewed, {}", file.path),
                    p,
                    move |cx| {
                        if enabled {
                            let set_viewed = commands(cx).set_viewed.clone();
                            set_viewed(viewer, &path, cx);
                        }
                    },
                )
                .role(Role::CheckBox)
                .aria_toggled(if file.viewed {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .when(!enabled, |control| control.opacity(0.5))
                .w(px(84.))
                .h(px(28.))
                .min_h(px(28.))
                .mx(px(4.))
                .px(px(9.))
                .gap(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .child(check)
                .child(
                    label("Viewed", typography::METADATA, p.foreground)
                        .font_weight(FontWeight::SEMIBOLD),
                );
                row()
                    .absolute()
                    .left(INSET)
                    .right(INSET)
                    .top(px(top.max(0.).min(last.max(top)) as f32))
                    .h(px(HEADER as f32))
                    .gap_0()
                    .bg(p.content)
                    .when(pinned, |header| header.border_b_1().border_color(p.border))
                    .child(toggle)
                    .child(
                        row()
                            .gap(px(6.))
                            .px(px(4.))
                            .child(counts(
                                format!("+{}", file.additions),
                                file.additions,
                                p.success,
                            ))
                            .child(counts(
                                format!("−{}", file.deletions),
                                file.deletions,
                                p.danger,
                            )),
                    )
                    .child(viewed)
                    .into_any_element()
            })
            .collect()
    }
}
