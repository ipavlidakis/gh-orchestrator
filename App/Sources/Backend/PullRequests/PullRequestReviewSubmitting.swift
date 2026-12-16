import GitHubCoreModels

protocol PullRequestReviewSubmitting: Sendable {
    func submitReview(_ address: PullRequestAddress, request: PRReviewSubmission) async throws -> PRActivity
    func confirmReview(_ attempt: PullRequestReviewPending) async throws -> PRActivity?
}
