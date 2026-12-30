//! Assignees, labels, projects, milestone and linked issues in the conversation sidebar.
use super::activity::{ROW_INSET, row_list, section};
use super::*;
use crate::review::Field;
use crate::wire::metadata::{LinkedIssue, Person, ProjectItem};
use gh_design_system::{alert_line, icon, label, label_tag, row_control, status_line, typography};
use pull_request_feature_core::state::status_color;

fn note(text: impl Into<gpui::SharedString>, p: Palette) -> Div {
    label(text, typography::METADATA, p.secondary)
}

/// A small round colour mark, such as a project status.
pub(super) fn dot(color: u32) -> Div {
    div()
        .flex_none()
        .size(px(10.))
        .rounded_full()
        .bg(gpui::rgb(color))
}

impl Viewer {
    /// A section with its gear and, below the title, its picker.
    pub(super) fn field_section(&self, field: Field, p: Palette) -> Div {
        section(field.title(), self.edit_control(field, None, p), p).children(
            self.picker_popover(field, None, p).map(|picker| {
                // The picker floats, so its place must not add a gap to the section.
                div().mb(px(-4.)).child(picker)
            }),
        )
    }

    pub(super) fn metadata_sections(&self, p: Palette) -> [Div; 5] {
        [
            self.assignees_section(p),
            self.labels_section(p),
            self.projects_section(p),
            self.milestone_section(p),
            self.development_section(p),
        ]
    }

    /// A link to the rest of a list that this window does not load.
    fn more_on_github(&self, key: &'static str, title: &'static str, p: Palette) -> Stateful<Div> {
        let url = self.state.link.canonical_url(Section::Conversation);
        gh_design_system::control(key, title, p, move |cx| open_browser(&url, cx))
    }

    fn assignees_section(&self, p: Palette) -> Div {
        let group = self.field_section(Field::Assignees, p);
        let summary = self.state.summary.as_ref();
        let page = summary.and_then(|summary| summary.assignees.as_ref());
        let people = page.map_or(&[][..], |page| &page.nodes);
        if people.is_empty() {
            return group.child(note("No one assigned", p));
        }
        group
            .child(row_list().children(people.iter().map(|person| self.person_row(person, p))))
            .children(
                page.is_some_and(|page| page.page_info.has_next_page)
                    .then(|| {
                        self.more_on_github("viewer-more-assignees", "More assignees on GitHub", p)
                    }),
            )
    }

