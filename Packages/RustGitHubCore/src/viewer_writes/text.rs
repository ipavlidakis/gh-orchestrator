mod description;

use super::summary::SummaryFailure;
use super::{
    MutationFailure, ViewerAuthority, ViewerWriteAdmissionError, ViewerWritePost,
    ViewerWriteRejection, ViewerWriteScope, ViewerWrites, graphql_body, mutation_envelope,
};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, append_json_string};
use crate::reads::{
    Clock, Completion, Origin, ReadCoordinator, Response, Subscription, Transport, TransportFailure,
};
use crate::viewer::{ViewerEndpoints, ViewerReadError, ViewerSummary};
use std::borrow::Cow;

/// A change to the title and description, or to one editable Markdown task.
pub enum TextChange {
    DescriptionTask {
        /// UTF-16 offset of the task marker in the original description.
        offset: i64,
        checked: bool,
        expected_body: String,
    },
    Text {
        title: String,
        body: String,
        expected_title: String,
        expected_body: String,
    },
}

/// A text or checkbox command carrying its original private wire ID.
pub struct TextCommand {
    pub id: u128,
    pub change: TextChange,
}

/// A text command rejected before any mutation was submitted.
#[derive(Debug, Eq, PartialEq)]
pub enum TextFailure {
    Admission(ViewerWriteAdmissionError),
    EmptyTitle,
    Unavailable,
    InvalidTaskOffset,
    StaleText,
    UnexpectedCompletion,
    Read(ViewerReadError),
}

/// The private write preflight and targeted cancellation results. Deliver
/// cancellations to their original callers even when the new read cannot start.
pub struct TextAdmission {
    pub preflight: Result<TextPreflight, TextFailure>,
    pub invalidated: Vec<Completion>,
}

pub struct TextPreflight {
    viewer: ViewerAuthority,
    command: TextCommand,
    origin: Origin,
    graphql_target: String,
    subscription: Subscription,
}

/// GitHub already has the desired text and rendered HTML, or the transport
/// received a single write.
pub enum TextDispatch {
    AlreadyApplied(TextUpdate),
    Submitted(TextSubmission),
}

pub struct TextSubmission {
    viewer: ViewerAuthority,
    command_id: u128,
    node_id: String,
    includes_title: bool,
}

/// The typed Markdown and HTML returned by GitHub.
#[derive(Debug, Eq, PartialEq)]
pub enum TextUpdate {
    Description {
        id: String,
        body: String,
        body_html: String,
    },
    Text {
        id: String,
        title: String,
        body: String,
        body_html: String,
    },
}

/// A confirmed update, a definite denial, or the original uncertain command.
/// An uncertain result leaves the draft and summary refresh to the frontend.
#[derive(Debug, Eq, PartialEq)]
pub enum TextOutcome {
    Confirmed(TextUpdate),
    Rejected(ViewerWriteRejection),
    Uncertain { command_id: u128 },
}

struct Edit<'a> {
    expected_title: Option<&'a str>,
    expected_body: &'a str,
    title: Option<&'a str>,
    body: Cow<'a, str>,
}

impl TextChange {
    fn edit(&self) -> Result<Edit<'_>, TextFailure> {
        match self {
            Self::DescriptionTask {
                offset,
                checked,
                expected_body,
            } => {
                let body = description::set_task(expected_body, *offset, *checked)
                    .ok_or(TextFailure::InvalidTaskOffset)?;
                Ok(Edit {
                    expected_title: None,
                    expected_body,
                    title: None,
                    body,
                })
            }
            Self::Text {
                title,
                body,
                expected_title,
                expected_body,
            } => Ok(Edit {
                expected_title: Some(expected_title),
                expected_body,
                title: Some(title),
                body: Cow::Borrowed(body),
            }),
        }
    }
}

impl Edit<'_> {
    fn already_applied(&self, current: &ViewerSummary) -> bool {
        self.title
            .is_none_or(|title| title == current.title.as_str())
            && self.body.as_ref() == current.body.as_str()
    }

    fn matches_baseline(&self, current: &ViewerSummary) -> bool {
        self.expected_title
            .is_none_or(|title| title == current.title.as_str())
            && self.expected_body == current.body.as_str()
    }
}

