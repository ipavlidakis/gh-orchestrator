//! One of each change that the viewer can encode, for the test of the write switches.

use super::*;
use crate::wire::{CommentKind, CommentTarget, metadata::MetadataChange};

pub fn one_of_each_write() -> Vec<Action> {
    let text = || "text".to_owned();
    let evidence = || Evidence::new(text(), BTreeSet::new());
    let revision = Revision {
        id: text(),
        base_ref_oid: text(),
        head_ref_oid: text(),
    };
    let task = tasks("- [ ] task").remove(0);
    let task_edit = |comment| {
        Action::Task(TaskEdit {
            comment,
            last_edited_at: None,
            task,
            body: "- [ ] task".into(),
        })
    };
    let metadata = |edit| {
        Action::Metadata(MetadataEdit {
            pull_request: text(),
            edit,
        })
    };
    let mut actions = vec![
        Action::Comment {
            pull_request: text(),
            evidence: evidence(),
        },
        Action::React(crate::review::Reaction {
            subject: text(),
            content: "HEART",
            added: true,
        }),
        Action::Reply {
            thread: text(),
            evidence: evidence(),
        },
        Action::Line {
            selection: Selection {
                path: text(),
                start: 1,
                end: 1,
                start_side: Side::Right,
                end_side: Side::Right,
            },
            revision: revision.clone(),
            evidence: evidence(),
        },
        Action::Review(Submission {
            revision,
            event: Event::Approve,
            body: String::new(),
            annotations: Vec::new(),
        }),
        Action::Resolve {
            thread: text(),
            resolved: true,
        },
        Action::Delete(Deletion {
            comment: text(),
            thread: None,
        }),
        task_edit(None),
        task_edit(Some(CommentTarget {
            id: text(),
            pull_request_id: text(),
            kind: CommentKind::IssueComment,
        })),
        metadata(Edit::Title {
            title: text(),
            body: text(),
            expected_title: text(),
        }),
        metadata(Edit::RequestReviewers(vec![text()])),
    ];
    actions.extend(
        [
            MetadataChange::Reviewers {
                add_users: vec![text()],
                add_teams: Vec::new(),
                remove: Vec::new(),
            },
            MetadataChange::Assignees {
                ids: Vec::new(),
                expected: Vec::new(),
            },
            MetadataChange::Labels {
                ids: Vec::new(),
                expected: Vec::new(),
            },
            MetadataChange::Milestone {
                id: None,
                expected: None,
            },
            MetadataChange::AddToProject { project: text() },
            MetadataChange::RemoveFromProject {
                project: text(),
                item: text(),
            },
            MetadataChange::ProjectStatus {
                project: text(),
                item: text(),
                option: None,
                expected: None,
            },
        ]
        .map(|change| metadata(Edit::Sidebar(change))),
    );
    actions.extend(LifecycleChange::ALL.map(|change| Action::Lifecycle {
        change,
        expected: LifecycleStatus {
            id: text(),
            state: "OPEN".into(),
            is_draft: false,
            is_archived: None,
            locked: None,
        },
    }));
    actions.extend(
        [
            MergeAction::Merge {},
            MergeAction::EnableAutoMerge {},
            MergeAction::DisableAutoMerge {},
        ]
        .map(|action| {
            Action::Merge(MergeRequest {
                method: MergeMethod::Squash,
                action,
                expected_head_oid: text(),
                expected_base_ref_name: text(),
                bypass_rules: false,
            })
        }),
    );
    actions.iter().for_each(listed);
    actions
}

/// A new kind of change stops the build here, until the list above has it.
fn listed(action: &Action) {
    match action {
        Action::Metadata(edit) => match &edit.edit {
            Edit::Sidebar(change) => match change {
                MetadataChange::Reviewers { .. }
                | MetadataChange::Assignees { .. }
                | MetadataChange::Labels { .. }
                | MetadataChange::Milestone { .. }
                | MetadataChange::AddToProject { .. }
                | MetadataChange::RemoveFromProject { .. }
                | MetadataChange::ProjectStatus { .. } => {}
            },
            Edit::Title { .. } | Edit::RequestReviewers(_) => {}
        },
        Action::Comment { .. }
        | Action::React(_)
        | Action::Reply { .. }
        | Action::Line { .. }
        | Action::Review(_)
        | Action::Resolve { .. }
        | Action::Delete(_)
        | Action::Lifecycle { .. }
        | Action::Merge(_)
        | Action::Task(_) => {}
    }
}
