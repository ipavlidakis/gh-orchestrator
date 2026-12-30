mod activity;
mod comment;
mod lifecycle;
mod metadata;
mod projects;
mod reaction;
mod search;
mod summary;
mod threads;
mod viewed;

pub use activity::ViewerActivity;
pub(crate) use activity::decode_activity;
pub use comment::{ViewerComment, ViewerCommentKind, ViewerCommentTarget, ViewerCommentVersion};
pub(crate) use comment::{comment_fields, decode_comment};
pub(crate) use lifecycle::{FIELDS as LIFECYCLE_FIELDS, decode as decode_lifecycle};
pub use lifecycle::{ViewerLifecycleState, ViewerLifecycleStatus};
pub(crate) use metadata::{
    REVIEW_REQUEST_FIELDS, decode as decode_metadata, decode_requests, metadata_fields,
};
pub use metadata::{
    ViewerLabel, ViewerLinkedIssue, ViewerMetadata, ViewerMilestone, ViewerReviewRequests,
};
pub(crate) use projects::{decode_item, decode_items, decode_project, project_item_fields};
pub use projects::{
    ViewerProject, ViewerProjectItem, ViewerProjectOption, ViewerProjectStatus,
};
pub(crate) use reaction::decode_reactions;
pub use reaction::{ViewerReaction, ViewerReactionContent};
pub use search::ViewerSearch;
pub(crate) use summary::{
    FIELDS as SUMMARY_FIELDS, auto_merge_method, decode as decode_summary, decode_review_requests,
    merge_repository, review_request_fields,
};
pub use summary::{
    ViewerMergeMethod, ViewerMergeRepository, ViewerReviewRequest, ViewerReviewer, ViewerSummary,
    ViewerTeam,
};
pub(crate) use threads::decode_threads;
pub use threads::{ViewerReviewComment, ViewerReviewThread, ViewerThreadReference};

use super::http::{field, object, optional, pull_request, pull_request_node, scoped_data, string};
use super::{DiffRevision, ViewerEndpoints, ViewerError, ViewerReadError, ViewerReads, ViewerScope};
use crate::dashboard_details::{DashboardScope, DetailFields};
use crate::json::Value;
use crate::reads::{
    Clock, Completion, LARGE_RESPONSE_BYTES, ReadCoordinator, ReadRequest, Subscription, Transport,
};
use std::collections::{BTreeMap, BTreeSet};

/// Explicit Conversation reads. A reply is always bound to a thread admitted
/// by this viewer, and uses that thread's own comment cursor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewerConversationRead<'a> {
    Summary,
    Activity {
        after: Option<&'a str>,
    },
    Threads {
        after: Option<&'a str>,
    },
    Replies {
        thread: &'a ViewerThreadReference,
        after: Option<&'a str>,
    },
    Search {
        kind: ViewerSearch,
        query: &'a str,
        after: Option<&'a str>,
    },
    ProjectItems,
    /// The summary's review requests with team details.
    ReviewRequests,
}

/// A typed summary or page, routed to its original subscriber.
#[derive(Debug, Eq, PartialEq)]
pub enum ViewerConversationResult {
    Summary(Box<ViewerSummary>),
    Activity(ViewerConnection<ViewerActivity>),
    Threads(ViewerConnection<ViewerReviewThread>),
    Replies {
        thread: ViewerThreadReference,
        comments: ViewerConnection<ViewerReviewComment>,
    },
    Reviewers(ViewerConnection<ViewerReviewer>),
    Labels(ViewerConnection<ViewerLabel>),
    Milestones(ViewerConnection<ViewerMilestone>),
    Projects(ViewerConnection<ViewerProject>),
    Teams(ViewerConnection<ViewerTeam>),
    ProjectItems(ViewerConnection<ViewerProjectItem>),
    ReviewRequests(ViewerReviewRequests),
    LifecycleStatus(ViewerLifecycleStatus),
    FileViewed(bool),
    Comment(ViewerComment),
}

