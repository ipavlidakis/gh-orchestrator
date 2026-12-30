//! The searchable picker behind every sidebar gear.
use super::*;
use crate::picker::{Choice, Mark};
use crate::review::{Field, Phase};
use gh_design_system::{
    ButtonStyle, IconButtonKind, TextFieldHandle, TextFieldKind, TextFieldModel, button, icon,
    icon_button_with_kind, label, spinner, toggled, typography,
};
use gpui::{AnyElement, anchored, deferred};
use std::time::Duration;

gpui::actions!(
    viewer_picker,
    [
        PickerUp,
        PickerDown,
        PickerToggle,
        PickerApply,
        PickerCancel
    ]
);

/// The key context of the whole picker.
pub const PICKER: &str = "ViewerPicker";
/// The key context of the search field and its results.
pub const PICKER_RESULTS: &str = "ViewerPickerResults";

const SEARCH_DELAY: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct PickerView {
    field: Option<Box<dyn TextFieldHandle>>,
    /// Takes the focus again when the picker closes.
    opener: Option<FocusHandle>,
    scroll: ScrollHandle,
    searches: u64,
}

impl Viewer {
    /// The gear, or nothing for viewers who cannot change the field.
    pub(super) fn edit_control(
        &self,
        field: Field,
        item: Option<&str>,
        p: Palette,
    ) -> Option<AnyElement> {
        if !self.host.writes.metadata || !self.state.can_edit(field) {
            return None;
        }
        let id = self.id;
        let idle = self.state.writes.phase().is_none();
        let target = item.map(str::to_owned);
        let gear = icon_button_with_kind(
            gpui::SharedString::from(format!(
                "viewer-edit:{}:{}",
                field.title(),
                item.unwrap_or_default()
            )),
            format!("Edit {}", field.title().to_lowercase()),
            "gearshape",
            IconButtonKind::Menu,
            true,
            p,
            move |window, cx| {
                if idle {
                    let opener = window.focused(cx);
                    let item = target.clone();
                    cx.defer(move |cx| open(id, field, item, opener, cx));
                }
            },
        );
        Some(
            gh_design_system::row()
                .gap_1()
                // The gear itself, not its hit area, ends at the section's edge.
                .mr(-super::activity::ROW_INSET)
                .children(self.edit_progress(field, item, p))
                .child(div().when(!idle, |gear| gear.opacity(0.45)).child(gear))
                .into_any_element(),
        )
    }

    /// A spinner while GitHub has the change to this field or project item.
    pub(super) fn edit_progress(
        &self,
        field: Field,
        item: Option<&str>,
        p: Palette,
    ) -> Option<AnyElement> {
        let phase = self.state.edit_phase(field, item)?;
        (phase != Phase::Uncertain).then(|| {
            spinner(
                "viewer-edit-progress",
                format!("Saving {}", field.title().to_lowercase()),
                p,
            )
            .into_any_element()
        })
    }

