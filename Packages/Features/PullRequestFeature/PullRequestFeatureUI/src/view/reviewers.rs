//! Reviewers in the conversation sidebar.
use super::activity::{ROW_INSET, row_list};
use super::*;
use crate::review::Field;
use crate::reviewers::{ReviewStatus, Reviewer};
use gh_design_system::{icon, label, row_control, tooltip, typography};

impl Viewer {
    pub(super) fn reviewers_section(&self, p: Palette) -> Div {
        let reviewers = self.state.reviewers();
        let summary = self.state.summary.as_ref();
        let mut group = self.field_section(Field::Reviewers, p);
        let decision = summary.and_then(|summary| summary.review_decision.as_deref());
        let decision = match decision {
            Some("APPROVED") => Some("Approved"),
            Some("CHANGES_REQUESTED") => Some("Changes requested"),
            Some("REVIEW_REQUIRED") => Some("Review required"),
            _ => None,
        };
        group = group
            .children(decision.map(|text| label(text, typography::METADATA, p.secondary).pb_1()));
        if reviewers.is_empty() {
            group = group.child(label("No reviewers", typography::METADATA, p.secondary));
        }
        // The picker shows this failure, and a read-only viewer has no picker.
        let failed = self.state.errors.get(&Resource::ReviewRequests);
        if let Some(error) = failed.filter(|_| !self.host.writes.metadata) {
            group = group.child(gh_design_system::alert_line(
                "viewer-reviewers-status",
                error.clone(),
                typography::METADATA,
                p.secondary,
            ));
        }
        group = group.child(
            row_list().children(
                reviewers
                    .iter()
                    .map(|reviewer| self.reviewer_row(reviewer, p)),
            ),
        );
        if self
            .state
            .current_requests()
            .is_some_and(|page| page.page_info.has_next_page)
        {
            let url = self.state.link.canonical_url(Section::Conversation);
            group = group.child(gh_design_system::control(
                "viewer-more-reviewers",
                "More reviewers on GitHub",
                p,
                move |cx| open_browser(&url, cx),
            ));
        }
        group
    }

    fn reviewer_row(&self, reviewer: &Reviewer, p: Palette) -> Stateful<Div> {
        let (symbol, status, tint) = match reviewer.status {
            ReviewStatus::Approved => ("checkmark", "Approved", p.success),
            ReviewStatus::ChangesRequested => ("plusminus", "Changes requested", p.danger),
            ReviewStatus::Commented => ("bubble.left", "Commented", p.secondary),
            ReviewStatus::Dismissed => ("xmark.circle", "Dismissed", p.secondary),
            ReviewStatus::Pending => ("clock", "Review requested", p.warning),
        };
        let id = self.id;
        let key = gpui::SharedString::from(format!("viewer-reviewer:{}", reviewer.id));
        let status = if reviewer.is_code_owner {
            format!("{status} from a code owner")
        } else {
            status.to_owned()
        };
        let name = format!("{}, {status}", reviewer.name);
        // Only the document of macOS can show a review.
        let row = match reviewer.review.clone().filter(|_| !self.host.drawn) {
            Some(target) => row_control(
                key,
                format!("Go to {}’s review. {status}", reviewer.name),
                p,
                move |cx| focus_conversation(id, &target, cx),
            ),
            None => gh_design_system::row()
                .id(key)
                .role(Role::Label)
                .aria_label(name)
                .h(px(28.))
                .px(ROW_INSET),
        };
        let face = if reviewer.is_team && reviewer.avatar.is_none() {
            team_face(p)
        } else {
            self.avatar(&reviewer.name, reviewer.avatar.as_ref(), 20., p)
        };
        let row = row
            .gap_2()
            .child(face)
            .child(
                label(reviewer.name.clone(), typography::BODY, p.foreground)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .when(reviewer.is_code_owner, |row| {
                row.child(label("Code owner", typography::CAPTION, p.secondary))
            })
            .child(icon(symbol, tint));
        tooltip(row, status.into(), p)
    }
}

/// A team without an image.
pub(super) fn team_face(p: Palette) -> Div {
    gh_design_system::row()
        .size(px(20.))
        .justify_center()
        .child(icon("person.2", p.secondary))
}
