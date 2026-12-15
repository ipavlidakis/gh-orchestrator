use super::super::dashboard::Input;
use super::super::settings::Callbacks;
use super::super::{
    Bridge, Command, FULL, INVALID, MAX_BODY, MAX_PENDING, OK, Pending, PendingWork, STALE, Scope,
};
use gh_rust_github_core::dashboard::DashboardGeneration;
use gh_rust_github_core::dashboard_details::DashboardScope;
use gh_rust_github_core::reads::{Completion, Origin, ReadError};
use gh_rust_github_core::viewer::{
    DiffRevision, ViewerCommentKind, ViewerCommentTarget, ViewerConversationRead,
    ViewerConversationResult, ViewerEndpoints, ViewerError, ViewerFreshRead, ViewerReadError,
};
use std::sync::Arc;

const SUMMARY: u32 = 5;
const ACTIVITY: u32 = 6;
const THREADS: u32 = 7;
const REPLIES: u32 = 8;
const REVIEWERS: u32 = 9;
const LIFECYCLE_STATUS: u32 = 10;
const FILE_VIEWED: u32 = 11;
const COMMENT: u32 = 12;

pub(super) fn requires_fresh_reads(code: u32) -> bool {
    matches!(code, FILE_VIEWED | COMMENT)
}

pub(super) fn handles(code: u32) -> bool {
    matches!(
        code,
        SUMMARY
            | ACTIVITY
            | THREADS
            | REPLIES
            | REVIEWERS
            | LIFECYCLE_STATUS
            | FILE_VIEWED
            | COMMENT
    )
}

enum Read<'a> {
    Summary,
    Activity(Option<&'a str>),
    Threads(Option<&'a str>),
    Replies(&'a str, Option<&'a str>),
    Reviewers(&'a str, Option<&'a str>),
    Lifecycle,
    FileViewed {
        path: &'a str,
        after: Option<&'a str>,
        expected: DiffRevision,
    },
    Comment(ViewerCommentTarget),
}

impl<'a> Read<'a> {
    fn parse(code: u32, mut input: Input<'a>) -> Option<Self> {
        fn cursor<'a>(input: &mut Input<'a>) -> Option<Option<&'a str>> {
            match input.byte()? {
                0 => Some(None),
                1 => Some(Some(input.text()?)),
                _ => None,
            }
        }

        let read = match code {
            SUMMARY => Self::Summary,
            ACTIVITY => Self::Activity(cursor(&mut input)?),
            THREADS => Self::Threads(cursor(&mut input)?),
            REPLIES => Self::Replies(input.text()?, cursor(&mut input)?),
            REVIEWERS => Self::Reviewers(input.text()?, cursor(&mut input)?),
            LIFECYCLE_STATUS => Self::Lifecycle,
            FILE_VIEWED => Self::FileViewed {
                path: input.text()?,
                after: cursor(&mut input)?,
                expected: DiffRevision {
                    id: input.text()?.into(),
                    base: input.text()?.into(),
                    head: input.text()?.into(),
                },
            },
            COMMENT => Self::Comment(ViewerCommentTarget {
                kind: match input.byte()? {
                    0 => ViewerCommentKind::Issue,
                    1 => ViewerCommentKind::Review,
                    _ => return None,
                },
                id: input.text()?.into(),
                pull_request_id: input.text()?.into(),
            }),
            _ => return None,
        };
        input.0.is_empty().then_some(read)
    }
}

pub(crate) struct ConversationWork {
    generation: DashboardGeneration,
    reviewers: bool,
}

