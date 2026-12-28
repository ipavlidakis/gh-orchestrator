//! The activity filter at the top of the conversation sidebar.
use super::*;
use crate::activity::ActivityFilter;
use gh_design_system::{icon, label, row_control, row_highlight, toggled, typography};

const VIEW_ALL: &str = "View all activity";

impl Viewer {
    pub(super) fn activity_section(&self, p: Palette) -> Div {
        let id = self.id;
        let current = self.state.activity_filter;
        let rows = ActivityFilter::ALL.into_iter().filter_map(|filter| {
            let count = self.state.activity_count(filter);
            // GitHub reports these events only for pull requests that have them.
            if filter == ActivityFilter::BranchChanges && count == 0 {
                return None;
            }
            let selected = current == Some(filter);
            let total = count.to_string();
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
                    row(gh_design_system::row().h(px(28.)).px(ROW_INSET))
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
        let mut list = row_list().gap(px(2.)).children(rows);
        if current.is_some() {
            let all = row_control("viewer-activity-all", VIEW_ALL, p, move |cx| {
                show_all(id, cx);
            });
            list = list.child(
                all.gap_2()
                    .child(icon("list.bullet", p.secondary))
                    .child(label(VIEW_ALL, typography::BODY, p.foreground)),
            );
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
    gh_design_system::control(name, VIEW_ALL, p, move |cx| show_all(id, cx))
}

fn show_all(id: u64, cx: &mut App) {
    update(id, cx, |view| view.state.set_activity_filter(None));
}

/// The space between the edge of a row's highlight and its content.
pub(super) const ROW_INSET: gpui::Pixels = px(9.);

/// Rows whose content lines up with the section title. Their highlight reaches past it.
pub(super) fn row_list() -> Div {
    gh_design_system::column().gap_1().mx(-ROW_INSET)
}

/// A flat sidebar section. `edit` holds the gear for viewers who can change it.
pub(super) fn section(
    title: impl Into<gpui::SharedString>,
    edit: Option<gpui::AnyElement>,
    p: Palette,
) -> Div {
    gh_design_system::column()
        .gap_1()
        .pb_3()
        .border_b_1()
        // The border colour disappears on the translucent sidebar in dark mode.
        .border_color(p.foreground.opacity(0.14))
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
