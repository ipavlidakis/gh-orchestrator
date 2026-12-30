use super::http::{field, object, optional, pull_request, string};
use super::{ViewerEndpoints, ViewerError, ViewerReadError, ViewerReads};
use crate::dashboard::DashboardGeneration;
use crate::dashboard_details::attempts::{
    ViewerActionsAuthority, ViewerActionsOrigin, ViewerActionsRevision,
};
use crate::json::{Value, swift_integer};
use crate::reads::{
    Clock, Completion, LARGE_RESPONSE_BYTES, ReadCoordinator, ReadScope, Subscription, Transport,
};
use std::sync::atomic::{AtomicU64, Ordering};

const CHECK_PAGE_SIZE: usize = 100;
const CHECK_FIELDS: &str =
    "headRefOid commits(last: 1) { totalCount nodes { commit { statusCheckRollup {
  state
  contexts(first: 100, after: $after) {
    pageInfo { hasNextPage endCursor }
    nodes {
      ... on CheckRun { id name status conclusion detailsUrl checkSuite { app { slug } } }
      ... on StatusContext { context state targetUrl }
    }
  }
} } } }";

// A reopened viewer in the same incarnation must never reuse an old occurrence.
static OCCURRENCE_ID: AtomicU64 = AtomicU64::new(0);

/// A check run or legacy status context, normalized like Swift's PRCheck.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerCheck {
    pub node_id: Option<String>,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub url: Option<String>,
    pub suite: Option<ViewerCheckSuite>,
}

impl ViewerCheck {
    /// Check runs use their GraphQL node ID. Legacy contexts use name and URL.
    pub fn id(&self) -> String {
        self.node_id
            .clone()
            .unwrap_or_else(|| format!("{}:{}", self.name, self.url.as_deref().unwrap_or_default()))
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerCheckSuite {
    pub app: Option<ViewerCheckApp>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerCheckApp {
    pub slug: Option<String>,
}

/// One typed page and its optional, locally issued PR-scoped Actions occurrence.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerCheckPage {
    /// Preserve GitHub's raw head for comparison when paging.
    pub head: Option<String>,
    pub checks: Vec<ViewerCheck>,
    pub has_next_page: bool,
    pub end_cursor: Option<String>,
    pub actions_reference: Option<ViewerActionsOrigin>,
}

#[derive(Default)]
pub(super) struct Checks {
    pending: Option<(Subscription, Option<String>)>,
    head: Option<String>,
    next: Option<String>,
    reference: Option<ViewerActionsOrigin>,
}

/// Local Actions resolution for one viewer, after checking the current generation
/// and read lease. The runtime selects the viewer bound to the calling peer.
pub struct ViewerChecksAuthority<'a> {
    issued: Option<&'a ViewerActionsOrigin>,
    scope: ReadScope,
}

impl ViewerActionsAuthority for ViewerChecksAuthority<'_> {
    fn resolve(&self, origin: &ViewerActionsOrigin) -> Option<ViewerActionsRevision> {
        let issued = self.issued.filter(|issued| *issued == origin)?;
        Some(ViewerActionsRevision {
            scope: self.scope,
            head: issued.head.clone(),
        })
    }
}

impl ViewerReads {
    /// Resolves an exact Checks occurrence against this viewer and its currently installed scope.
    pub fn resolve_checks_origin(
        &self,
        origin: &ViewerActionsOrigin,
        dashboard: crate::dashboard_details::DashboardScope<'_>,
        current_scope: Option<ReadScope>,
    ) -> Option<ViewerActionsRevision> {
        if self.retired
            || self.origin.generation != dashboard.generation
            || current_scope != Some(self.scope)
        {
            return None;
        }
        self.validate_dashboard_reference(dashboard).ok()?;
        ViewerChecksAuthority {
            issued: self.checks.reference.as_ref(),
            scope: self.scope,
        }
        .resolve(origin)
    }

