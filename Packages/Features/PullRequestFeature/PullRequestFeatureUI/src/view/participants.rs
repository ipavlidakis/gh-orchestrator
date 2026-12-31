//! Participants and pull request actions at the bottom of the conversation sidebar.
use super::activity::{row_list, section};
use super::delete::Asked;
use super::*;
use crate::picker::Mark;
use crate::review::{LifecycleChange, Phase, Target};
use gh_backend::public_pictures::{NoPicture, Picture};
use gh_design_system::{icon, label, row_control, typography};
use gpui::{Image, ImageFormat, PromptButton, PromptLevel};
use pull_request_feature_core::document;
use std::sync::Arc;

const AVATAR: f32 = 26.;

impl Viewer {
    /// Asks the native host for avatars that this window has not requested yet.
    pub(super) fn request_avatars(&mut self) {
        let participants = self
            .state
            .summary
            .as_ref()
            .and_then(|summary| summary.participants.as_ref())
            .into_iter()
            .flat_map(|people| &people.nodes)
            .filter_map(|person| person.avatar_url.clone());
        let reviewers = self.state.reviewers().into_iter();
        let choices = self
            .state
            .picker
            .iter()
            .flat_map(|picker| picker.rows())
            .filter_map(|choice| match &choice.mark {
                Mark::Person(avatar) | Mark::Team(avatar) => avatar.clone(),
                Mark::None | Mark::Color(_) => None,
            });
        let summary = self.state.summary.as_ref();
        let assignees = summary
            .and_then(|summary| summary.assignees.as_ref())
            .into_iter()
            .flat_map(|people| &people.nodes)
            .filter_map(|person| person.avatar_url.clone());
        let addresses: Vec<_> = participants
            .chain(reviewers.filter_map(|reviewer| reviewer.avatar))
            .chain(assignees)
            .chain(choices)
            .collect();
        self.ask_pictures(addresses);
        self.request_drawn_avatars();
    }

    /// The authors of what a drawn view shows.
    pub(super) fn request_drawn_avatars(&mut self) {
        let state = &self.state;
        let summary = state.summary.iter().filter_map(|row| row.author.as_ref());
        let rows = state.activity.rows.iter();
        let replies = state.replies.values().chain(state.file_replies.values());
        let comments = replies.flat_map(|list| &list.rows);
        let threads = state.threads.rows.iter().chain(&state.file_threads.rows);
        let first = threads.flat_map(|thread| &thread.comments.nodes);
        // A comment that waits for its review has the face of the signed in person.
        let waiting = state.inline_review_annotations().iter();
        let waiting =
            waiting.filter_map(|annotation| document::pending(state, annotation).avatar_url);
        let addresses: Vec<_> = summary
            .chain(rows.filter_map(|row| row.author.as_ref()))
            .chain(
                comments
                    .chain(first)
                    .filter_map(|comment| comment.author.as_ref()),
            )
            .filter_map(|author| author.avatar_url.clone())
            .chain(waiting)
            .collect();
        self.ask_pictures(addresses);
    }

    fn ask_pictures(&mut self, addresses: Vec<String>) {
        for address in addresses {
            let new = !self.avatars.borrow().contains_key(&address);
            if new {
                self.avatars.borrow_mut().insert(address.clone(), None);
                (self.host.load_avatar)(self.id, &address);
            }
        }
    }

    pub fn set_avatar(&mut self, address: String, png: Vec<u8>) {
        let image = Image::from_bytes(ImageFormat::Png, png);
        self.avatars
            .borrow_mut()
            .insert(address, Some(Arc::new(image)));
    }

    /// Whether a picture has arrived, for the test of a loader.
    pub fn shows_picture(&self, address: &str) -> bool {
        matches!(self.avatars.borrow().get(address), Some(Some(_)))
    }

    /// Takes a picture of a body. Returns whether to read again: a signed
    /// address of a private picture expires.
    pub fn set_image(&mut self, address: &str, picture: Result<Picture, NoPicture>) -> bool {
        let reread = picture == Err(NoPicture::Refused) && !self.reread;
        self.reread |= reread;
        self.shots.set(address, picture.ok());
        reread
    }

    /// A round profile image, or the initial until the image arrives.
    pub(super) fn avatar(
        &self,
        name: &str,
        address: Option<&String>,
        size: f32,
        p: Palette,
    ) -> Div {
        pictures::face(&self.avatars, name, address, size, p)
    }

    pub(super) fn participants_inspector(&self, p: Palette) -> Option<Div> {
        let people = self.state.summary.as_ref()?.participants.as_ref()?;
        if people.nodes.is_empty() {
            return None;
        }
        let mut faces = gh_design_system::row().flex_wrap().gap(px(6.));
        for person in &people.nodes {
            let url = person.url.clone();
            let face = self
                .avatar(&person.login, person.avatar_url.as_ref(), AVATAR, p)
                .id(gpui::SharedString::from(format!(
                    "viewer-participant:{}",
                    person.login
                )))
                .role(Role::Link)
                .aria_label(person.login.clone())
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    if let Some(url) = &url {
                        open_browser(url, cx);
                    }
                });
            faces = faces.child(gh_design_system::tooltip(
                face,
                person.login.clone().into(),
                p,
            ));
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
        Some(section(title, None, p).child(faces))
    }

    /// The permitted changes that the Merge status view does not offer.
    pub(super) fn lifecycle_inspector(&self, p: Palette) -> Option<Div> {
        use LifecycleChange::{Archive, Lock, Unarchive, Unlock};
        let mut changes = self.state.lifecycle_changes();
        changes.retain(|change| matches!(change, Archive | Unarchive | Lock | Unlock));
        if changes.is_empty() || !self.host.writes.lifecycle {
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
            .when(!idle && sending != Some(change), |row| row.opacity(0.5));
            let row = if sending == Some(change) {
                row.child(super::write_progress(
                    "viewer-lifecycle-progress",
                    format!("{} in progress", change.title()),
                    self.state.writes.phase() == Some(crate::review::Phase::Uncertain),
                    p,
                ))
            } else {
                row.child(icon(change.symbol(), p.foreground))
            };
            row.child(label(change.title(), typography::BODY, p.foreground))
        });
        Some(row_list().gap_0().children(rows))
    }
}

/// Asks first when the change ends work on the pull request.
pub(super) fn request_change(id: u64, change: LifecycleChange, cx: &mut App) {
    let Some((question, detail)) = change.confirmation() else {
        change_lifecycle(id, change, cx);
        return;
    };
    if commands(cx).native_host.drawn {
        update(id, cx, move |view| view.ask(Asked::Lifecycle(change)));
        return;
    }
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
