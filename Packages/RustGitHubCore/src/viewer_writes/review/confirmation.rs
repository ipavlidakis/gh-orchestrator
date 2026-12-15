use super::{
    ANNOTATION_LIMIT, Attempt, DiffLineSelection, REVIEW_FIELDS, ReviewAnnotation, ReviewEvidence,
    ReviewFailure, ViewerWriteScope, ViewerWrites, complete_read, review_nodes, subscribe,
};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, swift_integer};
use crate::reads::{Clock, Completion, ReadCoordinator, Subscription, Transport};
use crate::viewer::{
    ViewerActivity, ViewerEndpoints, ViewerReadError, field, object, optional, pull_request, string,
};
use crate::viewer_writes::DiffSide;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

const RECENT: &str = "confirmPullRequestReview";
const ANNOTATIONS: &str = "confirmPullRequestReviewAnnotations";
const ANNOTATION_FIELDS: &str = "reviewThreads(last: 100) {
  nodes { path originalLine originalStartLine diffSide startDiffSide
    comments(first: 1) { nodes { body pullRequestReview { id } } }
  }
}";

pub struct ReviewConfirmation {
    pub next: Result<ReviewConfirmationNext, ReviewFailure>,
    pub invalidated: Vec<Completion>,
}

/// A receipt can produce an immediate result, or the next explicit read.
pub enum ReviewConfirmationNext {
    Missing,
    Confirmed(Arc<ViewerActivity>),
    Recent(ReviewRecentRead),
    Annotations(ReviewAnnotationsRead),
}

pub struct ReviewRecentRead {
    attempt: Arc<Attempt>,
    subscription: Subscription,
}

pub struct ReviewAnnotationsRead {
    attempt: Arc<Attempt>,
    review: Arc<ViewerActivity>,
    subscription: Subscription,
}

