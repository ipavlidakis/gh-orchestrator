//! Signed fixture composition of the viewer-write core with the shared reads and
//! a single-use physical mutation task. The bridge never retries mutation effects.
mod codec;
mod creation;

use super::dashboard::Input;
use super::settings::Callbacks;
use super::{Bridge, Command, Event, FULL, INVALID, MAX_BODY, OK, Outgoing, STALE, Scope};
use gh_rust_github_core::dashboard::DashboardGeneration;
use gh_rust_github_core::dashboard_details::DashboardScope;
use gh_rust_github_core::reads::{
    Completion, Origin, Partition, ReadError, ReadKind, Subscription, TransportFailure,
};
use gh_rust_github_core::viewer::{ViewerEndpoints, ViewerError, ViewerReadError};
use gh_rust_github_core::viewer_writes::{
    CommentEditDispatch, CommentEditFailure, CommentEditNext, CommentEditOutcome,
    CommentEditPreflight, CommentEditReadback, CommentEditSubmission, ConversationAction,
    ConversationCommand, ConversationFailure, ConversationOutcome, ConversationSubmission,
    ConversationUpdate, DeleteCommentPreflight, DiffCommentLocation, FileViewedGraphQlCode,
    FileViewedGraphQlFailure, FileViewedGraphQlReason, FileViewedOutcome, FileViewedPreflight,
    FileViewedPreflightError, FileViewedSubmission, LifecycleDispatch, LifecycleFailure,
    LifecycleNext, LifecycleOutcome, LifecyclePreflight, LifecycleReadback, LifecycleSubmission,
    MergeDispatch, MergeFailure, MergeNext, MergeOutcome, MergePreflight, MergeReadback,
    MergeSubmission, MetadataDispatch, MetadataFailure, MetadataNext, MetadataOutcome,
    MetadataPreflight, MetadataReadback, MetadataSubmission, ReviewersDispatch, ReviewersFailure,
    ReviewersOutcome, ReviewersPreflight, ReviewersSubmission, TextDispatch, TextFailure,
    TextOutcome, TextPreflight, TextSubmission, ViewerWriteAdmissionError, ViewerWritePost,
    ViewerWriteRejection, ViewerWriteScope, ViewerWrites,
};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use creation::LineAttempt;
pub(super) use creation::LineAttempts;
use gh_rust_github_core::viewer_writes::{
    CommentConfirmationRead, CommentCreateCommand, CommentCreateOutcome, CommentCreateSubmission,
    CommentCreateTarget, LineCommentPreflight, LineCommentSubmission, LineConfirmationRead,
    ReviewAnnotationsRead, ReviewConfirmation, ReviewConfirmationNext, ReviewOutcome,
    ReviewPreflight, ReviewRecentRead, ReviewSubmission,
};

pub(super) const INSTALL_FLAG: u64 = 32_768;
pub(super) const SUBMIT: u32 = 35;
pub(super) const POST_STARTED: u32 = 36;
pub(super) const COMPLETE: u32 = 37;
const START: u32 = 10;
const DIRECT: u64 = 1 << 62;
const MAX_WRITES: usize = 4;

const UNCERTAIN: u32 = 41;
const ALREADY_SUBMITTED: u32 = 42;
const CAPACITY: u32 = 43;
const UNAVAILABLE_COMMENT: u32 = 44;
const STALE_COMMENT: u32 = 45;
const EMPTY_COMMENT: u32 = 46;
const STALE_LIFECYCLE: u32 = 47;
const UNAVAILABLE_LIFECYCLE: u32 = 48;
const STALE_METADATA: u32 = 50;
const UNAVAILABLE_METADATA: u32 = 51;
const REFUSED_MERGE: u32 = 53;

#[derive(Default)]
pub(super) struct Driver {
    ledger: Option<(DashboardGeneration, ViewerWrites)>,
    jobs: Vec<Job>,
}

#[derive(Clone, Copy)]
struct Owner {
    scope: Scope,
    generation: DashboardGeneration,
    binding: u64,
    token: u64,
    command: u128,
}

struct Job {
    owner: Owner,
    stage: Stage,
}

enum Stage {
    Read(Read),
    Post {
        effect: u64,
        started: bool,
        mutation: Mutation,
    },
}

enum Read {
    File(FileViewedPreflight),
    Edit(CommentEditPreflight),
    EditReadback(CommentEditReadback),
    Lifecycle(LifecyclePreflight),
    LifecycleReadback(LifecycleReadback),
    Merge(MergePreflight),
    MergeReadback(MergeReadback),
    Text(TextPreflight),
    Reviewers(ReviewersPreflight),
    Metadata(MetadataPreflight),
    MetadataReadback(MetadataReadback),
    Delete(DeleteCommentPreflight),
    Line(LineCommentPreflight, LineAttempt),
    Review(ReviewPreflight),
    ConfirmComment(CommentConfirmationRead),
    ConfirmLine(LineConfirmationRead),
    ConfirmReview(ReviewRecentRead),
    ConfirmAnnotations(ReviewAnnotationsRead),
}

impl Read {
    fn subscription(&self) -> Subscription {
        match self {
            Self::File(read) => read.subscription(),
            Self::Edit(read) => read.subscription(),
            Self::EditReadback(read) => read.subscription(),
            Self::Lifecycle(read) => read.subscription(),
            Self::LifecycleReadback(read) => read.subscription(),
            Self::Merge(read) => read.subscription(),
            Self::MergeReadback(read) => read.subscription(),
            Self::Text(read) => read.subscription(),
            Self::Reviewers(read) => read.subscription(),
            Self::Metadata(read) => read.subscription(),
            Self::MetadataReadback(read) => read.subscription(),
            Self::Delete(read) => read.subscription(),
            Self::Line(read, _) => read.subscription(),
            Self::Review(read) => read.subscription(),
            Self::ConfirmComment(read) => read.subscription(),
            Self::ConfirmLine(read) => read.subscription(),
            Self::ConfirmReview(read) => read.subscription(),
            Self::ConfirmAnnotations(read) => read.subscription(),
        }
    }