impl ViewerConversationResult {
    fn search_page(&self) -> Option<&ViewerPageInfo> {
        match self {
            Self::Reviewers(page) => Some(&page.page_info),
            Self::Labels(page) => Some(&page.page_info),
            Self::Milestones(page) => Some(&page.page_info),
            Self::Projects(page) => Some(&page.page_info),
            Self::Teams(page) => Some(&page.page_info),
            _ => None,
        }
    }
}

/// Fresh admission and the prior matching subscribers to notify of cancellation.
/// Route invalidations even when a throttle rejects the new subscription.
pub struct ViewerFreshRead {
    pub subscription: Result<Subscription, ViewerReadError>,
    pub invalidated: Vec<Completion>,
}

pub type ViewerLifecycleRefresh = ViewerFreshRead;

impl ViewerFreshRead {
    fn rejected(error: ViewerError) -> Self {
        Self {
            subscription: Err(error.into()),
            invalidated: Vec::new(),
        }
    }
}

#[derive(Eq, PartialEq)]
enum ReadKey {
    Summary,
    Activity,
    Threads,
    Replies(ViewerThreadReference),
    Search(ViewerSearch),
    ProjectItems,
    ReviewRequests,
    LifecycleStatus,
    FileViewed {
        path: String,
        expected: DiffRevision,
    },
    Comment(ViewerCommentTarget),
}

impl ReadKey {
    fn same_fresh_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::FileViewed { path, .. }, Self::FileViewed { path: other, .. }) => path == other,
            (Self::Comment(target), Self::Comment(other)) => target.id == other.id,
            _ => self == other,
        }
    }
}

struct Pending {
    key: ReadKey,
    subscription: Subscription,
    after: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ViewerConversationSubject {
    PullRequest,
    Review,
    IssueComment,
    ReviewComment(ViewerThreadReference),
}

#[derive(Default)]
pub(super) struct Conversation {
    pending: Vec<Pending>,
    threads: BTreeMap<String, ViewerThreadReference>,
    subjects: BTreeMap<String, ViewerConversationSubject>,
    searches: BTreeMap<ViewerSearch, search::Search>,
    summary_node: Option<String>,
    summary_revision: Option<DiffRevision>,
}

impl Conversation {
    fn check_thread(&self, thread: &ViewerThreadReference) -> Result<(), ViewerError> {
        if self.threads.get(thread.id()) == Some(thread) {
            Ok(())
        } else {
            Err(ViewerError::UnknownThread)
        }
    }

    fn take(&mut self, subscription: Subscription) -> Option<Pending> {
        self.take_matching(|pending| pending.subscription == subscription)
    }

    fn take_matching(&mut self, matches: impl Fn(&Pending) -> bool) -> Option<Pending> {
        let index = self.pending.iter().position(matches)?;
        Some(self.pending.swap_remove(index))
    }
}

impl ViewerReads {
    /// Resolves a wire thread ID using the references already issued by this
    /// viewer. Admission rechecks the checkpoint and lease with this reference.
    pub fn conversation_thread(&self, id: &str) -> Option<ViewerThreadReference> {
        self.conversation_reads.threads.get(id).cloned()
    }

    pub(crate) fn conversation_subject(&self, id: &str) -> Option<ViewerConversationSubject> {
        if self.conversation_reads.summary_node.as_deref() == Some(id) {
            return Some(ViewerConversationSubject::PullRequest);
        }
        self.conversation_reads.subjects.get(id).cloned()
    }

    pub(crate) fn record_conversation_comment(
        &mut self,
        id: &str,
        thread: Option<&ViewerThreadReference>,
    ) {
        if !id.is_empty() {
            let subject = thread.map_or(ViewerConversationSubject::IssueComment, |thread| {
                ViewerConversationSubject::ReviewComment(thread.clone())
            });
            self.conversation_reads
                .subjects
                .insert(id.to_owned(), subject);
        }
    }

    pub(crate) fn remove_conversation_comment(&mut self, id: &str) {
        self.conversation_reads.subjects.remove(id);
    }

    pub(crate) fn record_conversation_review(&mut self, id: &str) {
        if !id.is_empty() {
            self.conversation_reads
                .subjects
                .insert(id.to_owned(), ViewerConversationSubject::Review);
        }
    }

