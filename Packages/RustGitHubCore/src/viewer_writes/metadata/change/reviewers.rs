//! The review request half of the metadata changes.

use super::*;
use crate::viewer::{ViewerConnection, ViewerReviewRequest};

impl MetadataChange {
    pub(super) fn plan_reviewers(
        &self,
        pr: &Value,
        fields: &impl DetailFields,
    ) -> Result<Result<Plan, MetadataFailure>, ViewerReadError> {
        let Self::Reviewers {
            add_users,
            add_teams,
            remove,
        } = self
        else {
            unreachable!()
        };
        let current = decode_requests(pr, fields)?;
        let requests = &current.review_requests;
        let hides_request = !remove.is_empty() && request_nodes(pr).any(is_hidden);
        if requests.page_info.has_next_page || hides_request {
            return Ok(Err(MetadataFailure::Unavailable));
        }
        if self.has_requests(requests, true) {
            return Ok(Ok(Plan::Applied(update(pr))));
        }
        if !can_triage(pr)? {
            return Ok(Err(MetadataFailure::Unavailable));
        }
        let requested: BTreeSet<_> = requests.nodes.iter().filter_map(reviewer_id).collect();
        let missing = |ids: &[String]| -> Vec<String> {
            let missing = ids.iter().filter(|id| !requested.contains(id.as_str()));
            missing.cloned().collect()
        };
        let (mut users, mut teams) = (missing(add_users), missing(add_teams));
        let mut bots = Vec::new();
        let replaces = remove.iter().any(|id| requested.contains(id.as_str()));
        if replaces {
            // Removal only exists as a replacement of the whole set, so every
            // request that stays has to be named again.
            for (request, node) in requests.nodes.iter().zip(request_nodes(pr)) {
                let kind = node.get("__typename").and_then(Value::as_str);
                let Some(id) = reviewer_id(request) else {
                    return Ok(Err(MetadataFailure::Unavailable));
                };
                if remove.iter().any(|removed| removed == id) {
                    continue;
                }
                match kind {
                    Some("User") => users.push(id.into()),
                    Some("Team") => teams.push(id.into()),
                    Some("Bot") => bots.push(id.into()),
                    _ => return Ok(Err(MetadataFailure::Unavailable)),
                }
            }
        }
        let input = format!(
            "\"botIds\":{},\"pullRequestId\":{},\"teamIds\":{},\"union\":{},\"userIds\":{}",
            list(&bots),
            quoted(&current.id),
            list(&teams),
            !replaces,
            list(&users),
        );
        let payload = format!("pullRequest {{ {REVIEW_REQUEST_FIELDS} }}");
        Ok(Ok(Plan::Send {
            body: mutation_body("PRUpdateReviewers", "RequestReviews", &payload, &input),
            node_id: current.id,
        }))
    }

    /// Whether the requests show this change. A team's code review assignment can
    /// replace the team with members at once, so a clean reply does not need teams.
    pub(super) fn has_requests(
        &self,
        requests: &ViewerConnection<ViewerReviewRequest>,
        needs_teams: bool,
    ) -> bool {
        let Self::Reviewers {
            add_users,
            add_teams,
            remove,
        } = self
        else {
            return false;
        };
        let requested: BTreeSet<_> = requests.nodes.iter().filter_map(reviewer_id).collect();
        let has = |id: &String| requested.contains(id.as_str());
        add_users.iter().all(has)
            && (!needs_teams || add_teams.iter().all(has))
            && !remove.iter().any(has)
    }
}

fn reviewer_id(request: &ViewerReviewRequest) -> Option<&str> {
    let team = request.team.as_ref().map(|team| team.id.as_str());
    team.or_else(|| Some(request.requested_reviewer.as_ref()?.id.as_str()))
}

fn request_nodes(pr: &Value) -> impl Iterator<Item = &Value> {
    let nodes = nodes(pr, "reviewRequests").iter();
    nodes.map(|node| node.get("requestedReviewer").unwrap_or(&Value::Null))
}
