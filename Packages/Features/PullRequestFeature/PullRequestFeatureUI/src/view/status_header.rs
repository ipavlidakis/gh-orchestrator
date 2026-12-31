//! Sends the status card to the Conversation document and routes its controls.
use super::*;
use crate::review::MergeMethod;
use gpui::Rgba;
use pull_request_feature_core::document::{StatusAction, status, status_action, status_section};
use serde_json::{Value, json};

/// The colour of a tone that the core names.
pub(super) fn tone(name: &str, p: Palette) -> Rgba {
    match name {
        "success" => p.success,
        "warning" => p.warning,
        "danger" => p.danger,
        "accent" => p.accent,
        _ => p.secondary,
    }
}

impl Viewer {
    /// The card uses the colours of the Merge status section.
    pub(super) fn status_card(&self, p: Palette) -> Value {
        let mut card = status(&self.state, self.merge.method, self.merge.bypass);
        if card.is_null() {
            return card;
        }
        let hex = |color: Rgba| format!("#{:06x}", u32::from(color) >> 8);
        card["colors"] = json!({"border":hex(p.border), "panel":hex(p.card)});
        for name in ["success", "warning", "danger", "accent", "secondary"] {
            card["colors"][name] = hex(tone(name, p)).into();
        }
        card
    }

    pub(super) fn choose_merge_method(&mut self, title: &str) {
        self.merge.method = self
            .state
            .merge_methods()
            .into_iter()
            .find(|method| MergeMethod::title(*method) == title);
    }
}

/// Handles a control of the card. `value` is its section, method or button title.
pub fn status_card_event(id: u64, kind: &str, value: &str, cx: &mut App) {
    match kind {
        "status-section" => {
            if let Some(section) = status_section(value) {
                update(id, cx, |view| view.state.select_section(section));
            }
        }
        "status-method" => update(id, cx, |view| view.choose_merge_method(value)),
        "status-action" => {
            let action = crate::commands::handle(id, cx)
                .and_then(|handle| handle.read(cx).ok())
                .filter(|view| view.state.writes.phase().is_none())
                .into_iter()
                .flat_map(|view| status_action(&view.state, view.merge.method, view.merge.bypass))
                // The document can still show the action of an earlier state.
                .find(|action| action.title() == value);
            match action {
                Some(StatusAction::Merge(_, Some(request))) => {
                    update(id, cx, |view| view.state.open_merge(request));
                }
                Some(StatusAction::Lifecycle(change)) => {
                    participants::request_change(id, change, cx);
                }
                Some(StatusAction::Browser(_, url)) => open_browser(&url, cx),
                Some(StatusAction::Merge(_, None)) | None => {}
            }
        }
        _ => {}
    }
}

pub(super) fn loading_text(resource: &Resource) -> &'static str {
    match resource {
        Resource::Summary => "Loading pull request…",
        Resource::Activity => "Loading activity…",
        Resource::Threads | Resource::FileThreads => "Loading threads…",
        Resource::Checks => "Loading checks…",
        Resource::ReviewRequests => "Loading reviewers…",
        Resource::Choices(..) => "Loading choices…",
        Resource::ProjectItems => "Loading projects…",
        Resource::Files => "Loading changed files…",
        Resource::Patch => "Loading diff…",
        Resource::Replies(_) | Resource::FileReplies(_) => "Loading replies…",
    }
}

impl Viewer {
    /// Repeats the reads as the refresh key does. The patch of a file has its own retry.
    pub(super) fn try_again(&self, resources: &[Resource], p: Palette) -> Option<Div> {
        let failed = resources.iter().any(|resource| {
            *resource != Resource::Patch && self.state.errors.contains_key(resource)
        });
        let id = self.id;
        failed.then(|| {
            div().child(gh_design_system::control(
                "viewer-try-again",
                "Try again",
                p,
                move |cx| update(id, cx, Viewer::refresh),
            ))
        })
    }
}