    fn after_start(&self) -> bool {
        matches!(
            self,
            Self::EditReadback(_)
                | Self::LifecycleReadback(_)
                | Self::MergeReadback(_)
                | Self::MetadataReadback(_)
        )
    }
}

enum Mutation {
    File(FileViewedSubmission),
    Edit(CommentEditSubmission),
    Lifecycle(LifecycleSubmission),
    Merge(MergeSubmission),
    Text(TextSubmission),
    Reviewers(ReviewersSubmission),
    Metadata(MetadataSubmission),
    Conversation(ConversationSubmission),
    Create(CommentCreateSubmission),
    Line(LineCommentSubmission, Option<LineAttempt>),
    Review(ReviewSubmission),
}

enum Failed {
    Code(u32),
    Read(ViewerReadError),
    Rejected(ViewerWriteRejection),
    ReviewRejected(u64),
    FileViewedPreflightGraphQl(FileViewedGraphQlFailure),
    FileViewedPostGraphQl(FileViewedGraphQlFailure, Option<Arc<[u8]>>),
}

// The value paired with GH_BRIDGE_VIEWER_GRAPHQL_REJECTED in the Swift runtime:
// the reason in the low byte, the code in the next, then 1 for a started POST.
fn viewed_graph_ql_value(failure: FileViewedGraphQlFailure, posted: bool) -> u64 {
    let reason = match failure.reason {
        FileViewedGraphQlReason::AccessDenied => 1,
        FileViewedGraphQlReason::TargetUnavailable => 2,
        FileViewedGraphQlReason::Rejected => 3,
        FileViewedGraphQlReason::OAuthAppRestricted => 4,
        FileViewedGraphQlReason::SamlRequired => 5,
        FileViewedGraphQlReason::IpNotAllowed => 6,
    };
    let code = match failure.code {
        None => 0,
        Some(FileViewedGraphQlCode::Forbidden) => 1,
        Some(FileViewedGraphQlCode::Unauthorized) => 2,
        Some(FileViewedGraphQlCode::InsufficientScopes) => 3,
        Some(FileViewedGraphQlCode::NotFound) => 4,
        Some(FileViewedGraphQlCode::Unprocessable) => 5,
    };
    reason | code << 8 | u64::from(posted) << 16
}

impl From<ViewerWriteAdmissionError> for Failed {
    fn from(error: ViewerWriteAdmissionError) -> Self {
        Self::Code(match error {
            ViewerWriteAdmissionError::DuplicateCommand => ALREADY_SUBMITTED,
            ViewerWriteAdmissionError::CapacityExceeded => CAPACITY,
            ViewerWriteAdmissionError::StaleViewer(_) => 9,
        })
    }
}

impl From<FileViewedPreflightError> for Failed {
    fn from(error: FileViewedPreflightError) -> Self {
        match error {
            FileViewedPreflightError::DuplicateCommand => Self::Code(ALREADY_SUBMITTED),
            FileViewedPreflightError::CapacityExceeded => Self::Code(CAPACITY),
            FileViewedPreflightError::StaleViewer(error) => Self::Read(error.into()),
            FileViewedPreflightError::TargetChanged => {
                Self::Read(ViewerError::DiffRevisionChanged.into())
            }
            FileViewedPreflightError::Read(error) => Self::Read(ViewerReadError::Read(error)),
            FileViewedPreflightError::GraphQlRejected(reason) => {
                Self::FileViewedPreflightGraphQl(reason)
            }
            _ => Self::Code(8),
        }
    }
}

impl From<CommentEditFailure> for Failed {
    fn from(error: CommentEditFailure) -> Self {
        match error {
            CommentEditFailure::Admission(error) => error.into(),
            CommentEditFailure::EmptyComment => Self::Code(EMPTY_COMMENT),
            CommentEditFailure::UnavailableComment => Self::Code(UNAVAILABLE_COMMENT),
            CommentEditFailure::StaleComment => Self::Code(STALE_COMMENT),
            CommentEditFailure::Read(error) => Self::Read(error),
            CommentEditFailure::UnexpectedCompletion => Self::Code(8),
        }
    }
}

impl From<LifecycleFailure> for Failed {
    fn from(error: LifecycleFailure) -> Self {
        match error {
            LifecycleFailure::Admission(error) => error.into(),
            LifecycleFailure::StaleLifecycle => Self::Code(STALE_LIFECYCLE),
            LifecycleFailure::UnavailableLifecycle => Self::Code(UNAVAILABLE_LIFECYCLE),
            LifecycleFailure::Read(error) => Self::Read(error),
            LifecycleFailure::UnexpectedCompletion => Self::Code(8),
        }
    }
}

impl From<MergeFailure> for Failed {
    fn from(error: MergeFailure) -> Self {
        match error {
            MergeFailure::Admission(error) => error.into(),
            MergeFailure::Read(error) => Self::Read(error),
            MergeFailure::ReviewedRevisionChanged | MergeFailure::Unavailable => {
                Self::Code(REFUSED_MERGE)
            }
            MergeFailure::UnexpectedCompletion => Self::Code(8),
        }
    }
}

impl From<TextFailure> for Failed {
    fn from(error: TextFailure) -> Self {
        match error {
            TextFailure::Admission(error) => error.into(),
            TextFailure::Read(error) => Self::Read(error),
            TextFailure::EmptyTitle
            | TextFailure::Unavailable
            | TextFailure::InvalidTaskOffset
            | TextFailure::StaleText
            | TextFailure::UnexpectedCompletion => Self::Code(8),
        }
    }
}

impl From<ReviewersFailure> for Failed {
    fn from(error: ReviewersFailure) -> Self {
        match error {
            ReviewersFailure::Admission(error) => error.into(),
            ReviewersFailure::Read(error) => Self::Read(error),
            ReviewersFailure::InvalidSelection
            | ReviewersFailure::Unavailable
            | ReviewersFailure::UnexpectedCompletion => Self::Code(8),
        }
    }
}