impl ViewerWrites {
    /// Looks up the original command on the current viewer and lease.
    /// Only an unconfirmed receipt can start a read.
    pub fn begin_review_confirmation(
        &self,
        command_id: u128,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> ReviewConfirmation {
        let mut invalidated = Vec::new();
        let next = (|| {
            let Some(receipt) = self
                .review_receipts
                .iter()
                .find(|receipt| receipt.attempt.command_id == command_id)
            else {
                return Ok(ReviewConfirmationNext::Missing);
            };
            let attempt = &receipt.attempt;
            if !attempt.matches_endpoints(endpoints)
                || attempt.viewer.check(&mut context, reads).is_err()
            {
                return Ok(ReviewConfirmationNext::Missing);
            }
            if let Some(review) = &receipt.confirmed {
                return Ok(ReviewConfirmationNext::Confirmed(Arc::clone(review)));
            }
            let fields = format!("id reviews(last: 20) {{ nodes {{ {REVIEW_FIELDS} }} }}");
            let (subscription, cancelled) =
                subscribe(&attempt.viewer, endpoints, RECENT, &fields, reads);
            invalidated = cancelled;
            Ok(ReviewConfirmationNext::Recent(ReviewRecentRead {
                attempt: Arc::clone(attempt),
                subscription: subscription?,
            }))
        })();
        ReviewConfirmation { next, invalidated }
    }
}

impl ReviewRecentRead {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Looks for exactly one new matching review. Request its annotation evidence
    /// only when the original draft had annotations.
    pub fn finish(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        normalize: &impl Fn(&str) -> String,
    ) -> ReviewConfirmation {
        let mut invalidated = Vec::new();
        let next = (|| {
            if !self.attempt.matches_endpoints(endpoints)
                || self.attempt.viewer.check(&mut context, reads).is_err()
            {
                return Ok(ReviewConfirmationNext::Missing);
            }
            let bytes = complete_read(&self.attempt.viewer, self.subscription, completion)?;
            let Some(review) = find_review(&bytes, &self.attempt, fields, normalize)
                .map_err(ReviewFailure::Read)?
            else {
                return Ok(ReviewConfirmationNext::Missing);
            };
            let review = Arc::new(review);
            if self.attempt.request.annotations.is_empty() {
                context.viewer.record_conversation_review(&review.id);
                return Ok(ReviewConfirmationNext::Confirmed(review));
            }
            let (subscription, cancelled) = subscribe(
                &self.attempt.viewer,
                endpoints,
                ANNOTATIONS,
                ANNOTATION_FIELDS,
                reads,
            );
            invalidated = cancelled;
            Ok(ReviewConfirmationNext::Annotations(ReviewAnnotationsRead {
                attempt: self.attempt,
                review,
                subscription: subscription?,
            }))
        })();
        ReviewConfirmation { next, invalidated }
    }
}

impl ReviewAnnotationsRead {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Confirms only the original multiset of annotated coordinates and Markdown.
    pub fn finish(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        normalize: &impl Fn(&str) -> String,
    ) -> Result<Option<Arc<ViewerActivity>>, ReviewFailure> {
        if self.attempt.viewer.check(&mut context, reads).is_err() {
            return Ok(None);
        }
        let bytes = complete_read(&self.attempt.viewer, self.subscription, completion)?;
        let observed =
            find_annotations(&bytes, &self.review.id, normalize).map_err(ReviewFailure::Read)?;
        let expected = multiset(self.attempt.request.annotations.iter().cloned(), normalize);
        if observed != expected {
            return Ok(None);
        }
        context.viewer.record_conversation_review(&self.review.id);
        Ok(Some(self.review))
    }
}

fn find_review(
    bytes: &[u8],
    attempt: &Attempt,
    fields: &impl DetailFields,
    normalize: &impl Fn(&str) -> String,
) -> Result<Option<ViewerActivity>, ViewerReadError> {
    let (id, reviews) = pull_request(bytes, |pr| {
        let id = field(pr, "id", string)?;
        let reviews = review_nodes(pr)?
            .iter()
            .filter(|node| !node.is_null())
            .map(|node| ReviewEvidence::decode(node, fields))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((id, reviews))
    })?;
    if normalize(&id) != normalize(&attempt.request.revision.id) {
        return Ok(None);
    }
    let known: HashSet<_> = attempt.known_ids.iter().map(|id| normalize(id)).collect();
    let mut matches = reviews.into_iter().filter(|review| {
        !known.contains(&normalize(&review.activity.id))
            && review.matches(&attempt.request, normalize)
            && review.submitted_at.is_some_and(|time| {
                !attempt
                    .started
                    .duration_since(time)
                    .is_ok_and(|age| age > Duration::from_secs(1))
            })
    });
    let first = matches.next();
    Ok(first
        .filter(|_| matches.next().is_none())
        .map(|review| review.activity))
}

fn find_annotations(
    bytes: &[u8],
    review_id: &str,
    normalize: &impl Fn(&str) -> String,
) -> Result<HashMap<ReviewAnnotation, usize>, ViewerReadError> {
    let id = normalize(review_id);
    let annotations = pull_request(bytes, |pr| {
        let connection = field(pr, "reviewThreads", object)?;
        let nodes = field(connection, "nodes", Value::as_array)?;
        if nodes.len() > ANNOTATION_LIMIT {
            return Err(ViewerReadError::InvalidField("nodes"));
        }
        nodes
            .iter()
            .map(|node| annotation(node, &id, normalize))
            .collect::<Result<Vec<_>, _>>()
    })?;
    Ok(multiset(annotations.into_iter().flatten(), normalize))
}

fn annotation(
    node: &Value,
    id: &str,
    normalize: &impl Fn(&str) -> String,
) -> Result<Option<ReviewAnnotation>, ViewerReadError> {
    let path = field(node, "path", string)?;
    let end = optional(node, "originalLine", swift_integer)?;
    let start = optional(node, "originalStartLine", swift_integer)?;
    let end_side = field(node, "diffSide", Value::as_str)?;
    let start_side = optional(node, "startDiffSide", Value::as_str)?.unwrap_or(end_side);
    let comments = field(field(node, "comments", object)?, "nodes", Value::as_array)?;
    let mut comments = comments.iter().map(|comment| {
        let body = field(comment, "body", string)?;
        let review = optional(comment, "pullRequestReview", object)?
            .map(|review| field(review, "id", Value::as_str))
            .transpose()?;
        Ok::<_, ViewerReadError>((body, review))
    });
    let first = comments.next().transpose()?;
    for comment in comments {
        comment?;
    }
    let Some((body, Some(review))) = first else {
        return Ok(None);
    };
    if normalize(review) != id {
        return Ok(None);
    }
    let (Some(end), Some(start_side), Some(end_side)) = (
        end,
        DiffSide::from_github_name(start_side),
        DiffSide::from_github_name(end_side),
    ) else {
        return Ok(None);
    };
    Ok(
        DiffLineSelection::new(path, start.unwrap_or(end), end, start_side, end_side)
            .map(|selection| ReviewAnnotation { selection, body }),
    )
}

fn multiset(
    annotations: impl Iterator<Item = ReviewAnnotation>,
    normalize: &impl Fn(&str) -> String,
) -> HashMap<ReviewAnnotation, usize> {
    let mut counts = HashMap::new();
    for mut annotation in annotations {
        annotation.selection.normalize_path(normalize);
        annotation.body = normalize(&annotation.body);
        *counts.entry(annotation).or_default() += 1;
    }
    counts
}
