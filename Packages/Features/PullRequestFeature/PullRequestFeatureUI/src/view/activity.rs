//! The activity filter at the top of the conversation sidebar.
use super::*;
use crate::activity::ActivityFilter;
use gh_design_system::{icon, label, row_control, row_highlight, toggled, typography};

impl Viewer {
    pub(super) fn activity_section(&self, p: Palette) -> Div {
        let id = self.id;
        let current = self.state.activity_filter;
        let rows = ActivityFilter::ALL.into_iter().filter_map(|filter| {
            let count = self.state.activity_count(filter);
            let partial = self.state.activity_is_partial(filter);
            // GitHub reports these events only for pull requests that have them.
            if filter == ActivityFilter::BranchChanges && count == 0 {
                return None;
            }
            let selected = current == Some(filter);
            let total = format!("{count}{}", if partial { "+" } else { "" });
            let row = |content: Div| {
                content
                    .child(icon(
                        filter.symbol(),
                        if selected { p.accent } else { p.secondary },
                    ))
                    .child(label(filter.title(), typography::BODY, p.foreground).flex_1())
                    .child(label(total.clone(), typography::METADATA, p.secondary))
            };
            // An empty filter would leave an empty timeline.
            if count == 0 && !selected {
                return Some(
                    row(gh_design_system::row().h(px(28.)).px_2())
                        .opacity(0.6)
                        .into_any_element(),
                );
            }
            let control = row_control(
                ("viewer-activity-filter", filter as usize),
                format!("{}, {total}", filter.title()),
                p,
                move |cx| {
                    update(id, cx, |view| {
                        view.state
                            .set_activity_filter((!selected).then_some(filter));
                    })
                },
            )
            .gap_2()
            .when(selected, |row| {
                row.child(row_highlight("row-control", true, p))
            });
            let content = row(gh_design_system::row().flex_1().min_w_0());
            Some(
                toggled(control, selected, Role::Button)
                    .child(content)
                    .into_any_element(),
            )
        });
        let mut list = gh_design_system::column().gap(px(2.)).children(rows);
        if current.is_some() {
            list = list.child(clear_filter("viewer-activity-all", id, p));
        }
        section("Activity", None, p)
            .child(label(
                "Since this pull request was created",
                typography::CAPTION,
                p.secondary,
            ))
            .child(list)
    }
}

/// Shows the whole timeline again.
pub(super) fn clear_filter(name: &'static str, id: u64, p: Palette) -> Stateful<Div> {
    gh_design_system::control(name, "View all activity", p, move |cx| {
        update(id, cx, |view| view.state.set_activity_filter(None))
    })
}

/// A flat sidebar section. `edit` holds the gear for viewers who can change it.
pub(super) fn section(title: &'static str, edit: Option<gpui::AnyElement>, p: Palette) -> Div {
    gh_design_system::column()
        .gap_1()
        .pb_3()
        .border_b_1()
        .border_color(p.border)
        .child(
            gh_design_system::row()
                .min_h(px(28.))
                .gap_2()
                .child(
                    label(title, typography::TOOLBAR_TITLE, p.foreground)
                        .flex_1()
                        .font_weight(gpui::FontWeight::SEMIBOLD),
                )
                .children(edit),
        )
}