impl ViewerWrites {
    /// Reserves a text write and fetches the canonical fresh summary privately.
    pub fn begin_text_edit(
        &mut self,
        command: TextCommand,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> TextAdmission {
        let mut invalidated = Vec::new();
        let preflight = (|| {
            let viewer = self
                .check_command(command.id, &mut context, reads)
                .map_err(TextFailure::Admission)?;
            if let TextChange::Text { title, .. } = &command.change
                && title.chars().all(|character| {
                    character.is_whitespace() || description::is_whitespace(character)
                })
            {
                return Err(TextFailure::EmptyTitle);
            }
            self.commands.insert(command.id);
            let fresh = viewer.subscribe_write_summary(endpoints, reads);
            invalidated = fresh.invalidated;
            let subscription = fresh.subscription.map_err(TextFailure::Read)?;
            Ok(TextPreflight {
                viewer,
                command,
                subscription,
                origin: endpoints.graphql_origin.clone(),
                graphql_target: endpoints.graphql_target.clone(),
            })
        })();
        TextAdmission {
            preflight,
            invalidated,
        }
    }
}

impl TextPreflight {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Verifies fresh permission and the original bytewise baseline before
    /// sending one POST. A matching existing result includes the server HTML.
    pub fn submit(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<TextDispatch, TextFailure> {
        self.viewer
            .check(&mut context, reads)
            .map_err(TextFailure::Admission)?;
        let current = self
            .viewer
            .complete_write_summary(self.subscription, completion, fields)
            .map_err(|error| match error {
                SummaryFailure::UnexpectedCompletion => TextFailure::UnexpectedCompletion,
                SummaryFailure::Read(error) => TextFailure::Read(error),
            })?;
        let Some(node_id) = current
            .id
            .as_ref()
            .filter(|_| current.viewer_can_update == Some(true))
        else {
            return Err(TextFailure::Unavailable);
        };
        let edit = self.command.change.edit()?;
        if edit.already_applied(&current)
            && let Some(html) = current.body_html
        {
            let title = edit.title.map(|_| current.title);
            return Ok(TextDispatch::AlreadyApplied(update(
                node_id.clone(),
                title,
                current.body,
                html,
            )));
        }
        if !edit.matches_baseline(&current) {
            return Err(TextFailure::StaleText);
        }
        let post = mutation_request(&self, node_id, &edit);
        let submission = TextSubmission {
            viewer: self.viewer,
            command_id: self.command.id,
            node_id: node_id.clone(),
            includes_title: edit.title.is_some(),
        };
        send(post);
        Ok(TextDispatch::Submitted(submission))
    }
}

impl TextSubmission {
    /// Confirms only the original node on its live viewer. Ambiguous replies
    /// complete the command as uncertain so the app retains its existing draft
    /// and revalidation flow.
    pub fn finish(
        self,
        response: Result<Response, TransportFailure>,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> TextOutcome {
        let uncertain = TextOutcome::Uncertain {
            command_id: self.command_id,
        };
        if self.viewer.check(&mut context, reads).is_err() {
            return uncertain;
        }
        match mutation_envelope(response) {
            Ok(envelope) => decode_update(&envelope, &self.node_id, self.includes_title)
                .map_or(uncertain, TextOutcome::Confirmed),
            Err(MutationFailure::Rejected(error)) => TextOutcome::Rejected(error),
            Err(MutationFailure::Uncertain) => uncertain,
        }
    }
}

fn update(id: String, title: Option<String>, body: String, body_html: String) -> TextUpdate {
    match title {
        Some(title) => TextUpdate::Text {
            id,
            title,
            body,
            body_html,
        },
        None => TextUpdate::Description {
            id,
            body,
            body_html,
        },
    }
}

fn decode_update(envelope: &Value, id: &str, includes_title: bool) -> Option<TextUpdate> {
    let node = envelope
        .get("data")?
        .get("updatePullRequest")?
        .get("pullRequest")?;
    if node.get("id")?.as_str()? != id {
        return None;
    }
    let title = if includes_title {
        Some(node.get("title")?.as_str()?.into())
    } else {
        None
    };
    Some(update(
        id.into(),
        title,
        node.get("body")?.as_str()?.into(),
        node.get("bodyHTML")?.as_str()?.into(),
    ))
}

fn mutation_request(preflight: &TextPreflight, node_id: &str, edit: &Edit<'_>) -> ViewerWritePost {
    let (operation, query) = if edit.title.is_some() {
        (
            "updatePullRequestText",
            "mutation PRText($id: ID!, $title: String!, $body: String!) {\n  updatePullRequest(input: {pullRequestId: $id, title: $title, body: $body}) {\n    pullRequest { id title body bodyHTML }\n  }\n}",
        )
    } else {
        (
            "setPullRequestDescriptionTask",
            "mutation PRDescriptionTask($id: ID!, $body: String!) {\n  updatePullRequest(input: {pullRequestId: $id, body: $body}) {\n    pullRequest { id body bodyHTML }\n  }\n}",
        )
    };
    let mut body = graphql_body(query);
    body.push_str("\"body\":");
    append_json_string(&mut body, &edit.body);
    body.push_str(",\"id\":");
    append_json_string(&mut body, node_id);
    if let Some(title) = edit.title {
        body.push_str(",\"title\":");
        append_json_string(&mut body, title);
    }
    body.push_str("}}");
    ViewerWritePost {
        command_id: preflight.command.id,
        scope: preflight.viewer.scope,
        origin: preflight.origin.clone(),
        target: preflight.graphql_target.clone(),
        operation,
        body: body.into_bytes(),
    }
}
