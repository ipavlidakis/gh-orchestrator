use super::wire::{Activity, Page, ReviewRequest};
use std::collections::BTreeSet;

pub(super) fn latest_reviews<'a>(
    activity: &'a [Activity],
    requests: Option<&Page<ReviewRequest>>,
) -> Vec<&'a Activity> {
    let mut seen: BTreeSet<String> = requests
        .into_iter()
        .flat_map(|page| &page.nodes)
        .filter_map(|row| row.requested_reviewer.as_ref()?.login.as_ref())
        .map(|login| format!("login:{}", login.to_lowercase()))
        .collect();
    let mut reviews: Vec<_> = activity
        .iter()
        .rev()
        .filter(|row| {
            row.kind == "PullRequestReview"
                && seen.insert(row.author.as_ref().map_or_else(
                    || format!("review:{}", row.id),
                    |actor| format!("login:{}", actor.login.to_lowercase()),
                ))
        })
        .collect();
    reviews.reverse();
    reviews
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pending_reviewers_replace_old_reviews_and_latest_review_wins() {
        let activity: Vec<Activity> = serde_json::from_value(json!([
            {"id":"old","kind":"PullRequestReview","body":"","createdAt":0,"author":{"login":"SAM"}},
            {"id":"pending","kind":"PullRequestReview","body":"","createdAt":1,"author":{"login":"Lee"}},
            {"id":"current","kind":"PullRequestReview","body":"","createdAt":2,"author":{"login":"sam"}},
            {"id":"comment","kind":"IssueComment","body":"","createdAt":3,"author":{"login":"Jo"}}
        ])).unwrap();
        let requests: Page<ReviewRequest> = serde_json::from_value(json!({
            "nodes":[{"id":"request","requestedReviewer":{"login":"lee"}},
                     {"id":"team","requestedReviewer":{"__typename":"Team"}}],
            "pageInfo":{"hasNextPage":false}
        }))
        .unwrap();
        let ids: Vec<_> = latest_reviews(&activity, Some(&requests))
            .iter()
            .map(|row| row.id.as_str())
            .collect();
        assert_eq!(ids, ["current"]);
    }
}
