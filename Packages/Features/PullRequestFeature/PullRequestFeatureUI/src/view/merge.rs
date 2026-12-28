//! The Merge status section and its toolbar button.
use super::menus::{MenuButton, item};
use super::participants::request_change;
use super::*;
use crate::review::{LifecycleChange, MergeAction, MergeMethod, MergeRequest, Phase, Target};
use crate::state::MergeStatus;
use gh_design_system::{
    ButtonStyle, button, checkbox, column, control, icon, label, radius, row, spinner, toggled,
    typography,
};
use gpui::{FontWeight, Rgba};
use pull_request_feature_core::checks::CheckGroup;
use std::collections::BTreeSet;

/// Choices the window keeps while another section is shown.
pub(super) struct MergeView {
    scroll: ScrollHandle,
    pub(super) expanded: BTreeSet<CheckGroup>,
    method: Option<MergeMethod>,
    bypass: bool,
}

impl Default for MergeView {
    fn default() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            expanded: [CheckGroup::Failing].into(),
            method: None,
            bypass: false,
        }
    }
}

fn appearance(status: MergeStatus, p: Palette) -> (&'static str, Rgba) {
    match status {
        MergeStatus::Ready => ("checkmark.circle", p.success),
        MergeStatus::Blocked => ("exclamationmark.circle", p.warning),
        MergeStatus::Conflicts => ("exclamationmark.triangle", p.danger),
        MergeStatus::Draft => ("circle.dashed", p.secondary),
        MergeStatus::Merged => ("arrow.triangle.merge", p.accent),
        MergeStatus::Closed => ("xmark.circle", p.danger),
        MergeStatus::Unknown => ("clock", p.secondary),
    }
}

/// One block of the card: a symbol, a headline and its explanation.
fn block(
    symbol: &'static str,
    tint: Rgba,
    title: &'static str,
    details: &[String],
    p: Palette,
) -> Div {
    let badge = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(32.))
        .rounded_full()
        .bg(tint.opacity(0.14))
        .child(icon(symbol, tint).points(20));
    headline(badge, title, details, p)
}

pub(super) fn headline(
    badge: impl IntoElement,
    title: &'static str,
    details: &[String],
    p: Palette,
) -> Div {
    let text = column()
        .flex_1()
        .min_w_0()
        .gap_1()
        .min_h(px(32.))
        .justify_center()
        .child(label(title, typography::PAGE_TITLE, p.foreground).font_weight(FontWeight::SEMIBOLD))
        .children(
            details
                .iter()
                .map(|detail| label(detail.clone(), typography::TOOLBAR_TITLE, p.secondary)),
        );
    div().flex().gap_3().child(badge).child(text)
}

/// Aligns controls with the text of a block.
fn controls() -> Div {
    row().flex_wrap().pl(px(44.))
}

impl Viewer {
    pub(super) fn merge_button(&self, p: Palette, compact: bool) -> impl IntoElement {
        let id = self.id;
        let status = self.state.merge_status();
        let (symbol, tint) = appearance(status, p);
        let selected = self.state.section == Section::Merge;
        let name = format!("Merge status: {}", status.label());
        let button = control("viewer-merge-status", "", p, move |cx| {
            update(id, cx, |view| view.state.select_section(Section::Merge));
        })
        .aria_label(name.clone())
        .gap_1()
        .flex_none()
        .text_size(px(typography::TOOLBAR_TITLE))
        .when(selected, |button| button.bg(p.accent.opacity(0.13)))
        .child(icon(symbol, tint))
        .when(!compact, |button| button.child("Merge status"));
        gh_design_system::tooltip(toggled(button, selected, Role::Button), name.into(), p)
    }

