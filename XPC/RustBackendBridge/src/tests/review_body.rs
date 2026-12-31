//! The third comment kind: the body of a review.

use super::*;

const SUMMARY: &str =
    include_str!("../../../../Packages/RustGitHubCore/tests/fixtures/viewer/summary.response.json");
const REVIEW: &str = r#"{"data":{"node":{"__typename":"PullRequestReview","id":"PRR","body":"- [ ] go","url":"https://github.com/fixture/project/pull/1","createdAt":"2026-10-10T00:00:00.123Z","viewerCanUpdate":true,"pullRequest":{"id":"PR_fixture"}}}}"#;

/// The comment kind, the review and its pull request.
fn target() -> Vec<u8> {
    let mut input = vec![2];
    metadata::text(&mut input, "PRR");
    metadata::text(&mut input, "PR_fixture");
    input
}

#[test]
fn a_review_body_edit_reads_the_review_and_posts_the_review_mutation_once() {
    let reads = Reads::viewer();
    // The test conversion knows one date.
    let summary = reads.start_viewer(2, 5, &[]);
    reads.reply(&summary, SUMMARY.replace(".500Z", ".123Z").as_bytes());
    reads.terminal(2, 0);

    let mut edit = target();
    metadata::text(&mut edit, "- [x] go");
    metadata::text(&mut edit, "- [ ] go");
    edit.push(0);
    let preflight = reads.submit(3, 1, &edit);
    let (post, body) = reads.post(&preflight, REVIEW);
    assert!(body.contains("updatePullRequestReview(input: {pullRequestReviewId: $id"), "{body}");

    // A lost answer is read back and never sent again.
    assert_eq!(reads.send(viewer_writes::COMPLETE, post.token, 0, &[]), OK);
    let readback = reads.0.next().unwrap().0;
    reads.reply(&readback, REVIEW.as_bytes());
    assert_eq!(reads.failure(3), (41, 0));
}