    fn person_row(&self, person: &Person, p: Palette) -> Stateful<Div> {
        gh_design_system::row()
            .id(gpui::SharedString::from(format!(
                "viewer-assignee:{}",
                person.id
            )))
            .role(Role::Label)
            .aria_label(person.login.clone())
            .h(px(28.))
            .px(ROW_INSET)
            .child(self.avatar(&person.login, person.avatar_url.as_ref(), 20., p))
            .child(
                label(person.login.clone(), typography::BODY, p.foreground)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
    }

    fn labels_section(&self, p: Palette) -> Div {
        let group = self.field_section(Field::Labels, p);
        let summary = self.state.summary.as_ref();
        let page = summary.and_then(|summary| summary.labels.as_ref());
        let labels = page.map_or(&[][..], |page| &page.nodes);
        if labels.is_empty() {
            return group.child(note("No labels", p));
        }
        let tags = labels
            .iter()
            .map(|label| label_tag(label.name.clone(), label.rgb().unwrap_or(0xededed)));
        group
            .child(
                gh_design_system::row()
                    .flex_wrap()
                    .gap_1()
                    .w_full()
                    .children(tags),
            )
            .children(
                page.is_some_and(|page| page.page_info.has_next_page)
                    .then(|| self.more_on_github("viewer-more-labels", "More labels on GitHub", p)),
            )
    }

    fn projects_section(&self, p: Palette) -> Div {
        let group = self.field_section(Field::Projects, p);
        // A missing scope or a failed read affects this section only.
        if let Some(error) = self.state.errors.get(&Resource::ProjectItems) {
            return group.child(alert_line(
                "viewer-projects-status",
                error.clone(),
                typography::METADATA,
                p.secondary,
            ));
        }
        let Some(page) = &self.state.project_items else {
            return group.child(status_line(
                "viewer-projects-status",
                "Loading projects…",
                typography::METADATA,
                p.secondary,
            ));
        };
        if page.nodes.is_empty() {
            return group.child(note("No projects", p));
        }
        group
            .children(page.nodes.iter().map(|item| self.project_row(item, p)))
            .children(
                page.page_info.has_next_page.then(|| {
                    self.more_on_github("viewer-more-projects", "More projects on GitHub", p)
                }),
            )
    }

    fn project_row(&self, item: &ProjectItem, p: Palette) -> Div {
        let url = item.project.url.clone();
        let title = row_control(
            gpui::SharedString::from(format!("viewer-project:{}", item.id)),
            format!("Open {} on GitHub", item.project.title),
            p,
            move |cx| open_browser(&url, cx),
        )
        .role(Role::Link)
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(icon("tablecells", p.secondary))
        .child(
            label(item.project.title.clone(), typography::BODY, p.foreground)
                .flex_1()
                .min_w_0()
                .truncate(),
        );
        let options = item.project.status.iter().flat_map(|field| &field.options);
        let status = options
            .into_iter()
            .find(|option| Some(option.id.as_str()) == item.status_option());
        let text = match status {
            Some(status) => status.name.clone(),
            None if item.project.status.is_some() => "No status".into(),
            None => String::new(),
        };
        let text = match (item.is_archived, text.is_empty()) {
            (false, _) => text,
            (true, true) => "Archived".into(),
            (true, false) => format!("{text} · Archived"),
        };
        let edit = item
            .can_set_status()
            .then(|| self.edit_control(Field::Status, Some(&item.id), p))
            .flatten();
        let mut card = gh_design_system::column()
            .gap_0()
            .py_1()
            .rounded(px(8.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .child(
                gh_design_system::row()
                    .w_full()
                    .children(
                        edit.is_none()
                            .then(|| self.edit_progress(Field::Projects, Some(&item.id), p))
                            .flatten(),
                    )
                    .child(title),
            );
        if !text.is_empty() {
            card = card.child(
                gh_design_system::row()
                    .w_full()
                    .min_h(px(28.))
                    .px(ROW_INSET)
                    .children(status.map(|status| dot(status_color(&status.color))))
                    .child(note(text, p).flex_1().min_w_0().truncate())
                    .children(edit),
            );
        }
        card.children(self.picker_popover(Field::Status, Some(&item.id), p))
    }

    fn milestone_section(&self, p: Palette) -> Div {
        let group = self.field_section(Field::Milestone, p);
        let summary = self.state.summary.as_ref();
        let Some(milestone) = summary.and_then(|summary| summary.milestone.as_ref()) else {
            return group.child(note("No milestone", p));
        };
        let progress = milestone.progress_percentage.clamp(0., 100.);
        let url = milestone.url.clone();
        let bar = div()
            .w_full()
            .h(px(6.))
            .rounded_full()
            .bg(p.border)
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(progress as f32 / 100.))
                    .bg(p.success),
            );
        group.child(bar).child(
            row_list().child(
                row_control(
                    "viewer-milestone",
                    format!(
                        "Open milestone {} on GitHub. {progress:.0}% complete",
                        milestone.title
                    ),
                    p,
                    move |cx| open_browser(&url, cx),
                )
                .role(Role::Link)
                .gap_2()
                .child(
                    label(milestone.title.clone(), typography::BODY, p.foreground)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(note(format!("{progress:.0}%"), p)),
            ),
        )
    }

    fn development_section(&self, p: Palette) -> Div {
        // GitHub's API cannot link an issue, so this section only shows them.
        let group = section("Development", None, p);
        let summary = self.state.summary.as_ref();
        let page = summary.and_then(|summary| summary.closing_issues_references.as_ref());
        let issues = page.map_or(&[][..], |page| &page.nodes);
        let group = if issues.is_empty() {
            group.child(note("No linked issues", p))
        } else {
            group
                .child(note("Merging this pull request can close these issues.", p))
                .child(row_list().children(issues.iter().map(|issue| issue_row(issue, p))))
        };
        let more = page.is_some_and(|page| page.page_info.has_next_page);
        let edits = summary.is_some_and(|summary| summary.viewer_can_update == Some(true));
        group.children((more || edits).then(|| {
            self.more_on_github("viewer-linked-issues", "Manage linked issues on GitHub", p)
        }))
    }
}

fn issue_row(issue: &LinkedIssue, p: Palette) -> Stateful<Div> {
    let (symbol, state, tint) = if issue.state == "CLOSED" {
        ("checkmark.circle", "Closed", p.accent)
    } else {
        ("smallcircle.filled.circle", "Open", p.success)
    };
    let url = issue.url.clone();
    row_control(
        gpui::SharedString::from(format!("viewer-issue:{}", issue.id)),
        format!(
            "Open issue {}, {} on GitHub. {state}",
            issue.number, issue.title
        ),
        p,
        move |cx| open_browser(&url, cx),
    )
    .role(Role::Link)
    .gap_2()
    .child(icon(symbol, tint))
    .child(
        label(issue.title.clone(), typography::BODY, p.foreground)
            .flex_1()
            .min_w_0()
            .truncate(),
    )
    .child(note(format!("#{}", issue.number), p))
}