    pub(super) fn merge_panel(&self, p: Palette, cx: &App) -> impl IntoElement {
        let mut blocks = Vec::new();
        let status = self.state.merge_status();
        let ended = matches!(status, MergeStatus::Merged | MergeStatus::Closed);
        if ended {
            blocks.push(self.ended_block(status, p));
        }
        blocks.push(self.checks_block(p, cx));
        if let Some(summary) = &self.state.summary
            && !ended
        {
            if status == MergeStatus::Conflicts {
                blocks.push(self.conflicts_block(&summary.base_ref_name, p));
            }
            if summary.is_draft {
                blocks.push(self.draft_block(p));
            }
            blocks.push(self.merge_block(status, p));
        }
        let mut card = column()
            .gap_0()
            .rounded(px(radius::SETTINGS_CARD))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .overflow_hidden();
        for (index, block) in blocks.into_iter().enumerate() {
            card = card.child(
                block
                    .p_4()
                    .when(index > 0, |block| block.border_t_1().border_color(p.border)),
            );
        }
        let content = column()
            .px_5()
            .py_6()
            .gap_3()
            .max_w(px(800.))
            .w_full()
            .child(label(
                "Merge status",
                typography::DISPLAY_TITLE,
                p.foreground,
            ))
            .child(card)
            .child(self.merge_footer(p));
        div()
            .id("viewer-merge-panel")
            .bg(p.content)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.merge.scroll)
            .child(div().flex().justify_center().child(content))
    }

    fn ended_block(&self, status: MergeStatus, p: Palette) -> Div {
        let (symbol, tint) = appearance(status, p);
        let title = if status == MergeStatus::Merged {
            "This pull request was merged"
        } else {
            "This pull request is closed"
        };
        column()
            .gap_3()
            .child(block(symbol, tint, title, &self.state.merge_reasons(), p))
            .children(
                self.lifecycle_button(LifecycleChange::Reopen, ButtonStyle::Regular, p)
                    .map(|button| controls().child(button)),
            )
    }

    fn conflicts_block(&self, base: &str, p: Palette) -> Div {
        let (symbol, tint) = appearance(MergeStatus::Conflicts, p);
        let url = format!(
            "{}/conflicts",
            self.state.link.canonical_url(Section::Conversation)
        );
        let detail = format!(
            "Use GitHub’s web editor or the command line to resolve conflicts with {base} before you continue."
        );
        column()
            .gap_3()
            .child(block(
                symbol,
                tint,
                "This branch has conflicts that must be resolved",
                &[detail],
                p,
            ))
            .child(controls().child(button(
                "viewer-merge-conflicts",
                "Resolve conflicts",
                ButtonStyle::Regular,
                true,
                p,
                move |_, cx| open_browser(&url, cx),
            )))
    }

    fn draft_block(&self, p: Palette) -> Div {
        let (symbol, tint) = appearance(MergeStatus::Draft, p);
        column()
            .gap_3()
            .child(block(
                symbol,
                tint,
                "This pull request is still a work in progress",
                &["Draft pull requests cannot be merged.".into()],
                p,
            ))
            .children(
                self.lifecycle_button(LifecycleChange::ReadyForReview, ButtonStyle::Regular, p)
                    .map(|button| controls().child(button)),
            )
    }

    /// The action if GitHub lets the viewer take it, with its progress.
    fn lifecycle_button(
        &self,
        change: LifecycleChange,
        style: ButtonStyle,
        p: Palette,
    ) -> Option<Div> {
        if !self.state.lifecycle_changes().contains(&change) {
            return None;
        }
        let id = self.id;
        let writes = &self.state.writes;
        let sending = writes.pending_target() == Some(Target::Lifecycle(change))
            && writes.phase() != Some(Phase::Uncertain);
        Some(
            row()
                .child(button(
                    ("viewer-merge-lifecycle", change as usize),
                    change.title(),
                    style,
                    writes.phase().is_none(),
                    p,
                    move |_, cx| cx.defer(move |cx| request_change(id, change, cx)),
                ))
                .when(sending, |row| {
                    row.child(spinner(
                        "viewer-merge-lifecycle-progress",
                        format!("{} in progress", change.title()),
                        p,
                    ))
                }),
        )
    }

    fn merge_block(&self, status: MergeStatus, p: Palette) -> Div {
        let summary = self.state.summary.as_ref();
        let mut content = column().gap_3();
        let explained = matches!(
            status,
            MergeStatus::Ready | MergeStatus::Blocked | MergeStatus::Unknown
        );
        if explained {
            let (symbol, tint) = appearance(status, p);
            let title = match status {
                MergeStatus::Ready => "This pull request can be merged",
                MergeStatus::Blocked => "Merging is blocked",
                _ => "GitHub is checking the merge status",
            };
            content = content.child(block(symbol, tint, title, &self.state.merge_reasons(), p));
        }
        let note = |text: &str| {
            controls().child(label(
                text.to_owned(),
                typography::TOOLBAR_TITLE,
                p.secondary,
            ))
        };
        if let Some(auto) = summary.and_then(|summary| summary.auto_merge_request.as_ref()) {
            let method = auto.merge_method;
            return content
                .child(note(&format!(
                    "Auto-merge is on. GitHub will use “{}” when the requirements are met.",
                    method.title()
                )))
                .children(
                    self.merge_action(MergeAction::DisableAutoMerge {}, method, p)
                        .map(|button| controls().child(button)),
                )
                .children(self.merge_progress(p));
        }
        if !self.state.can_write() {
            return content.child(note(
                "You do not have permission to merge this pull request.",
            ));
        }
        if summary.is_some_and(|summary| summary.is_merge_queue_enabled == Some(true)) {
            let url = self.state.link.canonical_url(Section::Conversation);
            return content
                .child(note(
                    "This branch uses a merge queue. Add the pull request to the queue on GitHub.",
                ))
                .child(controls().child(button(
                    "viewer-merge-queue",
                    "Open merge queue on GitHub",
                    ButtonStyle::Regular,
                    true,
                    p,
                    move |_, cx| open_browser(&url, cx),
                )));
        }
        let methods = self.state.merge_methods();
        let Some(method) = self
            .merge
            .method
            .filter(|method| methods.contains(method))
            .or(methods.first().copied())
        else {
            return content.child(note("This repository does not allow a merge method."));
        };
        let can_bypass = self.state.can_bypass_rules();
        content = content.when(can_bypass, |content| {
            content.child(controls().child(self.bypass_choice(p)))
        });
        content
            .child(controls().children([
                self.split_button(method, &methods, can_bypass && self.merge.bypass, p),
                row().children(self.merge_action(MergeAction::EnableAutoMerge {}, method, p)),
            ]))
            .children(self.merge_progress(p))
    }

    fn bypass_choice(&self, p: Palette) -> impl IntoElement {
        let id = self.id;
        checkbox(
            "viewer-merge-bypass",
            "Merge without waiting for requirements (bypass rules)",
            self.merge.bypass,
            self.state.writes.phase().is_none(),
            p,
            move |on, cx| cx.defer(move |cx| update(id, cx, |view| view.merge.bypass = on)),
        )
    }

    /// The merge button and the menu that chooses its method.
    fn split_button(
        &self,
        method: MergeMethod,
        methods: &[MergeMethod],
        bypass: bool,
        p: Palette,
    ) -> Div {
        let request = self
            .state
            .merge_request(MergeAction::Merge {}, method, bypass);
        let idle = self.state.writes.phase().is_none();
        let title = match &request {
            Some(request) => request.title(),
            None => method.title(),
        };
        let menu = MenuButton {
            id: "viewer-merge-method",
            title: "Choose merge method",
            symbol: "chevron.down",
            enabled: idle,
            entries: methods
                .iter()
                .map(|choice| item(choice.title(), choice.title(), *choice == method))
                .collect(),
        };
        row()
            .gap(px(4.))
            .child(self.request_button("viewer-merge", title, request, ButtonStyle::Primary, p))
            .when(methods.len() > 1, |row| {
                row.child(
                    self.menu_button(menu, p, |view, choice| {
                        view.merge.method = view
                            .state
                            .merge_methods()
                            .into_iter()
                            .find(|method| method.title() == choice);
                    })
                    .flex()
                    .items_center()
                    .h(px(24.))
                    .rounded(px(radius::BUTTON))
                    .border_1()
                    .border_color(p.border),
                )
            })
    }

    /// An auto-merge change, only when GitHub would accept it.
    fn merge_action(
        &self,
        action: MergeAction,
        method: MergeMethod,
        p: Palette,
    ) -> Option<impl IntoElement + use<>> {
        let request = self.state.merge_request(action, method, false)?;
        Some(self.request_button(
            "viewer-auto-merge",
            request.title(),
            Some(request),
            ButtonStyle::Regular,
            p,
        ))
    }

    fn request_button(
        &self,
        key: &'static str,
        title: &'static str,
        request: Option<MergeRequest>,
        style: ButtonStyle,
        p: Palette,
    ) -> impl IntoElement + use<> {
        let id = self.id;
        let enabled = request.is_some() && self.state.writes.phase().is_none();
        button(key, title, style, enabled, p, move |_, cx| {
            if let Some(request) = request.clone() {
                cx.defer(move |cx| update(id, cx, |view| view.state.open_merge(request)));
            }
        })
    }

    fn merge_progress(&self, p: Palette) -> Option<Div> {
        let writes = &self.state.writes;
        let Some(Target::Merge(request)) = writes.pending_target() else {
            return None;
        };
        let (text, waiting) = match writes.phase()? {
            Phase::Sending if request.action == (MergeAction::Merge {}) => ("Merging…", true),
            Phase::Sending => ("Changing auto-merge…", true),
            Phase::Checking => ("Checking the result on GitHub…", true),
            Phase::Uncertain => ("GitHub has yet to confirm this change.", false),
        };
        Some(
            controls()
                .when(waiting, |row| {
                    row.child(spinner("viewer-merge-progress", text, p))
                })
                .child(label(text, typography::TOOLBAR_TITLE, p.secondary)),
        )
    }

    fn merge_footer(&self, p: Palette) -> Div {
        let choices = [
            ("Still in progress?", LifecycleChange::ConvertToDraft),
            ("Not planning to merge?", LifecycleChange::Close),
        ];
        column()
            .px_4()
            .children(choices.into_iter().filter_map(|(question, change)| {
                let action = self.lifecycle_button(change, ButtonStyle::Small, p)?;
                Some(
                    row()
                        .child(label(question, typography::METADATA, p.secondary))
                        .child(action),
                )
            }))
    }
}
