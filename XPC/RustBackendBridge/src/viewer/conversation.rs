use super::super::dashboard::Input;
use super::super::settings::Callbacks;
use super::super::{
    Bridge, Command, FULL, INVALID, MAX_LARGE_BODY, MAX_PENDING, OK, Pending, PendingWork, STALE, Scope,
};
use gh_rust_github_core::dashboard::DashboardGeneration;
use gh_rust_github_core::dashboard_details::DashboardScope;
use gh_rust_github_core::reads::{Completion, ReadError};
use gh_rust_github_core::viewer::{
    DiffRevision, ViewerCommentKind, ViewerCommentTarget, ViewerConversationRead,
    ViewerConversationResult, ViewerEndpoints, ViewerError, ViewerFreshRead, ViewerReadError, ViewerSearch,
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
const LABELS: u32 = 14;
const MILESTONES: u32 = 15;
const REPOSITORY_PROJECTS: u32 = 16;
const OWNER_PROJECTS: u32 = 17;
const TEAMS: u32 = 18;
const PROJECT_ITEMS: u32 = 19;
const REVIEW_REQUESTS: u32 = 20;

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
            | LIFECYCLE_STATUS
            | FILE_VIEWED
            | COMMENT
            | PROJECT_ITEMS
            | REVIEW_REQUESTS
    ) || search(code).is_some()
}

fn search(code: u32) -> Option<ViewerSearch> {
    Some(match code {
        REVIEWERS => ViewerSearch::Reviewers,
        LABELS => ViewerSearch::Labels,
        MILESTONES => ViewerSearch::Milestones,
        REPOSITORY_PROJECTS => ViewerSearch::RepositoryProjects,
        OWNER_PROJECTS => ViewerSearch::OwnerProjects,
        TEAMS => ViewerSearch::Teams,
        _ => return None,
    })
}

enum Read<'a> {
    Summary,
    Activity(Option<&'a str>),
    Threads(Option<&'a str>),
    Replies(&'a str, Option<&'a str>),
    Search(ViewerSearch, &'a str, Option<&'a str>),
    ProjectItems,
    ReviewRequests,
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
            PROJECT_ITEMS => Self::ProjectItems,
            REVIEW_REQUESTS => Self::ReviewRequests,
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
                    2 => ViewerCommentKind::ReviewBody,
                    _ => return None,
                },
                id: input.text()?.into(),
                pull_request_id: input.text()?.into(),
            }),
            code => Self::Search(search(code)?, input.text()?, cursor(&mut input)?),
        };
        input.0.is_empty().then_some(read)
    }

    /// Whether this first page replaces a pending read of the same connection.
    fn replaces_pending(&self) -> bool {
        matches!(
            self,
            Self::Summary
                | Self::Activity(None)
                | Self::Threads(None)
                | Self::Replies(_, None)
                | Self::Search(_, _, None)
                | Self::ProjectItems
                | Self::ReviewRequests
        )
    }
}

pub(crate) struct ConversationWork {
    pub(crate) binding: u64,
    generation: DashboardGeneration,
    code: u32,
    /// The review thread of a replies read.
    thread: Option<Box<str>>,
}

impl Bridge {
    pub(super) fn submit_conversation(
        &mut self,
        command: &Command,
        binding: u64,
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
        let Some(bound) = self.viewers.get(&binding).filter(|bound| bound.scope == scope) else {
            return STALE;
        };
        self.state.entered += 1;
        let dashboard = DashboardScope { generation, catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()) };
        if let Err(error) = bound.reads.validate_origin(dashboard, &self.coordinator) {
            self.viewer_error(
                command,
                scope,
                command.token,
                error.into(),
                false,
                true,
            );
            return OK;
        }
        let thread: Option<Box<str>> = match read {
            Read::Replies(id, _) => Some(id.into()),
            _ => None,
        };
        if read.replaces_pending()
            && let Some(previous) = self.pending.iter().find(|work| {
                work.scope == scope
                    && matches!(&work.work, PendingWork::Conversation(work) if work.binding == binding && work.code == command.code && work.thread == thread)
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

        let origin = self.origin.clone();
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
            .viewers
            .get_mut(&binding)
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
                let reference;
                let selection = match read {
                    Read::Summary => ViewerConversationRead::Summary,
                    Read::Activity(after) => ViewerConversationRead::Activity { after },
                    Read::Threads(after) => ViewerConversationRead::Threads { after },
                    Read::Replies(id, after) => {
                        let Some(found) = bound.reads.conversation_thread(id) else {
                            self.emit_terminal(scope, command.token, 10, 0, Arc::from([]));
                            return OK;
                        };
                        reference = found;
                        ViewerConversationRead::Replies {
                            thread: &reference,
                            after,
                        }
                    }
                    Read::Search(kind, query, after) => {
                        ViewerConversationRead::Search { kind, query, after }
                    }
                    Read::ProjectItems => ViewerConversationRead::ProjectItems,
                    Read::ReviewRequests => ViewerConversationRead::ReviewRequests,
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
                    binding,
                    generation,
                    code: command.code,
                    thread,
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
        let Some(bound) = self.viewers.get_mut(&work.binding).filter(|bound| bound.scope == scope) else {
            return self.emit_terminal(scope, token, 1, 0, Arc::from([]));
        };
        if matches!(completion.result, Err(ReadError::Cancelled)) {
            bound
                .reads
                .cancel_conversation(completion.subscription, &mut self.coordinator);
            return self.emit_terminal(scope, token, 1, 0, Arc::from([]));
        }
        let raw = completion.result.as_ref().ok().cloned();
        if raw.as_ref().is_some_and(|body| body.len() > MAX_LARGE_BODY) {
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
