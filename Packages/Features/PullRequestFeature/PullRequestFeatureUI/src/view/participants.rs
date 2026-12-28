//! Participants and pull request actions at the bottom of the conversation sidebar.
use super::*;
use crate::review::{LifecycleChange, Phase, Target};
use gh_design_system::{form_group, icon, label, row_control, spinner, typography};
use gpui::{Image, ImageFormat, PromptButton, PromptLevel};
use std::sync::Arc;

const AVATAR: f32 = 26.;

impl Viewer {
    /// Asks the native host for avatars that this window has not requested yet.
    pub(super) fn request_avatars(&mut self) {
        let participants = self
            .state
            .summary
            .as_ref()
            .and_then(|summary| summary.participants.as_ref());
        for address in participants
            .into_iter()
            .flat_map(|people| &people.nodes)
            .filter_map(|person| person.avatar_url.as_ref())
        {
            if !self.avatars.contains_key(address) {
                self.avatars.insert(address.clone(), None);
                (self.host.load_avatar)(self.id, address);
            }
        }
    }

    pub fn set_avatar(&mut self, address: String, png: Vec<u8>) {
        let image = Image::from_bytes(ImageFormat::Png, png);
        self.avatars.insert(address, Some(Arc::new(image)));
    }

    pub(super) fn participants_inspector(&self, p: Palette) -> Option<Div> {
        let people = self.state.summary.as_ref()?.participants.as_ref()?;
        if people.nodes.is_empty() {
            return None;
        }
        let mut faces = gh_design_system::row()
            .flex_wrap()
            .gap(px(6.))
            .px_3()
            .py_2();
        for person in &people.nodes {
            let url = person.url.clone();
            let image = person
                .avatar_url
                .as_ref()
                .and_then(|address| self.avatars.get(address)?.clone());
            let initial = person.login.chars().take(1).flat_map(char::to_uppercase);
            let face = div()
                .id(gpui::SharedString::from(format!(
                    "viewer-participant:{}",
                    person.login
                )))
                .role(Role::Link)
                .aria_label(person.login.clone())
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(AVATAR))
                .rounded_full()
                .bg(p.border)
                .text_size(px(11.))
                .text_color(p.secondary)
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    if let Some(url) = &url {
                        open_browser(url, cx);
                    }
                });
            let face = gh_design_system::tooltip(face, person.login.clone().into(), p);
            faces = faces.child(match image {
                Some(image) => face.child(gpui::img(image).size(px(AVATAR)).rounded_full()),
                None => face.child(initial.collect::<String>()),
            });
        }
        let hidden = people.total_count.saturating_sub(people.nodes.len());
        if hidden > 0 {
            faces = faces.child(label(
                format!("and {hidden} more"),
                typography::METADATA,
                p.secondary,
            ));
        }
        let count = people.total_count.max(people.nodes.len());
        let title = format!("{count} participant{}", if count == 1 { "" } else { "s" });
        Some(form_group(title, [faces], None, p))
    }

    /// Lists only the changes that GitHub lets the viewer make.
    pub(super) fn lifecycle_inspector(&self, p: Palette) -> Option<Div> {
        let changes = self.state.lifecycle_changes();
        if changes.is_empty() {
            return None;
        }
        let writes = &self.state.writes;
        let sending = match writes.pending_target() {
            Some(Target::Lifecycle(change)) if writes.phase() != Some(Phase::Uncertain) => {
                Some(change)
            }
            _ => None,
        };
        let idle = writes.phase().is_none();
        let id = self.id;
        let rows = changes.into_iter().map(|change| {
            let tint = if change == LifecycleChange::Close {
                p.danger
            } else {
                p.foreground
            };
            let row = row_control(
                ("viewer-lifecycle", change as usize),
                change.title(),
                p,
                move |cx| {
                    if idle {
                        request_change(id, change, cx);
                    }
                },
            )
            .gap_2()
            .h(px(28.))
            .px_3()
            .when(!idle && sending != Some(change), |row| row.opacity(0.5));
            let row = if sending == Some(change) {
                row.child(spinner(
                    "viewer-lifecycle-progress",
                    format!("{} in progress", change.title()),
                    p,
                ))
            } else {
                row.child(icon(change.symbol(), tint))
            };
            row.child(label(change.title(), typography::BODY, tint))
        });
        Some(
            gh_design_system::column()
                .gap_0()
                .pt_2()
                .border_t_1()
                .border_color(p.border)
                .children(rows),
        )
    }
}

/// Asks first when the change ends work on the pull request.
pub(super) fn request_change(id: u64, change: LifecycleChange, cx: &mut App) {
    let Some((question, detail)) = change.confirmation() else {
        change_lifecycle(id, change, cx);
        return;
    };
    let Some(answer) = crate::commands::handle(id, cx).and_then(|handle| {
        handle
            .update(cx, |_, window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    question,
                    Some(detail),
                    &[
                        PromptButton::ok(change.title()),
                        PromptButton::cancel("Cancel"),
                    ],
                    cx,
                )
            })
            .ok()
    }) else {
        return;
    };
    cx.spawn(async move |cx| {
        if answer.await == Ok(0) {
            cx.update(|cx| change_lifecycle(id, change, cx));
        }
    })
    .detach();
}