    pub(super) fn picker_popover(
        &self,
        field: Field,
        item: Option<&str>,
        p: Palette,
    ) -> Option<AnyElement> {
        let picker = self.state.picker.as_ref().filter(|picker| {
            picker.open && picker.field == field && picker.item.as_deref() == item
        })?;
        let search = self.picker.field.as_ref()?;
        let id = self.id;
        let reads = self.state.choice_reads();
        let loading = reads.iter().any(|read| self.state.loading(read));
        let error = reads.iter().find_map(|read| self.state.errors.get(read));
        // Without this scope the picker offers people only.
        let teams = self
            .state
            .errors
            .get(&Resource::ReviewRequests)
            .filter(|_| field == Field::Reviewers);
        let blocked = self.state.needs_team_access();
        let rows = picker.rows();
        let status = if let Some(error) = teams.filter(|_| blocked) {
            Some((error.clone(), p.danger))
        } else if let Some(error) = error {
            Some((error.clone(), p.danger))
        } else if loading && rows.is_empty() {
            Some(("Searching…".into(), p.secondary))
        } else if rows.is_empty() {
            Some(("No matches".into(), p.secondary))
        } else if picker.is_full() {
            Some(("GitHub allows ten assignees.".into(), p.secondary))
        } else {
            teams.map(|error| (error.clone(), p.secondary))
        };
        let single = picker.is_single();
        let list = gh_design_system::column()
            .id("viewer-picker-results")
            .role(Role::Group)
            .aria_label(format!("{} results", field.title()))
            .gap_0()
            .max_h(px(236.))
            .overflow_y_scroll()
            .track_scroll(&self.picker.scroll)
            .children(rows.iter().enumerate().map(|(index, choice)| {
                self.choice_row(
                    index,
                    choice,
                    picker.is_selected(&choice.id),
                    index == picker.highlighted(),
                    single,
                    p,
                )
            }));
        let retry = blocked || error.is_some();
        let more = picker.has_more() || retry;
        let changed = picker.difference() != Default::default();
        let results = gh_design_system::column()
            .key_context(PICKER_RESULTS)
            .gap_2()
            .on_action(move |_: &PickerUp, _, cx| highlight(id, true, cx))
            .on_action(move |_: &PickerDown, _, cx| highlight(id, false, cx))
            .on_action(move |_: &PickerToggle, _, cx| toggle(id, None, cx))
            .child(div().h(px(24.)).child(search.view()))
            .child(list)
            .children(status.map(|(text, tint)| {
                let live = if tint == p.danger {
                    gh_design_system::live_alert
                } else {
                    gh_design_system::live_status
                };
                let line = label(text.clone(), typography::METADATA, tint).px_1();
                live("viewer-picker-status", text, line)
            }));
        let footer = gh_design_system::row()
            .gap_2()
            .justify_end()
            .when(more && !loading, |row| {
                row.child(button(
                    "viewer-picker-more",
                    if retry { "Try again" } else { "Load more" },
                    ButtonStyle::Small,
                    true,
                    p,
                    move |_, cx| {
                        cx.defer(move |cx| update(id, cx, |view| view.state.load_choices()))
                    },
                ))
                .child(div().flex_1())
            })
            .child(button(
                "viewer-picker-cancel",
                "Cancel",
                ButtonStyle::Small,
                true,
                p,
                move |_, cx| cx.defer(move |cx| cancel(id, cx)),
            ))
            .child(button(
                "viewer-picker-apply",
                "Apply",
                ButtonStyle::Small,
                changed && !blocked,
                p,
                move |_, cx| cx.defer(move |cx| apply(id, cx)),
            ));
        let popover = gh_design_system::column()
            .id("viewer-picker")
            .key_context(PICKER)
            .role(Role::Dialog)
            .aria_label(format!("Edit {}", field.title().to_lowercase()))
            .occlude()
            .w(px(296.))
            .p_2()
            .gap_2()
            .rounded(px(10.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .shadow_lg()
            .on_action(move |_: &PickerCancel, _, cx| cx.defer(move |cx| cancel(id, cx)))
            .on_action(move |_: &PickerApply, _, cx| cx.defer(move |cx| apply(id, cx)))
            .on_mouse_down_out(move |_, _, cx| {
                // The press only closes the picker. It must not reach the gear and open it again.
                cx.stop_propagation();
                cx.defer(move |cx| cancel(id, cx));
            })
            .child(results)
            .child(footer);
        Some(
            // The empty box holds the place below the section title.
            div()
                .child(deferred(
                    anchored().snap_to_window_with_margin(px(8.)).child(popover),
                ))
                .into_any_element(),
        )
    }

    fn choice_row(
        &self,
        index: usize,
        choice: &Choice,
        selected: bool,
        highlighted: bool,
        single: bool,
        p: Palette,
    ) -> Stateful<Div> {
        let id = self.id;
        let name = match &choice.detail {
            Some(detail) => format!("{}, {detail}", choice.title),
            None => choice.title.clone(),
        };
        let row = gh_design_system::row()
            .id(gpui::SharedString::from(format!(
                "viewer-choice:{}",
                choice.id
            )))
            .aria_label(if choice.locked {
                format!("{name}. You cannot change this here")
            } else {
                name
            })
            .h(px(30.))
            .px_2()
            .gap_2()
            .rounded(px(6.))
            .when(highlighted, |row| row.bg(p.accent.opacity(0.13)))
            .when(choice.locked, |row| row.opacity(0.6))
            .when(!choice.locked, |row| {
                row.cursor_pointer()
                    .hover(|style| style.bg(p.accent.opacity(0.08)))
            })
            // The search field keeps the focus.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, _, cx| toggle(id, Some(index), cx))
            .on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                toggle(id, Some(index), cx);
            })
            .child(
                div()
                    .size(px(16.))
                    .flex_none()
                    .when(selected, |mark| mark.child(icon("checkmark", p.accent))),
            )
            .children(match &choice.mark {
                Mark::None => None,
                Mark::Color(color) => Some(super::metadata::dot(*color)),
                Mark::Team(None) => Some(super::reviewers::team_face(p)),
                Mark::Person(avatar) | Mark::Team(avatar) => {
                    Some(self.avatar(&choice.title, avatar.as_ref(), 20., p))
                }
            })
            .child(
                label(choice.title.clone(), typography::BODY, p.foreground)
                    .max_w(px(200.))
                    .flex_none()
                    .truncate(),
            )
            .children(choice.detail.as_ref().map(|detail| {
                label(detail.clone(), typography::METADATA, p.secondary)
                    .flex_1()
                    .min_w_0()
                    .truncate()
            }));
        let role = if single {
            Role::RadioButton
        } else {
            Role::CheckBox
        };
        toggled(row, selected, role)
    }

