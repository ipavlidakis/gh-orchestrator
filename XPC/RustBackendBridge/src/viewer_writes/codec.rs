use super::super::{MAX_BODY, dashboard::Input, settings};
use gh_rust_github_core::dashboard::DashboardGeneration;
use gh_rust_github_core::reads::SessionIdentity;
use gh_rust_github_core::viewer::{
    DiffRevision, ViewerComment, ViewerCommentKind, ViewerCommentTarget, ViewerCommentVersion,
    ViewerReactionContent,
};
use gh_rust_github_core::viewer_writes::{CommentEditCommand, FileViewedCommand};
use std::time::SystemTime;

pub(super) enum Operation<'a> {
    File(FileViewedCommand),
    Edit(CommentEditCommand<'a>),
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
    output.optional(comment.reaction_groups.as_ref(), |output, groups| {
        output.0.push(u8::try_from(groups.len()).ok()?);
        for group in groups {
            output.0.push(match group.content {
                ViewerReactionContent::ThumbsUp => 0,
                ViewerReactionContent::ThumbsDown => 1,
                ViewerReactionContent::Laugh => 2,
                ViewerReactionContent::Hooray => 3,
                ViewerReactionContent::Confused => 4,
                ViewerReactionContent::Heart => 5,
                ViewerReactionContent::Rocket => 6,
                ViewerReactionContent::Eyes => 7,
            });
            output.0.push(u8::from(group.viewer_has_reacted));
            output.0.extend_from_slice(&group.total_count.to_be_bytes());
        }
        Some(())
    })?;
    (output.0.len() <= MAX_BODY).then_some(output.0)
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
