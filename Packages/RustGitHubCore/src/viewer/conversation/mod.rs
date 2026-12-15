mod activity;
mod summary;

pub use activity::{ViewerActivity, ViewerReaction, ViewerReactionContent};
pub use summary::{
    ViewerMergeMethod, ViewerMergeRepository, ViewerReviewRequest, ViewerReviewer, ViewerSummary,
};

use super::http::{field, object, optional, pull_request, string};
use super::{ViewerEndpoints, ViewerError, ViewerReadError, ViewerReads};
use crate::dashboard_details::{DashboardScope, DetailFields};
use crate::json::Value;
use crate::reads::{Clock, Completion, ReadCoordinator, Subscription, Transport};

/// The viewer's explicit Conversation reads. Activity cursors are opaque and
/// come from the preceding page. A summary request never loads activity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewerConversationRead<'a> {
    Summary,
    Activity { after: Option<&'a str> },
}

/// A typed summary or one activity page, routed to its original subscriber.
#[derive(Debug, Eq, PartialEq)]
pub enum ViewerConversationResult {
    Summary(Box<ViewerSummary>),
    Activity(ViewerConnection<ViewerActivity>),
}

#[derive(Default)]
pub(super) struct Conversation {
    summary: Option<Subscription>,
    activity: Option<(Subscription, Option<String>)>,
}

impl ViewerReads {
    /// Admits only the requested Conversation operation on the viewer's pinned lease.
    pub fn subscribe_conversation(
        &mut self,
        selection: ViewerConversationRead<'_>,
        dashboard: DashboardScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Subscription, ViewerReadError> {
        self.synchronize_conversation(dashboard, reads)?;
        let (after, operation, fields) = match selection {
            ViewerConversationRead::Summary if self.conversation_reads.summary.is_none() => {
                (None, "pullRequestSummary", summary::FIELDS)
            }
            ViewerConversationRead::Activity { after }
                if self.conversation_reads.activity.is_none() =>
            {
                (after, "pullRequestActivity", activity::FIELDS)
            }
            _ => return Err(ViewerError::UnexpectedReply.into()),
        };
        let request = endpoints.graphql(self.address(), after, operation, fields);
        let subscription = reads
            .subscribe(self.scope, request)
            .map_err(ViewerReadError::Read)?;
        match selection {
            ViewerConversationRead::Summary => self.conversation_reads.summary = Some(subscription),
            ViewerConversationRead::Activity { after } => {
                self.conversation_reads.activity = Some((subscription, after.map(str::to_owned)));
            }
        }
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
        let subscription = completion.subscription;
        if self.conversation_reads.summary == Some(subscription) {
            self.conversation_reads.summary = None;
            let bytes = completion.result.map_err(ViewerReadError::Read)?;
            let summary = pull_request(&bytes, |pr| summary::decode(pr, fields))?;
            return Ok(ViewerConversationResult::Summary(Box::new(summary)));
        }
        match self.conversation_reads.activity.as_ref() {
            Some((pending, _)) if *pending == subscription => {
                let (_, after) = self
                    .conversation_reads
                    .activity
                    .take()
                    .expect("checked subscriber");
                let bytes = completion.result.map_err(ViewerReadError::Read)?;
                let page = pull_request(&bytes, |pr| activity::decode(pr, fields))?;
                page.page_info.next_cursor(after.as_deref())?;
                Ok(ViewerConversationResult::Activity(page))
            }
            _ => Err(ViewerError::UnexpectedReply.into()),
        }
    }

    /// Cancels only this viewer's matching subscriber. On peer closure, call
    /// this for each outstanding Conversation subscriber before retiring the viewer.
    pub fn cancel_conversation(
        &mut self,
        subscription: Subscription,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        if self.conversation_reads.summary == Some(subscription) {
            self.conversation_reads.summary = None;
        } else if self
            .conversation_reads
            .activity
            .as_ref()
            .is_some_and(|(pending, _)| *pending == subscription)
        {
            self.conversation_reads.activity = None;
        } else {
            return;
        }
        let _ = reads.cancel(subscription);
    }

    /// Rechecks the original dashboard checkpoint locally, including after a
    /// host suspension. Replacing the occurrence or lease retires the viewer
    /// and abandons its pending Conversation reads.
    pub fn synchronize_conversation(
        &mut self,
        dashboard: DashboardScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), ViewerError> {
        let pending = [
            self.conversation_reads.summary,
            self.conversation_reads
                .activity
                .as_ref()
                .map(|(subscription, _)| *subscription),
        ];
        let result = self.synchronize(dashboard.generation, reads).and_then(|_| {
            dashboard
                .catalog
                .resolve(dashboard.generation, &self.origin)
                .map(|_| ())
                .map_err(ViewerError::Dashboard)
        });
        if result.is_err() {
            for subscription in pending.into_iter().flatten() {
                let _ = reads.cancel(subscription);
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

/// One connection in server order, with null nodes skipped as in Swift.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerConnection<T> {
    pub nodes: Vec<T>,
    pub page_info: ViewerPageInfo,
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
        .filter(|node| !node.is_null())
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