impl From<MetadataFailure> for Failed {
    fn from(error: MetadataFailure) -> Self {
        match error {
            MetadataFailure::Admission(error) => error.into(),
            MetadataFailure::Read(error) => Self::Read(error),
            MetadataFailure::Stale => Self::Code(STALE_METADATA),
            MetadataFailure::Unavailable => Self::Code(UNAVAILABLE_METADATA),
            MetadataFailure::InvalidSelection | MetadataFailure::UnexpectedCompletion => {
                Self::Code(8)
            }
        }
    }
}

impl From<ConversationFailure> for Failed {
    fn from(error: ConversationFailure) -> Self {
        match error {
            ConversationFailure::Admission(error) => error.into(),
            ConversationFailure::Read(error) => Self::Read(error),
            ConversationFailure::TargetChanged => Self::Code(10),
            ConversationFailure::DeleteUnavailable | ConversationFailure::UnexpectedCompletion => {
                Self::Code(8)
            }
        }
    }
}

impl Bridge {
    pub(super) fn submit_viewer_write(
        &mut self,
        command: &Command,
        bytes: &[u8],
        callbacks: Callbacks,
    ) -> u32 {
        let scope = command.scope;
        if command.token == 0 || command.token >= DIRECT || self.wire.borrow().scope != Some(scope)
        {
            return STALE;
        }
        let mut input = Input(bytes);
        let Some(binding) = self.viewer_key(&mut input) else {
            return STALE;
        };
        let Some((generation, id, operation)) =
            codec::decode(command.code, input.0, scope.credential().session)
        else {
            return INVALID;
        };
        let driver = self.viewer_writes.as_mut().expect("enabled viewer writes");
        if driver.jobs.len() >= MAX_WRITES
            || driver
                .jobs
                .iter()
                .any(|job| job.owner.token == command.token)
        {
            return FULL;
        }
        let Some(bound) = self
            .viewers
            .get_mut(&binding)
            .filter(|bound| bound.scope == scope)
        else {
            return STALE;
        };
        if generation != bound.generation {
            return STALE;
        }
        let owner = Owner {
            scope,
            generation,
            binding: bound.id,
            token: command.token,
            command: id,
        };
        self.state.entered += 1;
        let context = ViewerWriteScope {
            viewer_id: u128::from(bound.id),
            viewer: &mut bound.reads,
            dashboard: DashboardScope {
                catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                generation,
            },
        };
        let ledger = &mut driver.ledger;
        if ledger
            .as_ref()
            .is_none_or(|(current, _)| *current != generation)
        {
            *ledger = Some((generation, ViewerWrites::new(generation)));
        }
        let writes = &mut ledger.as_mut().expect("viewer generation").1;
        let endpoints = endpoints(self.origin.clone());
        let (preflight, invalidated) = match operation {
            codec::Operation::File(file) => {
                let result = writes.begin(file, context, &endpoints, &mut self.coordinator);
                (
                    result.preflight.map(Read::File).map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::Edit(edit) => {
                let result =
                    writes.begin_comment_edit(edit, context, &endpoints, &mut self.coordinator);
                (
                    result.preflight.map(Read::Edit).map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::Lifecycle(lifecycle) => {
                let result =
                    writes.begin_lifecycle(lifecycle, context, &endpoints, &mut self.coordinator);
                (
                    result.preflight.map(Read::Lifecycle).map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::Merge(merge) => {
                let result = writes.begin_merge(merge, context, &endpoints, &mut self.coordinator);
                (
                    result.preflight.map(Read::Merge).map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::Text(text) => {
                let result =
                    writes.begin_text_edit(text, context, &endpoints, &mut self.coordinator);
                (
                    result.preflight.map(Read::Text).map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::Reviewers(reviewers) => {
                let platform = callbacks.operation(owner.token);
                let result = writes.begin_reviewers(
                    reviewers,
                    context,
                    &endpoints,
                    &mut self.coordinator,
                    &|id| platform.viewer_identity(id),
                );
                let preflight = if platform.conversion_failed() {
                    if let Ok(read) = result.preflight {
                        let _ = self.coordinator.cancel(read.subscription());
                    }
                    Err(Failed::Code(8))
                } else {
                    result.preflight.map(Read::Reviewers).map_err(Failed::from)
                };
                (preflight, result.invalidated)
            }
            codec::Operation::Metadata(metadata) => {
                let result =
                    writes.begin_metadata(metadata, context, &endpoints, &mut self.coordinator);
                (
                    result.preflight.map(Read::Metadata).map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::Delete(delete) => {
                let result =
                    writes.begin_delete_comment(delete, context, &endpoints, &mut self.coordinator);
                (
                    result.preflight.map(Read::Delete).map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::Create {
                target,
                reply,
                body,
            } => {
                let target = if reply {
                    let Some(thread) = context.viewer.conversation_thread(&target) else {
                        self.viewer_write_code(owner, 10);
                        return OK;
                    };
                    CommentCreateTarget::Thread(thread)
                } else {
                    CommentCreateTarget::PullRequest(target)
                };
                let mut post = None;
                let mutation = writes
                    .submit_new_comment(
                        CommentCreateCommand { id, target, body },
                        context,
                        &endpoints,
                        &mut self.coordinator,
                        |outgoing| post = Some(outgoing),
                    )
                    .map(Mutation::Create)
                    .map_err(Failed::from);
                self.route_viewer_write_post(owner, command, mutation, post);
                return OK;
            }
            codec::Operation::DiffComment(line) => {
                let attempt = LineAttempt::new(&line);
                let result =
                    writes.begin_diff_comment(line, context, &endpoints, &mut self.coordinator);
                (
                    result
                        .preflight
                        .map(|read| Read::Line(read, attempt))
                        .map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::Review(review) => {
                let result =
                    writes.begin_review(review, context, &endpoints, &mut self.coordinator);
                (
                    result.preflight.map(Read::Review).map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::ConfirmComment(thread, confirmation) => {
                let thread = match thread {
                    Some(id) => {
                        let Some(thread) = context.viewer.conversation_thread(&id) else {
                            self.viewer_write_code(owner, 10);
                            return OK;
                        };
                        Some(thread)
                    }
                    None => None,
                };
                let result = writes.begin_comment_confirmation(
                    thread,
                    confirmation,
                    context,
                    &endpoints,
                    &mut self.coordinator,
                );
                (
                    result.read.map(Read::ConfirmComment).map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::ConfirmDiffComment(selection, confirmation) => {
                let Some(expected) = bound.line_attempts.revision(
                    &selection,
                    &confirmation.body,
                    confirmation.started,
                ) else {
                    self.viewer_write_code(owner, 0);
                    return OK;
                };
                let result = writes.begin_diff_confirmation(
                    selection,
                    expected,
                    confirmation,
                    context,
                    &endpoints,
                    &mut self.coordinator,
                );
                (
                    result.read.map(Read::ConfirmLine).map_err(Failed::from),
                    result.invalidated,
                )
            }
            codec::Operation::ConfirmReview(attempt) => {
                let next = writes.begin_review_confirmation(
                    attempt,
                    context,
                    &endpoints,
                    &mut self.coordinator,
                );
                self.finish_review_confirmation(owner, command, next, callbacks);
                return OK;
            }
            codec::Operation::Conversation(action) => {
                let action = match action {
                    codec::Conversation::Resolve {
                        thread_id,
                        resolved,
                    } => {
                        let Some(thread) = context.viewer.conversation_thread(&thread_id) else {
                            self.viewer_write_code(owner, 10);
                            return OK;
                        };
                        ConversationAction::Resolution { thread, resolved }
                    }
                    codec::Conversation::React {
                        subject_id,
                        content,
                        added,
                    } => ConversationAction::Reaction {
                        subject_id,
                        content,
                        added,
                    },
                };
                let mut post = None;
                let mutation = writes
                    .submit_conversation_action(
                        ConversationCommand { id, action },
                        context,
                        &endpoints,
                        &mut self.coordinator,
                        |outgoing| post = Some(outgoing),
                    )
                    .map(Mutation::Conversation)
                    .map_err(Failed::from);
                self.route_viewer_write_post(owner, command, mutation, post);
                return OK;
            }
        };
        self.finish(invalidated, command, false, Some(callbacks));
        match preflight {
            Ok(read) => self.queue_viewer_write(owner, Stage::Read(read)),
            Err(error) => self.viewer_write_failure(owner, command, error, false),
        }
        OK
    }

    pub(super) fn finish_viewer_write_read(
        &mut self,
        completion: &Completion,
        command: &Command,
        overflow: bool,
        callbacks: Callbacks,
    ) {
        let driver = self.viewer_writes.as_mut().expect("enabled viewer writes");
        let Some(index) = driver.jobs.iter().position(|job| {
            matches!(&job.stage, Stage::Read(read) if read.subscription() == completion.subscription)
        }) else { return };
        let Job {
            owner,
            stage: Stage::Read(read),
        } = driver.jobs.swap_remove(index)
        else {
            unreachable!()
        };
        let Some(bound) = self
            .viewers
            .get_mut(&owner.binding)
            .filter(|bound| bound.scope == owner.scope)
        else {
            return self.viewer_write_code(owner, if read.after_start() { UNCERTAIN } else { 1 });
        };
        if matches!(completion.result, Err(ReadError::Cancelled)) || overflow {
            bound
                .reads
                .cancel_conversation(completion.subscription, &mut self.coordinator);
            let code = if read.after_start() {
                UNCERTAIN
            } else if overflow {
                4
            } else {
                1
            };
            return self.viewer_write_code(owner, code);
        }
        let context = ViewerWriteScope {
            viewer_id: u128::from(bound.id),
            viewer: &mut bound.reads,
            dashboard: DashboardScope {
                catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                generation: owner.generation,
            },
        };
        let platform = callbacks.operation(owner.token);
        let completion = Completion {
            subscription: completion.subscription,
            scope: completion.scope,
            result: completion.result.clone(),
        };
        let mut post = None;
        let mutation = match read {
            Read::File(read) => read
                .submit(completion, context, &mut self.coordinator, |outgoing| {
                    post = Some(outgoing)
                })
                .map(Mutation::File)
                .map_err(Failed::from),
            Read::Edit(read) => match read.submit(
                completion,
                context,
                &mut self.coordinator,
                &platform,
                |outgoing| post = Some(outgoing),
            ) {
                Ok(CommentEditDispatch::Submitted(submission)) => Ok(Mutation::Edit(submission)),
                Ok(CommentEditDispatch::AlreadyApplied(comment)) => {
                    return self.viewer_write_payload(owner, codec::comment(&comment), false);
                }
                Err(error) => Err(error.into()),
            },
            Read::EditReadback(read) => {
                let outcome = read.finish(completion, context, &mut self.coordinator, &platform);
                return self.finish_viewer_edit(owner, command, outcome);
            }
            Read::Lifecycle(read) => match read.submit(
                completion,
                context,
                &mut self.coordinator,
                &platform,
                |outgoing| post = Some(outgoing),
            ) {
                Ok(LifecycleDispatch::Submitted(submission)) => Ok(Mutation::Lifecycle(submission)),
                Ok(LifecycleDispatch::AlreadyApplied(status)) => {
                    return self.viewer_write_payload(owner, codec::lifecycle(&status), false);
                }
                Err(error) => Err(error.into()),
            },
            Read::LifecycleReadback(read) => {
                let outcome = read.finish(completion, context, &mut self.coordinator, &platform);
                return self.finish_viewer_lifecycle(owner, command, outcome);
            }
            Read::Merge(read) => match read.submit(
                completion,
                context,
                &mut self.coordinator,
                &platform,
                |outgoing| post = Some(outgoing),
            ) {
                Ok(MergeDispatch::Submitted(submission)) => Ok(Mutation::Merge(submission)),
                Ok(MergeDispatch::AlreadyApplied(update)) => {
                    return self.viewer_write_payload(owner, codec::merge(&update), false);
                }
                Err(error) => Err(error.into()),
            },
            Read::MergeReadback(read) => {
                let outcome = read.finish(completion, context, &mut self.coordinator, &platform);
                return self.finish_viewer_merge(owner, command, outcome);
            }
            Read::Text(read) => match read.submit(
                completion,
                context,
                &mut self.coordinator,
                &platform,
                |outgoing| post = Some(outgoing),
            ) {
                Ok(TextDispatch::Submitted(submission)) => Ok(Mutation::Text(submission)),
                Ok(TextDispatch::AlreadyApplied(update)) => {
                    return self.viewer_write_payload(owner, codec::text_update(&update), false);
                }
                Err(error) => Err(error.into()),
            },
            Read::Reviewers(read) => {
                let result = read.submit(
                    completion,
                    context,
                    &mut self.coordinator,
                    &platform,
                    &|id| platform.viewer_identity(id),
                    |outgoing| post = Some(outgoing),
                );
                match result {
                    Ok(ReviewersDispatch::Submitted(submission)) => {
                        Ok(Mutation::Reviewers(submission))
                    }
                    Ok(ReviewersDispatch::AlreadyApplied(update))
                        if !platform.conversion_failed() =>
                    {
                        return self.viewer_write_payload(owner, codec::reviewers(&update), false);
                    }
                    Ok(ReviewersDispatch::AlreadyApplied(_)) => Err(Failed::Code(8)),
                    Err(error) => Err(error.into()),
                }
            }
            Read::Metadata(read) => match read.submit(
                completion,
                context,
                &mut self.coordinator,
                &platform,
                |outgoing| post = Some(outgoing),
            ) {
                Ok(MetadataDispatch::Submitted(submission)) => Ok(Mutation::Metadata(submission)),
                Ok(MetadataDispatch::AlreadyApplied(update)) => {
                    return self.viewer_write_payload(owner, codec::metadata(update), false);
                }
                Err(error) => Err(error.into()),
            },
            Read::MetadataReadback(read) => {
                let outcome = read.finish(completion, context, &mut self.coordinator, &platform);
                return self.finish_viewer_metadata(owner, command, outcome);
            }
            Read::Delete(read) => read
                .submit(
                    completion,
                    context,
                    &mut self.coordinator,
                    &|id| platform.viewer_identity(id),
                    |outgoing| post = Some(outgoing),
                )
                .map(Mutation::Conversation)
                .map_err(Failed::from),
            Read::Line(read, attempt) => read
                .submit(completion, context, &mut self.coordinator, |outgoing| {
                    post = Some(outgoing)
                })
                .map(|submission| Mutation::Line(submission, Some(attempt)))
                .map_err(Failed::from),
            Read::Review(read) => {
                let started = UNIX_EPOCH + Duration::from_millis(command.unix_ms);
                read.submit(
                    completion,
                    context,
                    &mut self.coordinator,
                    started,
                    |outgoing| post = Some(outgoing),
                )
                .map(Mutation::Review)
                .map_err(Failed::from)
            }
            Read::ConfirmComment(read) => {
                let result = read
                    .finish(
                        completion,
                        context,
                        &mut self.coordinator,
                        &platform,
                        &|id| platform.viewer_identity(id),
                    )
                    .map_err(Failed::from);
                return self.finish_optional_viewer(owner, command, &platform, result, |value| {
                    codec::comment(&value)
                });
            }
            Read::ConfirmLine(read) => {
                let result = read
                    .finish(
                        completion,
                        context,
                        &mut self.coordinator,
                        &platform,
                        &|id| platform.viewer_identity(id),
                    )
                    .map_err(Failed::from);
                return self.finish_optional_viewer(owner, command, &platform, result, |value| {
                    codec::comment(&value)
                });
            }
            Read::ConfirmReview(read) => {
                let next = read.finish(
                    completion,
                    context,
                    &endpoints(self.origin.clone()),
                    &mut self.coordinator,
                    &platform,
                    &|id| platform.viewer_identity(id),
                );
                if platform.conversion_failed() {
                    if let Ok(ReviewConfirmationNext::Annotations(read)) = next.next {
                        let _ = self.coordinator.cancel(read.subscription());
                    }
                    self.finish(next.invalidated, command, false, Some(callbacks));
                    return self.viewer_write_code(owner, 8);
                }
                return self.finish_review_confirmation(owner, command, next, callbacks);
            }
            Read::ConfirmAnnotations(read) => {
                let result = read
                    .finish(completion, context, &mut self.coordinator, &|id| {
                        platform.viewer_identity(id)
                    })
                    .map_err(Failed::from);
                return self.finish_optional_viewer(owner, command, &platform, result, |value| {
                    codec::activity(&value)
                });
            }
        };
        if platform.conversion_failed() {
            return self.viewer_write_code(owner, 8);
        }
        self.route_viewer_write_post(owner, command, mutation, post);
    }

    fn route_viewer_write_post(
        &mut self,
        owner: Owner,
        command: &Command,
        mutation: Result<Mutation, Failed>,
        post: Option<ViewerWritePost>,
    ) {
        match mutation {
            Ok(mutation) => {
                self.queue_viewer_post(owner, mutation, post.expect("core issued one mutation"))
            }
            Err(error) => self.viewer_write_failure(owner, command, error, false),
        }
    }

    fn queue_viewer_write(&mut self, owner: Owner, stage: Stage) {
        self.viewer_writes
            .as_mut()
            .expect("enabled viewer writes")
            .jobs
            .push(Job { owner, stage });
    }

    fn queue_viewer_post(&mut self, owner: Owner, mutation: Mutation, post: ViewerWritePost) {
        let endpoints = endpoints(self.origin.clone());
        let file_comment = matches!(
            &mutation,
            Mutation::Line(_, Some(attempt)) if matches!(attempt.location, DiffCommentLocation::File(_))
        );
        let valid_route = if file_comment {
            post.origin == endpoints.rest_origin
                && self.viewers.get(&owner.binding).is_some_and(|viewer| {
                    post.target == endpoints.file_comment_target(viewer.reads.address())
                })
        } else {
            post.origin == endpoints.graphql_origin && post.target == endpoints.graphql_target
        };
        if post.command_id != owner.command
            || !valid_route
            || self.coordinator.scope(Partition::Authenticated) != Some(post.scope)
        {
            return self.viewer_write_code(owner, 1);
        }
        let target = post.target.len();
        let mut payload = post.target.into_bytes();
        payload.extend(post.body);
        if payload.len() > MAX_BODY {
            return self.viewer_write_code(owner, 4);
        }
        let effect = owner.token | DIRECT;
        self.queue_viewer_write(
            owner,
            Stage::Post {
                effect,
                started: false,
                mutation,
            },
        );
        self.wire.borrow_mut().events.push_back(Outgoing(
            Event {
                scope: owner.scope,
                token: effect,
                tag: START,
                code: if file_comment { 4 } else { 3 },
                value: target as u64,
                count: payload.len() as u32,
            },
            payload.into(),
        ));
    }

    pub(super) fn mark_viewer_post_started(&mut self, command: &Command) -> u32 {
        if command.code != 0 || self.wire.borrow().scope != Some(command.scope) {
            return STALE;
        }
        let Some(job) = self.viewer_writes.as_mut().and_then(|driver| driver.jobs.iter_mut().find(|job| {
            job.owner.scope == command.scope && matches!(job.stage, Stage::Post { effect, started: false, .. } if effect == command.token)
        })) else { return STALE; };
        let owner = job.owner;
        let Some(bound) = self
            .viewers
            .get_mut(&owner.binding)
            .filter(|bound| bound.scope == owner.scope)
        else {
            return STALE;
        };
        // This method runs inside the Swift physical lease lock and emits no events.
        let dashboard = DashboardScope {
            generation: owner.generation,
            catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
        };
        if bound
            .reads
            .validate_origin(dashboard, &self.coordinator)
            .is_err()
        {
            return STALE;
        }
        let Stage::Post {
            started, mutation, ..
        } = &mut job.stage
        else {
            unreachable!()
        };
        if let Mutation::Line(_, attempt) = mutation {
            if attempt
                .as_ref()
                .is_none_or(|attempt| bound.reads.diff_revision() != Some(&attempt.revision))
            {
                return STALE;
            }
            bound.line_attempts.record(
                attempt.take().expect("pending line attempt"),
                UNIX_EPOCH + Duration::from_millis(command.unix_ms),
            );
        }
        *started = true;
        self.state.attempts += 1;
        OK
    }

    pub(super) fn complete_viewer_write(
        &mut self,
        command: &Command,
        headers: &[u8],
        body: &[u8],
        callbacks: Callbacks,
    ) -> u32 {
        if self.wire.borrow().scope != Some(command.scope) {
            return STALE;
        }
        let driver = self.viewer_writes.as_mut().expect("enabled viewer writes");
        let Some(index) = driver.jobs.iter().position(|job| {
            job.owner.scope == command.scope
                && matches!(job.stage, Stage::Post { effect, .. } if effect == command.token)
        }) else {
            return STALE;
        };
        let Job {
            owner,
            stage: Stage::Post {
                started, mutation, ..
            },
        } = driver.jobs.swap_remove(index)
        else {
            unreachable!()
        };
        if !started {
            self.viewer_write_code(owner, 17);
            return OK;
        }
        let Some(bound) = self
            .viewers
            .get_mut(&owner.binding)
            .filter(|bound| bound.scope == owner.scope)
        else {
            self.viewer_write_code(owner, UNCERTAIN);
            return OK;
        };
        let context = ViewerWriteScope {
            viewer_id: u128::from(bound.id),
            viewer: &mut bound.reads,
            dashboard: DashboardScope {
                catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                generation: owner.generation,
            },
        };
        let response = u16::try_from(command.code)
            .ok()
            .filter(|status| (200..=599).contains(status))
            .filter(|_| body.len() <= MAX_BODY)
            .and_then(|status| {
                super::http::response(
                    status,
                    ReadKind::GraphQl,
                    headers,
                    body,
                    self.timeline.0.get(),
                    command.unix_ms,
                )
            })
            .ok_or(TransportFailure);
        match mutation {
            Mutation::File(submission) => {
                match submission.finish(response, context, &mut self.coordinator) {
                    FileViewedOutcome::Acknowledged => self.viewer_write_code(owner, 0),
                    FileViewedOutcome::Rejected(error) => {
                        let failure = match error {
                            ViewerWriteRejection::FileViewedGraphQl(reason) => {
                                Failed::FileViewedPostGraphQl(
                                    reason,
                                    super::http::request_id(headers),
                                )
                            }
                            error => Failed::Rejected(error),
                        };
                        self.viewer_write_failure(owner, command, failure, false)
                    }
                    FileViewedOutcome::Uncertain { command_id } => {
                        self.viewer_write_uncertain(owner, command_id)
                    }
                }
            }
            Mutation::Edit(submission) => {
                let result = submission.finish(
                    response,
                    context,
                    &endpoints(self.origin.clone()),
                    &mut self.coordinator,
                    &callbacks.operation(owner.token),
                );
                self.finish(result.invalidated, command, false, Some(callbacks));
                match result.next {
                    CommentEditNext::Finished(outcome) => {
                        self.finish_viewer_edit(owner, command, outcome)
                    }
                    CommentEditNext::Readback(readback) => {
                        self.queue_viewer_write(owner, Stage::Read(Read::EditReadback(readback)))
                    }
                }
            }
            Mutation::Lifecycle(submission) => {
                let result = submission.finish(
                    response,
                    context,
                    &endpoints(self.origin.clone()),
                    &mut self.coordinator,
                );
                self.finish(result.invalidated, command, false, Some(callbacks));
                match result.next {
                    LifecycleNext::Finished(outcome) => {
                        self.finish_viewer_lifecycle(owner, command, outcome)
                    }
                    LifecycleNext::Readback(readback) => self
                        .queue_viewer_write(owner, Stage::Read(Read::LifecycleReadback(readback))),
                }
            }
            Mutation::Merge(submission) => {
                let result = submission.finish(
                    response,
                    context,
                    &endpoints(self.origin.clone()),
                    &mut self.coordinator,
                );
                self.finish(result.invalidated, command, false, Some(callbacks));
                match result.next {
                    MergeNext::Finished(outcome) => {
                        self.finish_viewer_merge(owner, command, outcome)
                    }
                    MergeNext::Readback(readback) => {
                        self.queue_viewer_write(owner, Stage::Read(Read::MergeReadback(readback)))
                    }
                }
            }
            Mutation::Text(submission) => {
                match submission.finish(response, context, &mut self.coordinator) {
                    TextOutcome::Confirmed(update) => {
                        self.viewer_write_payload(owner, codec::text_update(&update), true)
                    }
                    TextOutcome::Rejected(error) => {
                        self.viewer_write_failure(owner, command, Failed::Rejected(error), false)
                    }
                    TextOutcome::Uncertain { command_id } => {
                        self.viewer_write_uncertain(owner, command_id)
                    }
                }
            }
            Mutation::Reviewers(submission) => {
                let platform = callbacks.operation(owner.token);
                let result =
                    submission.finish(response, context, &mut self.coordinator, &platform, &|id| {
                        platform.viewer_identity(id)
                    });
                match result {
                    ReviewersOutcome::Confirmed(update) if !platform.conversion_failed() => {
                        self.viewer_write_payload(owner, codec::reviewers(&update), true)
                    }
                    ReviewersOutcome::Confirmed(_) => self.viewer_write_code(owner, UNCERTAIN),
                    ReviewersOutcome::Rejected(error) => {
                        self.viewer_write_failure(owner, command, Failed::Rejected(error), false)
                    }
                    ReviewersOutcome::Uncertain { command_id } => {
                        self.viewer_write_uncertain(owner, command_id)
                    }
                }
            }
            Mutation::Metadata(submission) => {
                let result = submission.finish(
                    response,
                    context,
                    &endpoints(self.origin.clone()),
                    &mut self.coordinator,
                    &callbacks.operation(owner.token),
                );
                self.finish(result.invalidated, command, false, Some(callbacks));
                match result.next {
                    MetadataNext::Finished(outcome) => {
                        self.finish_viewer_metadata(owner, command, outcome)
                    }
                    MetadataNext::Readback(readback) => self
                        .queue_viewer_write(owner, Stage::Read(Read::MetadataReadback(readback))),
                }
            }
            Mutation::Conversation(submission) => {
                let platform = callbacks.operation(owner.token);
                let result = submission.finish(response, context, &mut self.coordinator, &|id| {
                    platform.viewer_identity(id)
                });
                match result {
                    ConversationOutcome::Confirmed(update) if !platform.conversion_failed() => {
                        match update {
                            ConversationUpdate::Deleted => self.viewer_write_code(owner, 0),
                            ConversationUpdate::Resolution(update) => {
                                self.viewer_write_payload(owner, codec::resolution(&update), true)
                            }
                            ConversationUpdate::Reaction(update) => {
                                self.viewer_write_payload(owner, codec::reaction(&update), true)
                            }
                        }
                    }
                    ConversationOutcome::Confirmed(_) => self.viewer_write_code(owner, UNCERTAIN),
                    ConversationOutcome::Rejected(error) => {
                        self.viewer_write_failure(owner, command, Failed::Rejected(error), false)
                    }
                    ConversationOutcome::Uncertain { command_id } => {
                        self.viewer_write_uncertain(owner, command_id)
                    }
                }
            }
            Mutation::Create(submission) => {
                let result = submission.finish(
                    response,
                    context,
                    &mut self.coordinator,
                    &callbacks.operation(owner.token),
                );
                self.finish_viewer_creation(owner, command, result);
            }
            Mutation::Line(submission, _) => {
                let result = submission.finish(
                    response,
                    context,
                    &mut self.coordinator,
                    &callbacks.operation(owner.token),
                );
                self.finish_viewer_creation(owner, command, result);
            }
            Mutation::Review(submission) => {
                let platform = callbacks.operation(owner.token);
                let writes = &mut driver.ledger.as_mut().expect("viewer generation").1;
                let result = writes.finish_review(
                    submission,
                    response,
                    context,
                    &mut self.coordinator,
                    &platform,
                    &|id| platform.viewer_identity(id),
                );
                match result {
                    ReviewOutcome::Confirmed(review) if !platform.conversion_failed() => {
                        self.viewer_write_payload(owner, codec::activity(&review), true)
                    }
                    ReviewOutcome::Confirmed(_) => self.viewer_write_code(owner, UNCERTAIN),
                    ReviewOutcome::Rejected(error) => {
                        self.viewer_write_failure(owner, command, Failed::Rejected(error), false)
                    }
                    ReviewOutcome::Uncertain { command_id } => {
                        self.viewer_write_uncertain(owner, command_id)
                    }
                }
            }
        }
        OK
    }

    fn finish_viewer_edit(&mut self, owner: Owner, command: &Command, outcome: CommentEditOutcome) {
        match outcome {
            CommentEditOutcome::Confirmed(comment) => {
                self.viewer_write_payload(owner, codec::comment(&comment), true)
            }
            CommentEditOutcome::Rejected(error) => {
                self.viewer_write_failure(owner, command, Failed::Rejected(error), false)
            }
            CommentEditOutcome::Uncertain { command_id } => {
                self.viewer_write_uncertain(owner, command_id)
            }
        }
    }

    fn finish_viewer_lifecycle(
        &mut self,
        owner: Owner,
        command: &Command,
        outcome: LifecycleOutcome,
    ) {
        match outcome {
            LifecycleOutcome::Confirmed(status) => {
                self.viewer_write_payload(owner, codec::lifecycle(&status), true)
            }
            LifecycleOutcome::Rejected(error) => {
                self.viewer_write_failure(owner, command, Failed::Rejected(error), false)
            }
            LifecycleOutcome::Uncertain { command_id } => {
                self.viewer_write_uncertain(owner, command_id)
            }
        }
    }

    fn finish_viewer_merge(&mut self, owner: Owner, command: &Command, outcome: MergeOutcome) {
        match outcome {
            MergeOutcome::Confirmed(update) => {
                self.viewer_write_payload(owner, codec::merge(&update), true)
            }
            MergeOutcome::Rejected(error) => {
                self.viewer_write_failure(owner, command, Failed::Rejected(error), false)
            }
            MergeOutcome::Uncertain { command_id } => {
                self.viewer_write_uncertain(owner, command_id)
            }
        }
    }

    fn finish_viewer_metadata(
        &mut self,
        owner: Owner,
        command: &Command,
        outcome: MetadataOutcome,
    ) {
        match outcome {
            MetadataOutcome::Confirmed(update) => {
                self.viewer_write_payload(owner, codec::metadata(update), true)
            }
            MetadataOutcome::Rejected(error) => {
                self.viewer_write_failure(owner, command, Failed::Rejected(error), false)
            }
            MetadataOutcome::Uncertain { command_id } => {
                self.viewer_write_uncertain(owner, command_id)
            }
        }
    }

    fn viewer_write_payload(&mut self, owner: Owner, bytes: Option<Vec<u8>>, submitted: bool) {
        if let Some(bytes) = bytes {
            self.emit_terminal(owner.scope, owner.token, 0, 0, bytes.into());
        } else {
            self.viewer_write_code(owner, if submitted { UNCERTAIN } else { 4 });
        }
    }

    fn viewer_write_uncertain(&mut self, owner: Owner, command_id: u128) {
        debug_assert_eq!(owner.command, command_id);
        self.viewer_write_code(owner, UNCERTAIN);
    }

    fn viewer_write_code(&mut self, owner: Owner, code: u32) {
        self.emit_terminal(owner.scope, owner.token, code, 0, Arc::from([]));
    }

    fn viewer_write_failure(
        &mut self,
        owner: Owner,
        command: &Command,
        failure: Failed,
        overflow: bool,
    ) {
        let error = match failure {
            Failed::Code(code) => return self.viewer_write_code(owner, code),
            Failed::ReviewRejected(reason) => {
                return self.emit_terminal(owner.scope, owner.token, 49, reason, Arc::from([]));
            }
            Failed::FileViewedPreflightGraphQl(reason) => {
                return self.emit_terminal(
                    owner.scope,
                    owner.token,
                    15,
                    viewed_graph_ql_value(reason, false),
                    Arc::from([]),
                );
            }
            Failed::FileViewedPostGraphQl(reason, request_id) => {
                return self.emit_terminal(
                    owner.scope,
                    owner.token,
                    15,
                    viewed_graph_ql_value(reason, true),
                    request_id.unwrap_or_else(|| Arc::from([])),
                );
            }
            Failed::Read(error) => error,
            Failed::Rejected(
                ViewerWriteRejection::GraphQlRejected | ViewerWriteRejection::FileViewedGraphQl(_),
            ) => {
                return self.viewer_write_code(owner, 15);
            }
            Failed::Rejected(ViewerWriteRejection::MissingScope(scope)) => {
                ViewerReadError::MissingScope(scope)
            }
            Failed::Rejected(ViewerWriteRejection::HttpStatus(status)) => {
                ViewerReadError::Read(ReadError::HttpStatus(status))
            }
            Failed::Rejected(ViewerWriteRejection::RateLimited(limit)) => {
                ViewerReadError::Read(ReadError::RateLimited(limit))
            }
        };
        match error {
            ViewerReadError::Viewer(ViewerError::UnavailableComment) => {
                self.viewer_write_code(owner, UNAVAILABLE_COMMENT)
            }
            error => self.viewer_error(command, owner.scope, owner.token, error, overflow, true),
        }
    }

    pub(super) fn cancel_viewer_writes(&mut self, matches: impl Fn(Scope, u64) -> bool) -> bool {
        self.cancel_viewer_jobs(|owner| matches(owner.scope, owner.token))
    }

    pub(super) fn cancel_viewer_binding_writes(&mut self, scope: Scope, binding: u64) {
        self.cancel_viewer_jobs(|owner| owner.scope == scope && owner.binding == binding);
    }

    fn cancel_viewer_jobs(&mut self, matches: impl Fn(Owner) -> bool) -> bool {
        let Some(driver) = &mut self.viewer_writes else {
            return false;
        };
        let mut retired = Vec::new();
        let mut index = 0;
        while index < driver.jobs.len() {
            let owner = driver.jobs[index].owner;
            if matches(owner) {
                retired.push(driver.jobs.swap_remove(index));
            } else {
                index += 1;
            }
        }
        let cancelled = !retired.is_empty();
        for Job { owner, stage } in retired {
            let started = match stage {
                Stage::Read(read) => {
                    let subscription = read.subscription();
                    if let Some(bound) = self.viewers.get_mut(&owner.binding) {
                        bound
                            .reads
                            .cancel_conversation(subscription, &mut self.coordinator);
                    }
                    let _ = self.coordinator.cancel(subscription);
                    read.after_start()
                }
                Stage::Post {
                    effect, started, ..
                } => {
                    self.wire.borrow_mut().events.push_back(Outgoing(
                        Event {
                            scope: owner.scope,
                            token: effect,
                            tag: 2,
                            ..Event::default()
                        },
                        Arc::from([]),
                    ));
                    started
                }
            };
            self.viewer_write_code(owner, if started { UNCERTAIN } else { 1 });
        }
        cancelled
    }

    pub(super) fn forget_viewer_writes(&mut self, matches: impl Fn(DashboardGeneration) -> bool) {
        if let Some(driver) = &mut self.viewer_writes
            && driver
                .ledger
                .as_ref()
                .is_some_and(|(generation, _)| matches(*generation))
        {
            driver.ledger = None;
        }
    }
}

fn endpoints(origin: Origin) -> ViewerEndpoints {
    ViewerEndpoints {
        rest_origin: origin.clone(),
        rest_base_path: String::new(),
        graphql_origin: origin,
        graphql_target: "/graphql".into(),
    }
}
