use super::super::{MAX_BODY, dashboard::Input, settings};
use gh_rust_github_core::dashboard::DashboardGeneration;
use gh_rust_github_core::reads::SessionIdentity;
use gh_rust_github_core::viewer::{
    DiffRevision, ViewerComment, ViewerCommentKind, ViewerCommentTarget, ViewerCommentVersion,
    ViewerLifecycleState, ViewerLifecycleStatus, ViewerMergeMethod, ViewerReaction,
    ViewerReactionContent,
};
use gh_rust_github_core::viewer_writes::{
    CommentEditCommand, DeleteCommentCommand, FileViewedCommand, LifecycleAction, LifecycleCommand,
    MergeAction, MergeCommand, MergeUpdate, ReactionUpdate, ReviewersCommand, ReviewersUpdate,
    TextChange, TextCommand, TextUpdate, ThreadResolutionUpdate,
};
use std::time::SystemTime;

pub(super) enum Operation<'a> {
    File(FileViewedCommand),
    Edit(CommentEditCommand<'a>),
    Lifecycle(LifecycleCommand),
    Merge(MergeCommand),
    Text(TextCommand),
    Reviewers(ReviewersCommand),
    Delete(DeleteCommentCommand),
    Conversation(Conversation),
}

pub(super) enum Conversation {
    Resolve {
        thread_id: String,
        resolved: bool,
    },
    React {
        subject_id: String,
        content: ViewerReactionContent,
        added: bool,
    },
}

pub(super) fn decode(
    code: u32,
    bytes: &[u8],
    account: SessionIdentity,
) -> Option<(DashboardGeneration, u128, Operation<'_>)> {
    let mut input = Input(bytes);
    let generation = input.generation(account)?;
    let id = u128::from_be_bytes(input.read()?);
    if id == 0 {
        return None;
    }
    let operation = match code {
        0 => Operation::File(FileViewedCommand {
            id,
            path: text(&mut input)?.into(),
            viewed: flag(&mut input)?,
            expected: DiffRevision {
                id: text(&mut input)?.into(),
                base: text(&mut input)?.into(),
                head: text(&mut input)?.into(),
            },
        }),
        1 => {
            let kind = match input.byte()? {
                0 => ViewerCommentKind::Issue,
                1 => ViewerCommentKind::Review,
                _ => return None,
            };
            let target = ViewerCommentTarget {
                kind,
                id: text(&mut input)?.into(),
                pull_request_id: text(&mut input)?.into(),
            };
            let body = text(&mut input)?.into();
            let expected = ViewerCommentVersion {
                body: text(&mut input)?,
                last_edited_at: if flag(&mut input)? {
                    let seconds = i64::from_be_bytes(input.read()?);
                    let nanos = u32::from_be_bytes(input.read()?);
                    Some(settings::dashboard_instant(seconds, nanos)?)
                } else {
                    None
                },
            };
            Operation::Edit(CommentEditCommand {
                id,
                target,
                body,
                expected,
            })
        }
        2 => {
            let action = match input.byte()? {
                0 => LifecycleAction::ReadyForReview,
                1 => LifecycleAction::ConvertToDraft,
                2 => LifecycleAction::Close,
                3 => LifecycleAction::Reopen,
                _ => return None,
            };
            let expected = ViewerLifecycleStatus {
                id: text(&mut input)?.into(),
                state: lifecycle_state(input.byte()?)?,
                is_draft: flag(&mut input)?,
                is_archived: None,
                viewer_did_author: None,
                viewer_can_close: None,
                viewer_can_reopen: None,
                repository: None,
                auto_merge_method: None,
            };
            Operation::Lifecycle(LifecycleCommand {
                id,
                action,
                expected,
            })
        }
        3 => Operation::Merge(MergeCommand {
            id,
            action: match input.byte()? {
                0 => MergeAction::Merge,
                1 => MergeAction::EnableAutoMerge,
                2 => MergeAction::DisableAutoMerge,
                _ => return None,
            },
            method: match input.byte()? {
                0 => ViewerMergeMethod::Merge,
                1 => ViewerMergeMethod::Squash,
                2 => ViewerMergeMethod::Rebase,
                _ => return None,
            },
            expected_head_oid: text(&mut input)?.into(),
            expected_base_ref_name: text(&mut input)?.into(),
            bypass_rules: flag(&mut input)?,
        }),
        4 => Operation::Text(TextCommand {
            id,
            change: TextChange::Text {
                title: text(&mut input)?.into(),
                body: text(&mut input)?.into(),
                expected_title: text(&mut input)?.into(),
                expected_body: text(&mut input)?.into(),
            },
        }),
        5 => Operation::Text(TextCommand {
            id,
            change: TextChange::DescriptionTask {
                offset: i64::from_be_bytes(input.read()?),
                checked: flag(&mut input)?,
                expected_body: text(&mut input)?.into(),
            },
        }),
        6 => {
            let count = u32::from_be_bytes(input.read()?) as usize;
            if count > input.0.len() / 4 {
                return None;
            }
            let user_ids = (0..count)
                .map(|_| text(&mut input).map(str::to_owned))
                .collect::<Option<_>>()?;
            Operation::Reviewers(ReviewersCommand { id, user_ids })
        }
        7 => Operation::Delete(DeleteCommentCommand {
            id,
            comment_id: text(&mut input)?.into(),
            mutation_id: u128::from_be_bytes(input.read()?),
        }),
        8 => Operation::Conversation(Conversation::Resolve {
            thread_id: text(&mut input)?.into(),
            resolved: flag(&mut input)?,
        }),
        9 => Operation::Conversation(Conversation::React {
            subject_id: text(&mut input)?.into(),
            content: reaction_content(input.byte()?)?,
            added: flag(&mut input)?,
        }),
        _ => return None,
    };
    input.0.is_empty().then_some((generation, id, operation))
}