impl Bridge {
    pub(super) fn submit_conversation(
        &mut self,
        command: &Command,
        mut input: Input<'_>,
        callbacks: Callbacks,
    ) -> u32 {
        if command.token == 0 {
            return INVALID;
        }
        if self.pending.len() >= MAX_PENDING
            || self.pending.iter().any(|work| work.token == command.token)
        {
            return FULL;
        }
        let scope = command.scope;
        let Some(generation) = input.generation(scope.credential().session) else {
            return INVALID;
        };
        let Some(read) = Read::parse(command.code, input) else {
            return INVALID;
        };
        let Some(bound) = self.viewer.as_ref().filter(|bound| bound.scope == scope) else {
            return STALE;
        };
        self.state.entered += 1;
        if let Err(error) = crate::active_catalog(&self.dashboard, self.scheduler.as_ref()).resolve(generation, &bound.reference) {
            self.viewer_error(
                command,
                scope,
                command.token,
                ViewerError::Dashboard(error).into(),
                false,
                true,
            );
            return OK;
        }
        if matches!(read, Read::Reviewers(_, None))
            && let Some(previous) = self.pending.iter().find(|work| {
                work.scope == scope
                    && matches!(&work.work, PendingWork::Conversation(work) if work.reviewers)
            })
        {
            let completion = self.coordinator.cancel(previous.subscription);
            self.finish(
                completion.into_iter().collect(),
                command,
                false,
                Some(callbacks),
            );
        }

        let origin = Origin::new("http", "127.0.0.1", self.port);
        let endpoints = ViewerEndpoints {
            rest_origin: origin.clone(),
            rest_base_path: String::new(),
            graphql_origin: origin,
            graphql_target: "/graphql".into(),
        };
        let dashboard = DashboardScope {
            catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
            generation,
        };
        let bound = self
            .viewer
            .as_mut()
            .expect("viewer bound through serialized admission");
        let ViewerFreshRead {
            subscription,
            invalidated,
        } = match read {
            Read::Lifecycle => {
                bound
                    .reads
                    .subscribe_lifecycle_status(dashboard, &endpoints, &mut self.coordinator)
            }
            Read::FileViewed {
                path,
                after,
                expected,
            } => {
                let issued = bound.reads.catalog().is_some_and(|catalog| {
                    catalog.revision == expected
                        && catalog
                            .file(path)
                            .is_some_and(|(_, cursor)| cursor == after)
                });
                if !issued {
                    self.emit_terminal(scope, command.token, 10, 0, Arc::from([]));
                    return OK;
                }
                bound.reads.subscribe_file_viewed(
                    path,
                    after,
                    &expected,
                    dashboard,
                    &endpoints,
                    &mut self.coordinator,
                )
            }
            Read::Comment(target) => {
                bound
                    .reads
                    .subscribe_comment(&target, dashboard, &endpoints, &mut self.coordinator)
            }
            read => {
                let thread;
                let selection = match read {
                    Read::Summary => ViewerConversationRead::Summary,
                    Read::Activity(after) => ViewerConversationRead::Activity { after },
                    Read::Threads(after) => ViewerConversationRead::Threads { after },
                    Read::Replies(id, after) => {
                        let Some(reference) = bound.reads.conversation_thread(id) else {
                            self.emit_terminal(scope, command.token, 10, 0, Arc::from([]));
                            return OK;
                        };
                        thread = reference;
                        ViewerConversationRead::Replies {
                            thread: &thread,
                            after,
                        }
                    }
                    Read::Reviewers(query, after) => {
                        ViewerConversationRead::Reviewers { query, after }
                    }
                    Read::Lifecycle | Read::FileViewed { .. } | Read::Comment(_) => unreachable!(),
                };
                ViewerFreshRead {
                    subscription: bound.reads.subscribe_conversation(
                        selection,
                        dashboard,
                        &endpoints,
                        &mut self.coordinator,
                    ),
                    invalidated: Vec::new(),
                }
            }
        };
        // The rejected replacement can still have superseded existing subscribers.
        self.finish(invalidated, command, false, Some(callbacks));
        match subscription {
            Ok(subscription) => self.pending.push(Pending {
                subscription,
                scope,
                token: command.token,
                work: PendingWork::Conversation(ConversationWork {
                    generation,
                    reviewers: command.code == REVIEWERS,
                }),
            }),
            Err(ViewerReadError::Viewer(
                ViewerError::InvalidCursor | ViewerError::UnavailableComment,
            )) => {
                self.emit_terminal(scope, command.token, 10, 0, Arc::from([]));
            }
            Err(error) => self.viewer_error(command, scope, command.token, error, false, true),
        }
        OK
    }

    pub(super) fn cancel_viewer_conversation(
        &mut self,
        scope: Scope,
        command: &Command,
        callbacks: Callbacks,
    ) {
        let completions = self
            .pending
            .iter()
            .filter(|work| work.scope == scope && matches!(work.work, PendingWork::Conversation(_)))
            .filter_map(|work| self.coordinator.cancel(work.subscription))
            .collect();
        self.finish(completions, command, false, Some(callbacks));
    }

    pub(crate) fn finish_conversation(
        &mut self,
        scope: Scope,
        token: u64,
        work: ConversationWork,
        completion: Completion,
        command: &Command,
        overflow: bool,
        callbacks: Callbacks,
    ) {
        let Some(bound) = self.viewer.as_mut().filter(|bound| bound.scope == scope) else {
            return self.emit_terminal(scope, token, 1, 0, Arc::from([]));
        };
        if matches!(completion.result, Err(ReadError::Cancelled)) {
            bound
                .reads
                .cancel_conversation(completion.subscription, &mut self.coordinator);
            return self.emit_terminal(scope, token, 1, 0, Arc::from([]));
        }
        let raw = completion.result.as_ref().ok().cloned();
        if raw.as_ref().is_some_and(|body| body.len() > MAX_BODY) {
            bound
                .reads
                .cancel_conversation(completion.subscription, &mut self.coordinator);
            return self.emit_terminal(scope, token, 4, 0, Arc::from([]));
        }
        let dashboard = DashboardScope {
            catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
            generation: work.generation,
        };
        let platform = callbacks.operation(token);
        match bound.reads.complete_conversation(
            completion,
            dashboard,
            &mut self.coordinator,
            &platform,
        ) {
            Ok(ViewerConversationResult::FileViewed(viewed)) => {
                self.emit_terminal(scope, token, 0, 0, Arc::from([u8::from(viewed)]));
            }
            Ok(_) => self.emit_terminal(
                scope,
                token,
                0,
                0,
                raw.expect("validated Conversation payload"),
            ),
            Err(error) => self.viewer_error(command, scope, token, error, overflow, true),
        }
    }
}
