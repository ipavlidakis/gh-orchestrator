//! The third comment kind: the body of a review.

use super::*;

#[test]
fn a_review_body_edit_reads_the_review_and_posts_the_review_mutation() {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    summary(&mut run, scope);
    let mut node = comment("text");
    node["__typename"] = "PullRequestReview".into();
    run.answer(json!({"data": {"node": node}}));
    run.answer(json!({"data": {"action": {"comment": comment(DRAFT)}}}));
    let target = json!({"id": "c", "pullRequestID": "pr", "kind": "PullRequestReview"});
    let operation =
        json!({"updateComment": {"_0": target, "body": DRAFT, "expected": {"body": "text"}}});
    let outcome = run.send(scope, command(operation, Uuid::new_v4()));
    assert!(outcome.success, "{outcome:?}");
    let bodies = run.bodies.lock().unwrap();
    let query = bodies.last().unwrap()["query"].as_str().unwrap();
    assert!(query.contains("updatePullRequestReview(input:"), "{query}");
}