fn flag(input: &mut Input<'_>) -> Option<bool> {
    match input.byte()? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn text<'a>(input: &mut Input<'a>) -> Option<&'a str> {
    let count = u32::from_be_bytes(input.read()?) as usize;
    let (value, rest) = input.0.split_at_checked(count)?;
    input.0 = rest;
    std::str::from_utf8(value).ok()
}

pub(super) fn comment(comment: &ViewerComment) -> Option<Vec<u8>> {
    let mut output = Output::default();
    output.text(&comment.id)?;
    output.text(&comment.body)?;
    output.optional_text(comment.body_html.as_deref())?;
    output.text(&comment.url)?;
    output.date(comment.created_at)?;
    output.optional(comment.author.as_ref(), |output, author| {
        output.text(&author.login)?;
        output.optional_text(author.avatar_url.as_deref())?;
        output.optional_text(author.url.as_deref())
    })?;
    output.optional_text(comment.review_id.as_deref())?;
    output.optional_text(comment.pull_request_id.as_deref())?;
    output.optional_flag(comment.viewer_did_author);
    output.optional_flag(comment.viewer_can_delete);
    output.optional_flag(comment.viewer_can_update);
    output.optional(comment.last_edited_at, Output::date)?;
    output.optional_flag(comment.viewer_can_react);
    output.optional(comment.reaction_groups.as_deref(), Output::reaction_groups)?;
    (output.0.len() <= MAX_BODY).then_some(output.0)
}

pub(super) fn lifecycle(status: &ViewerLifecycleStatus) -> Option<Vec<u8>> {
    let mut output = Output::default();
    output.text(&status.id)?;
    output.0.push(match status.state {
        ViewerLifecycleState::Open => 0,
        ViewerLifecycleState::Closed => 1,
        ViewerLifecycleState::Merged => 2,
    });
    output.0.push(u8::from(status.is_draft));
    output.optional_flag(status.is_archived);
    output.optional_flag(status.viewer_did_author);
    output.optional_flag(status.viewer_can_close);
    output.optional_flag(status.viewer_can_reopen);
    output.optional(status.repository.as_ref(), |output, repository| {
        output.0.extend_from_slice(&[
            u8::from(repository.merge_commit_allowed),
            u8::from(repository.squash_merge_allowed),
            u8::from(repository.rebase_merge_allowed),
            u8::from(repository.auto_merge_allowed),
        ]);
        output.optional_text(repository.viewer_permission.as_deref())
    })?;
    output.auto_merge(status.auto_merge_method);
    (output.0.len() <= MAX_BODY).then_some(output.0)
}

pub(super) fn merge(update: &MergeUpdate) -> Option<Vec<u8>> {
    let mut output = Output::default();
    output.text(&update.id)?;
    output.text(&update.state)?;
    output.auto_merge(update.auto_merge_method);
    (output.0.len() <= MAX_BODY).then_some(output.0)
}

pub(super) fn text_update(update: &TextUpdate) -> Option<Vec<u8>> {
    let mut output = Output::default();
    match update {
        TextUpdate::Description {
            id,
            body,
            body_html,
        } => {
            output.text(id)?;
            output.text(body)?;
            output.text(body_html)?;
        }
        TextUpdate::Text {
            id,
            title,
            body,
            body_html,
        } => {
            output.text(id)?;
            output.text(title)?;
            output.text(body)?;
            output.text(body_html)?;
        }
    }
    (output.0.len() <= MAX_BODY).then_some(output.0)
}