    /// Admits only the requested Conversation operation on the viewer's pinned lease.
    /// A repeated first page cancels the pending read of the same connection. The
    /// caller tells the previous subscriber.
    pub fn subscribe_conversation(
        &mut self,
        selection: ViewerConversationRead<'_>,
        dashboard: DashboardScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Subscription, ViewerReadError> {
        self.synchronize_conversation(dashboard, reads)?;
        if let ViewerConversationRead::Search { kind, query, after } = selection {
            self.prepare_search(kind, query, after)?;
        }
        let address = self.address();
        let (key, after, request) = match selection {
            ViewerConversationRead::Summary => (
                ReadKey::Summary,
                None,
                endpoints.graphql(address, None, "pullRequestSummary", &summary::read_fields()),
            ),
            ViewerConversationRead::Activity { after } => (
                ReadKey::Activity,
                after,
                endpoints.graphql(address, after, "pullRequestActivity", activity::FIELDS),
            ),
            ViewerConversationRead::Threads { after } => (
                ReadKey::Threads,
                after,
                endpoints.graphql(address, after, "pullRequestReviewThreads", threads::FIELDS),
            ),
            ViewerConversationRead::Replies { thread, after } => {
                self.conversation_reads.check_thread(thread)?;
                (
                    ReadKey::Replies(thread.clone()),
                    after,
                    threads::replies_request(endpoints, thread, after),
                )
            }
            ViewerConversationRead::Search { kind, query, after } => (
                ReadKey::Search(kind),
                after,
                search::request(endpoints, address, kind, query, after),
            ),
            ViewerConversationRead::ProjectItems => (
                ReadKey::ProjectItems,
                None,
                endpoints.graphql(address, None, "pullRequestProjectItems", projects::FIELDS),
            ),
            ViewerConversationRead::ReviewRequests => (
                ReadKey::ReviewRequests,
                None,
                endpoints.graphql(
                    address,
                    None,
                    "pullRequestReviewRequests",
                    REVIEW_REQUEST_FIELDS,
                ),
            ),
        };
        let request = request.with_maximum_response_bytes(LARGE_RESPONSE_BYTES);
        self.register_conversation_read(key, after, request, reads)
    }

    /// Invalidates only the matching authenticated lifecycle read and admits a
    /// fresh status request. The caller routes cancellations from the prior read
    /// to their original subscribers.
    pub fn subscribe_lifecycle_status(
        &mut self,
        dashboard: DashboardScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> ViewerLifecycleRefresh {
        if let Err(error) = self.synchronize_conversation(dashboard, reads) {
            return ViewerFreshRead::rejected(error);
        }
        let address = self.address();
        let invalidated = reads
            .invalidate_authenticated(self.scope, |request| lifecycle::matches(request, address));
        let request = endpoints.graphql(address, None, lifecycle::OPERATION, lifecycle::FIELDS);
        self.register_fresh_read(ReadKey::LifecycleStatus, None, request, invalidated, reads)
    }

    /// Fetches exactly the specified catalog page to verify one file's viewed
    /// state. This read does not advance or replace the viewer's Files catalog.
    pub fn subscribe_file_viewed(
        &mut self,
        path: &str,
        after: Option<&str>,
        expected: &DiffRevision,
        dashboard: DashboardScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> ViewerFreshRead {
        if let Err(error) = self.synchronize_conversation(dashboard, reads) {
            return ViewerFreshRead::rejected(error);
        }
        let address = self.address();
        let invalidated = reads.invalidate_authenticated(self.scope, |request| {
            viewed::matches(request, address, after)
        });
        let request = endpoints.catalog_request(address, after);
        self.register_fresh_read(
            ReadKey::FileViewed {
                path: path.into(),
                expected: expected.clone(),
            },
            after,
            request,
            invalidated,
            reads,
        )
    }

    /// Fetches an individual comment under the PR node already loaded by
    /// this viewer. Missing or mismatched parent information admits no read.
    pub fn subscribe_comment(
        &mut self,
        target: &ViewerCommentTarget,
        dashboard: DashboardScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> ViewerFreshRead {
        if let Err(error) = self.synchronize_conversation(dashboard, reads) {
            return ViewerFreshRead::rejected(error);
        }
        if !self.matches_comment_parent(target) {
            return ViewerFreshRead::rejected(ViewerError::UnavailableComment);
        }
        let invalidated = reads
            .invalidate_authenticated(self.scope, |request| comment::matches(request, &target.id));
        let request = comment::request(endpoints, target);
        self.register_fresh_read(
            ReadKey::Comment(target.clone()),
            None,
            request,
            invalidated,
            reads,
        )
    }

    pub(crate) fn matches_comment_parent(&self, target: &ViewerCommentTarget) -> bool {
        !target.id.is_empty()
            && self.loaded_pull_request_node() == Some(target.pull_request_id.as_str())
    }

    pub(crate) fn loaded_pull_request_node(&self) -> Option<&str> {
        self.conversation_reads
            .summary_node
            .as_deref()
            .or_else(|| self.diff_revision().map(|revision| revision.id.as_str()))
            .filter(|id| !id.is_empty())
    }

    pub(crate) fn loaded_summary_revision(&self) -> Option<&DiffRevision> {
        self.conversation_reads.summary_revision.as_ref()
    }

    fn register_fresh_read(
        &mut self,
        key: ReadKey,
        after: Option<&str>,
        request: ReadRequest,
        mut invalidated: Vec<Completion>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> ViewerFreshRead {
        // A prior successful completion may already be buffered by the runtime.
        if let Some(previous) = self
            .conversation_reads
            .take_matching(|pending| pending.key.same_fresh_target(&key))
        {
            invalidated.extend(reads.cancel(previous.subscription));
        }
        ViewerFreshRead {
            subscription: self.register_conversation_read(key, after, request, reads),
            invalidated,
        }
    }

    fn prepare_search(
        &mut self,
        kind: ViewerSearch,
        query: &str,
        after: Option<&str>,
    ) -> Result<(), ViewerError> {
        if after.is_none() {
            let search = search::Search {
                query: query.to_owned(),
                next: None,
            };
            self.conversation_reads.searches.insert(kind, search);
        } else if !self
            .conversation_reads
            .searches
            .get(&kind)
            .is_some_and(|search| search.query == query && search.next.as_deref() == after)
        {
            return Err(ViewerError::InvalidCursor);
        }
        Ok(())
    }

    fn register_conversation_read(
        &mut self,
        key: ReadKey,
        after: Option<&str>,
        request: ReadRequest,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Subscription, ViewerReadError> {
        // A repeated first page replaces the pending read. That one started
        // earlier, so it could show the state before the viewer's last change.
        if let Some(previous) = self
            .conversation_reads
            .take_matching(|pending| after.is_none() && pending.key == key)
        {
            let _ = reads.cancel(previous.subscription);
        }
        if self
            .conversation_reads
            .pending
            .iter()
            .any(|pending| pending.key == key)
        {
            return Err(ViewerError::UnexpectedReply.into());
        }
        let subscription = reads
            .subscribe(self.scope, request)
            .map_err(ViewerReadError::Read)?;
        self.conversation_reads.pending.push(Pending {
            subscription,
            key,
            after: after.map(str::to_owned),
        });
        Ok(subscription)
    }

    /// Consumes the matching subscriber's reply. A failed page has no effect on
    /// pages already returned. The caller can retry the same cursor.
    pub fn complete_conversation(
        &mut self,
        completion: Completion,
        dashboard: DashboardScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
    ) -> Result<ViewerConversationResult, ViewerReadError> {
        self.synchronize_conversation(dashboard, reads)?;
        if completion.scope != self.scope {
            return Err(ViewerError::UnexpectedReply.into());
        }
        let pending = self
            .conversation_reads
            .take(completion.subscription)
            .ok_or(ViewerError::UnexpectedReply)?;
        let after = pending.after.as_deref();
        let bytes = completion.result.map_err(ViewerReadError::Read)?;
        match pending.key {
            ReadKey::Summary => {
                let summary = pull_request(&bytes, |pr| summary::decode(pr, fields))?;
                self.conversation_reads.summary_node =
                    summary.id.clone().filter(|id| !id.is_empty());
                self.conversation_reads.summary_revision = summary
                    .id
                    .as_ref()
                    .zip(summary.base_ref_oid.as_ref())
                    .zip(summary.head_ref_oid.as_ref())
                    .map(|((id, base), head)| DiffRevision {
                        id: id.clone(),
                        base: base.clone(),
                        head: head.clone(),
                    });
                Ok(ViewerConversationResult::Summary(Box::new(summary)))
            }
            ReadKey::Activity => {
                let page = pull_request(&bytes, |pr| activity::decode(pr, fields))?;
                page.page_info.next_cursor(after)?;
                for node in &page.nodes {
                    match node.kind.as_str() {
                        "IssueComment" => self.record_conversation_comment(&node.id, None),
                        "PullRequestReview" => self.record_conversation_review(&node.id),
                        _ => {}
                    }
                }
                Ok(ViewerConversationResult::Activity(page))
            }
            ReadKey::Threads => {
                let mut page = pull_request(&bytes, |pr| threads::decode_threads(pr, fields))?;
                page.page_info.next_cursor(after)?;
                for thread in &page.nodes {
                    thread.comments.page_info.next_cursor(None)?;
                }
                for thread in &mut page.nodes {
                    thread.reference = self
                        .conversation_reads
                        .threads
                        .entry(thread.reference.id().to_owned())
                        .or_insert_with(|| thread.reference.clone())
                        .clone();
                    for comment in &thread.comments.nodes {
                        self.record_conversation_comment(&comment.id, Some(&thread.reference));
                    }
                }
                Ok(ViewerConversationResult::Threads(page))
            }
            ReadKey::Replies(thread) => {
                self.conversation_reads.check_thread(&thread)?;
                // PRReplies does not return the node ID. The exact coordinator
                // subscriber binds its body to the thread used in the request.
                let comments = threads::decode_replies(&bytes, fields)?;
                comments.page_info.next_cursor(after)?;
                for comment in &comments.nodes {
                    self.record_conversation_comment(&comment.id, Some(&thread));
                }
                Ok(ViewerConversationResult::Replies { thread, comments })
            }
            ReadKey::Search(kind) => {
                let page = search::decode(kind, &bytes, fields)?;
                let info = page.search_page().expect("a search page");
                let next = info.next_cursor(after)?.map(str::to_owned);
                let searches = &mut self.conversation_reads.searches;
                searches.get_mut(&kind).expect("pending search").next = next;
                Ok(page)
            }
            ReadKey::ProjectItems => scoped_data(&bytes, ViewerScope::Project, |data| {
                decode_items(pull_request_node(data)?, fields)
            })
            .map(ViewerConversationResult::ProjectItems),
            ReadKey::ReviewRequests => scoped_data(&bytes, ViewerScope::ReadOrg, |data| {
                decode_requests(pull_request_node(data)?, fields)
            })
            .map(ViewerConversationResult::ReviewRequests),
            ReadKey::LifecycleStatus => {
                let status = pull_request(&bytes, lifecycle::decode)?;
                Ok(ViewerConversationResult::LifecycleStatus(status))
            }
            ReadKey::FileViewed { path, expected } => {
                let value = viewed::decode(&bytes, &path, after, &expected)?;
                Ok(ViewerConversationResult::FileViewed(value))
            }
            ReadKey::Comment(target) => {
                if !self.matches_comment_parent(&target) {
                    return Err(ViewerError::UnavailableComment.into());
                }
                let comment = comment::decode_target(&bytes, &target, fields)?;
                Ok(ViewerConversationResult::Comment(comment))
            }
        }
    }

    /// Cancels only this viewer's matching subscriber. On peer closure, call
    /// this for each outstanding Conversation subscriber before retiring the viewer.
    pub fn cancel_conversation(
        &mut self,
        subscription: Subscription,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        if self.conversation_reads.take(subscription).is_some() {
            let _ = reads.cancel(subscription);
        }
    }

    /// After applying a complete thread refresh, revoke references omitted from
    /// the viewer's retained set. A partial or failed refresh leaves old thread
    /// references and replies usable. References retained across refresh stay valid.
    pub fn retain_conversation_threads(
        &mut self,
        retained: &[ViewerThreadReference],
        dashboard: DashboardScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), ViewerError> {
        self.synchronize_conversation(dashboard, reads)?;
        let mut ids = BTreeSet::new();
        for thread in retained {
            self.conversation_reads.check_thread(thread)?;
            ids.insert(thread.id());
        }
        self.conversation_reads
            .threads
            .retain(|id, _| ids.contains(id.as_str()));
        self.conversation_reads.subjects.retain(|_, subject| {
            !matches!(subject, ViewerConversationSubject::ReviewComment(thread) if !ids.contains(thread.id()))
        });
        self.conversation_reads.pending.retain(|pending| {
            if let ReadKey::Replies(thread) = &pending.key
                && !ids.contains(thread.id())
            {
                let _ = reads.cancel(pending.subscription);
                return false;
            }
            true
        });
        Ok(())
    }

    /// Verifies an issued thread and its viewer again before deferred publication.
    pub fn synchronize_conversation_thread(
        &mut self,
        thread: &ViewerThreadReference,
        dashboard: DashboardScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), ViewerError> {
        self.synchronize_conversation(dashboard, reads)?;
        self.conversation_reads.check_thread(thread)
    }

    /// Rechecks the original dashboard checkpoint locally, including after a
    /// host suspension. Replacing the occurrence or lease retires the viewer
    /// and abandons its pending Conversation reads.
    pub fn synchronize_conversation(
        &mut self,
        dashboard: DashboardScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), ViewerError> {
        let result = self.validate_origin(dashboard, reads);
        if result.is_err() {
            for pending in &self.conversation_reads.pending {
                let _ = reads.cancel(pending.subscription);
            }
            self.retire();
        }
        result
    }
}

/// The common page metadata returned by GitHub.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerPageInfo {
    pub has_next_page: bool,
    pub end_cursor: Option<String>,
}

impl ViewerPageInfo {
    pub fn next_cursor(&self, after: Option<&str>) -> Result<Option<&str>, ViewerError> {
        if !self.has_next_page {
            return Ok(None);
        }
        self.end_cursor
            .as_deref()
            .filter(|cursor| !cursor.is_empty() && Some(*cursor) != after)
            .map(Some)
            .ok_or(ViewerError::InvalidCursor)
    }
}

/// Whether GitHub withheld a node, or returned a type that the query does not name.
pub(crate) fn is_hidden(node: &Value) -> bool {
    node.is_null() || node.as_object().is_some_and(BTreeMap::is_empty)
}

/// One connection in server order, with hidden nodes skipped as in Swift.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerConnection<T> {
    pub nodes: Vec<T>,
    pub page_info: ViewerPageInfo,
}

impl<T> ViewerConnection<T> {
    fn empty() -> Self {
        Self {
            nodes: Vec::new(),
            page_info: ViewerPageInfo {
                has_next_page: false,
                end_cursor: None,
            },
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerActor {
    pub login: String,
    pub avatar_url: Option<String>,
    pub url: Option<String>,
}

fn actor(value: &Value, fields: &impl DetailFields) -> Result<ViewerActor, ViewerReadError> {
    Ok(ViewerActor {
        login: field(value, "login", string)?,
        avatar_url: optional(value, "avatarUrl", |value| fields.url(value.as_str()?))?,
        url: optional(value, "url", |value| fields.url(value.as_str()?))?,
    })
}

fn connection<T>(
    value: &Value,
    limit: usize,
    decode_node: impl Fn(&Value) -> Result<T, ViewerReadError>,
) -> Result<ViewerConnection<T>, ViewerReadError> {
    let nodes = field(value, "nodes", Value::as_array)?;
    if nodes.len() > limit {
        return Err(ViewerReadError::InvalidField("nodes"));
    }
    let nodes = nodes
        .iter()
        .filter(|node| !is_hidden(node))
        .map(decode_node)
        .collect::<Result<_, _>>()?;
    let page_info = field(value, "pageInfo", object)?;
    Ok(ViewerConnection {
        nodes,
        page_info: ViewerPageInfo {
            has_next_page: field(page_info, "hasNextPage", Value::as_bool)?,
            end_cursor: optional(page_info, "endCursor", string)?,
        },
    })
}