    /// Starts an explicit Checks read. Omit the cursor for a fresh read or
    /// continue with the last published cursor. No other viewer tab is admitted.
    pub fn subscribe_checks(
        &mut self,
        after: Option<&str>,
        generation: DashboardGeneration,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Subscription, ViewerReadError> {
        self.synchronize(generation, reads)?;
        if self.checks.pending.is_some() {
            return Err(ViewerError::UnexpectedReply.into());
        }
        if after.is_some() && self.checks.next.as_deref() != after {
            return Err(ViewerError::InvalidCursor.into());
        }
        let request = endpoints
            .graphql(self.address(), after, "pullRequestChecks", CHECK_FIELDS)
            .with_maximum_response_bytes(LARGE_RESPONSE_BYTES);
        let subscription = reads
            .subscribe(self.scope, request)
            .map_err(ViewerReadError::Read)?;
        self.checks.pending = Some((subscription, after.map(str::to_owned)));
        Ok(subscription)
    }

    /// Verifies and applies the exact subscriber's completion. The host supplies
    /// its URL conversion, the same conversion used for typed Swift links.
    /// A changed continuation head retires the occurrence and requires page one.
    pub fn complete_checks(
        &mut self,
        completion: Completion,
        generation: DashboardGeneration,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
        decode_url: impl Fn(&str) -> Option<String>,
    ) -> Result<ViewerCheckPage, ViewerReadError> {
        self.synchronize(generation, reads)?;
        if completion.scope != self.scope
            || !self
                .checks
                .pending
                .as_ref()
                .is_some_and(|(pending, _)| *pending == completion.subscription)
        {
            return Err(ViewerError::UnexpectedReply.into());
        }
        let (_, after) = self
            .checks
            .pending
            .take()
            .expect("checked pending subscriber");
        let bytes = completion.result.map_err(ViewerReadError::Read)?;
        let mut page = pull_request(&bytes, |pr| decode_page(pr, &decode_url))?;
        if after.is_some() && self.checks.head != page.head {
            self.checks = Checks::default();
            return Err(ViewerError::ChecksHeadChanged.into());
        }
        let next = if page.has_next_page {
            let cursor = page
                .end_cursor
                .as_ref()
                .filter(|cursor| !cursor.is_empty() && Some(cursor.as_str()) != after.as_deref())
                .ok_or(ViewerError::InvalidCursor)?;
            Some(cursor.clone())
        } else {
            None
        };
        let head = page
            .head
            .as_deref()
            .filter(|head| {
                matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
            .map(str::to_ascii_lowercase);
        self.checks.reference = head.and_then(|head| {
            if self
                .checks
                .reference
                .as_ref()
                .is_some_and(|issued| issued.head == head)
            {
                return self.checks.reference.take();
            }
            let id = OCCURRENCE_ID
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
                .ok()?;
            Some(ViewerActionsOrigin {
                incarnation: self.origin.incarnation,
                generation,
                id: u128::from(id) + 1,
                address: self.origin.address.clone(),
                head,
                // Swift's Checks response supplies headRefOid, but no baseRefOid.
                base: None,
            })
        });
        self.checks.head = page.head.clone();
        self.checks.next = next;
        page.actions_reference = self.checks.reference.clone();
        Ok(page)
    }

    /// Abandons only the matching subscriber. Call this on cancellation or
    /// before retiring the bound viewer if its physical read lease stays alive.
    pub fn cancel_checks(
        &mut self,
        subscription: Subscription,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        if self
            .checks
            .pending
            .as_ref()
            .is_some_and(|(pending, _)| *pending == subscription)
        {
            self.checks.pending = None;
            let _ = reads.cancel(subscription);
        }
    }

    /// Revalidate the issuing viewer in the same runtime turn as the Actions
    /// read. This authority never starts HTTP or queries the dashboard catalog.
    pub fn checks_authority(
        &mut self,
        generation: DashboardGeneration,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<ViewerChecksAuthority<'_>, ViewerError> {
        self.synchronize(generation, reads)?;
        Ok(ViewerChecksAuthority {
            issued: self.checks.reference.as_ref(),
            scope: self.scope,
        })
    }
}

fn decode_page(
    pr: &Value,
    decode_url: &impl Fn(&str) -> Option<String>,
) -> Result<ViewerCheckPage, ViewerReadError> {
    let head = optional(pr, "headRefOid", string)?;
    let commits = field(pr, "commits", object)?;
    optional(commits, "totalCount", swift_integer)?;
    let mut page = ViewerCheckPage {
        head,
        checks: Vec::new(),
        has_next_page: false,
        end_cursor: None,
        actions_reference: None,
    };
    let Some(nodes) = optional(commits, "nodes", Value::as_array)? else {
        return Ok(page);
    };
    let first = match nodes {
        [] => return Ok(page),
        [first] => first,
        _ => return Err(ViewerReadError::InvalidField("commits.nodes")),
    };
    let commit = field(first, "commit", object)?;
    let Some(rollup) = optional(commit, "statusCheckRollup", object)? else {
        return Ok(page);
    };
    let contexts = field(rollup, "contexts", object)?;
    let nodes = field(contexts, "nodes", Value::as_array)?;
    if nodes.len() > CHECK_PAGE_SIZE {
        return Err(ViewerReadError::InvalidField("contexts.nodes"));
    }
    page.checks = nodes
        .iter()
        .filter(|node| !node.is_null())
        .map(|node| decode_check(node, decode_url))
        .collect::<Result<_, _>>()?;
    let info = field(contexts, "pageInfo", object)?;
    page.has_next_page = field(info, "hasNextPage", Value::as_bool)?;
    page.end_cursor = optional(info, "endCursor", string)?;
    Ok(page)
}

fn decode_check(
    value: &Value,
    decode_url: &impl Fn(&str) -> Option<String>,
) -> Result<ViewerCheck, ViewerReadError> {
    let suite = if let Some(suite) = optional(value, "checkSuite", object)? {
        let app = if let Some(app) = optional(suite, "app", object)? {
            Some(ViewerCheckApp {
                slug: optional(app, "slug", string)?,
            })
        } else {
            None
        };
        Some(ViewerCheckSuite { app })
    } else {
        None
    };
    let url = |value: &Value| decode_url(value.as_str()?);
    Ok(ViewerCheck {
        node_id: optional(value, "id", string)?,
        name: match optional(value, "name", string)? {
            Some(name) => name,
            None => field(value, "context", string)?,
        },
        status: optional(value, "status", string)?.unwrap_or_else(|| "COMPLETED".into()),
        conclusion: match optional(value, "conclusion", string)? {
            Some(conclusion) => Some(conclusion),
            None => optional(value, "state", string)?,
        },
        url: match optional(value, "detailsUrl", url)? {
            Some(url) => Some(url),
            None => optional(value, "targetUrl", url)?,
        },
        suite,
    })
}