pub(super) fn reviewers(update: &ReviewersUpdate) -> Option<Vec<u8>> {
    let mut output = Output::default();
    output.text(&update.id)?;
    let connection = &update.review_requests;
    output.0.push(u8::from(connection.page_info.has_next_page));
    output.optional_text(connection.page_info.end_cursor.as_deref())?;
    output
        .0
        .extend_from_slice(&u32::try_from(connection.nodes.len()).ok()?.to_be_bytes());
    for request in &connection.nodes {
        output.text(&request.id)?;
        if request.is_team {
            output.0.push(1);
        } else if let Some(reviewer) = &request.requested_reviewer {
            output.0.push(2);
            output.text(&reviewer.id)?;
            output.text(&reviewer.actor.login)?;
            output.optional_text(reviewer.name.as_deref())?;
            output.optional_text(reviewer.actor.avatar_url.as_deref())?;
            output.optional_text(reviewer.actor.url.as_deref())?;
        } else {
            output.0.push(0);
        }
    }
    (output.0.len() <= MAX_BODY).then_some(output.0)
}

pub(super) fn resolution(update: &ThreadResolutionUpdate) -> Option<Vec<u8>> {
    let mut output = Output::default();
    output.text(&update.id)?;
    output.0.extend_from_slice(&[
        u8::from(update.is_resolved),
        u8::from(update.viewer_can_resolve),
        u8::from(update.viewer_can_unresolve),
    ]);
    (output.0.len() <= MAX_BODY).then_some(output.0)
}

pub(super) fn reaction(update: &ReactionUpdate) -> Option<Vec<u8>> {
    let mut output = Output::default();
    output.text(&update.id)?;
    output.0.push(u8::from(update.viewer_can_react));
    output.reaction_groups(&update.reaction_groups)?;
    (output.0.len() <= MAX_BODY).then_some(output.0)
}

const REACTION_CONTENTS: [ViewerReactionContent; 8] = [
    ViewerReactionContent::ThumbsUp,
    ViewerReactionContent::ThumbsDown,
    ViewerReactionContent::Laugh,
    ViewerReactionContent::Hooray,
    ViewerReactionContent::Confused,
    ViewerReactionContent::Heart,
    ViewerReactionContent::Rocket,
    ViewerReactionContent::Eyes,
];

fn reaction_content(code: u8) -> Option<ViewerReactionContent> {
    REACTION_CONTENTS.get(usize::from(code)).copied()
}

fn lifecycle_state(code: u8) -> Option<ViewerLifecycleState> {
    match code {
        0 => Some(ViewerLifecycleState::Open),
        1 => Some(ViewerLifecycleState::Closed),
        2 => Some(ViewerLifecycleState::Merged),
        _ => None,
    }
}

#[derive(Default)]
struct Output(Vec<u8>);

impl Output {
    fn text(&mut self, value: &str) -> Option<()> {
        self.0
            .extend_from_slice(&u32::try_from(value.len()).ok()?.to_be_bytes());
        self.0.extend_from_slice(value.as_bytes());
        Some(())
    }

    fn date(&mut self, value: SystemTime) -> Option<()> {
        self.0
            .extend_from_slice(&settings::dashboard_time_bytes(value)?);
        Some(())
    }

    fn optional_text(&mut self, value: Option<&str>) -> Option<()> {
        self.optional(value, Self::text)
    }

    fn reaction_groups(&mut self, groups: &[ViewerReaction]) -> Option<()> {
        self.0.push(u8::try_from(groups.len()).ok()?);
        for group in groups {
            let content = REACTION_CONTENTS
                .iter()
                .position(|content| *content == group.content)?;
            self.0.push(u8::try_from(content).ok()?);
            self.0.push(u8::from(group.viewer_has_reacted));
            self.0.extend_from_slice(&group.total_count.to_be_bytes());
        }
        Some(())
    }

    fn auto_merge(&mut self, value: Option<ViewerMergeMethod>) {
        self.0.push(match value {
            None => 0,
            Some(ViewerMergeMethod::Merge) => 1,
            Some(ViewerMergeMethod::Squash) => 2,
            Some(ViewerMergeMethod::Rebase) => 3,
        });
    }

    fn optional_flag(&mut self, value: Option<bool>) {
        self.0.push(value.map_or(0, |flag| 1 + u8::from(flag)));
    }

    fn optional<T>(
        &mut self,
        value: Option<T>,
        encode: impl FnOnce(&mut Self, T) -> Option<()>,
    ) -> Option<()> {
        self.0.push(u8::from(value.is_some()));
        if let Some(value) = value {
            encode(self, value)?;
        }
        Some(())
    }
}