    fn show_picker(
        &mut self,
        field: Field,
        item: Option<&str>,
        opener: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.state.open_picker(field, item) {
            return;
        }
        let Some(picker) = &self.state.picker else {
            return;
        };
        let model = TextFieldModel {
            kind: TextFieldKind::Search,
            label: format!("Search {}", field.title().to_lowercase()),
            placeholder: match field {
                Field::Reviewers if self.state.reads_teams() => "Search people and teams",
                Field::Reviewers | Field::Assignees => "Search people",
                Field::Labels => "Search labels",
                Field::Projects => "Search projects",
                Field::Milestone => "Search milestones",
                Field::Title | Field::Status => "Search",
            }
            .into(),
            value: picker.query().to_owned(),
        };
        let id = self.id;
        let edited = Box::new(move |query: String, cx: &mut App| search(id, query, cx));
        let mount = commands(cx).mount_text_field;
        let Some(search) = mount(&model, edited, window, cx) else {
            self.state.close_picker();
            return;
        };
        if let Some(view) = search.native_view() {
            view.reserve_action::<PickerUp>();
            view.reserve_action::<PickerDown>();
            view.reserve_action::<PickerToggle>();
            view.reserve_action::<PickerApply>();
            view.reserve_action::<PickerCancel>();
        }
        let focus = search.focus_handle();
        self.picker.scroll = ScrollHandle::new();
        self.picker.opener = opener;
        self.picker.field = Some(search);
        // The field joins the window with the next frame.
        let focus_native = self.host.focus_native;
        window.on_next_frame(move |window, cx| {
            // GPUI does not take the keyboard from the web page by itself.
            focus_native(window);
            window.focus(&focus, cx);
        });
    }

    /// Fills the area around the rounded field with the picker's own colour.
    pub(super) fn tint_picker(&self, p: Palette) {
        if let Some(field) = &self.picker.field {
            field.set_background(p.card);
        }
    }

    /// Closes the native field after a section change closed its picker.
    pub(super) fn follow_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.state.picker.as_ref().is_some_and(|picker| picker.open);
        if self.picker.field.is_none() || open {
            return;
        }
        cx.defer_in(window, |view, window, cx| {
            // The gear that opened the picker is no longer drawn in another section.
            if view.state.section != Section::Conversation {
                view.picker.opener = None;
            }
            let returns = view.picker.opener.is_some();
            view.hide_picker(window, cx);
            if !returns {
                view.focus(window, cx);
            }
            cx.notify();
        });
    }

    fn hide_picker(&mut self, window: &mut Window, cx: &mut App) {
        // A pending search must not reach the next picker.
        self.picker.searches += 1;
        self.picker.field = None;
        (self.host.focus_native)(window);
        if let Some(opener) = self.picker.opener.take() {
            window.focus(&opener, cx);
        }
    }
}

fn open(id: u64, field: Field, item: Option<String>, opener: Option<FocusHandle>, cx: &mut App) {
    with_window(id, cx, |view, window, cx| {
        view.show_picker(field, item.as_deref(), opener, window, cx);
    });
}

fn cancel(id: u64, cx: &mut App) {
    with_window(id, cx, |view, window, cx| {
        view.state.close_picker();
        view.hide_picker(window, cx);
    });
}

fn apply(id: u64, cx: &mut App) {
    let submit = commands(cx).submit_picker.clone();
    submit(id, cx);
    with_window(id, cx, |view, window, cx| {
        if view.state.picker.as_ref().is_none_or(|picker| !picker.open) {
            view.hide_picker(window, cx);
        }
    });
}

fn highlight(id: u64, backwards: bool, cx: &mut App) {
    cx.defer(move |cx| {
        update(id, cx, |view| {
            if let Some(picker) = &mut view.state.picker {
                picker.highlight_next(backwards);
                view.picker.scroll.scroll_to_item(picker.highlighted());
            }
        });
    });
}

/// Changes one choice. Without an index it changes the highlighted choice.
fn toggle(id: u64, index: Option<usize>, cx: &mut App) {
    cx.defer(move |cx| {
        update(id, cx, |view| {
            if let Some(picker) = &mut view.state.picker {
                picker.toggle(index.unwrap_or(picker.highlighted()));
            }
        });
    });
}

fn search(id: u64, query: String, cx: &mut App) {
    let mut current = 0;
    update(id, cx, |view| {
        view.picker.searches += 1;
        current = view.picker.searches;
    });
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SEARCH_DELAY).await;
        cx.update(|cx| {
            update(id, cx, |view| {
                if view.picker.searches == current {
                    view.state.search_picker(query);
                }
            });
        });
    })
    .detach();
}

fn with_window(id: u64, cx: &mut App, action: impl FnOnce(&mut Viewer, &mut Window, &mut App)) {
    if let Some(handle) = crate::commands::handle(id, cx) {
        handle
            .update(cx, |view, window, cx| {
                action(view, window, cx);
                cx.notify();
            })
            .ok();
        let drive = commands(cx).drive.clone();
        drive(id, cx);
    }
}

#[cfg(test)]
mod tests;
