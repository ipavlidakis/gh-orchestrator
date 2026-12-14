import GitHubCore

protocol PullRequestReviewSubmitting: Sendable {
    func submitReview(_ address: PullRequestAddress, request: PRReviewSubmission) async throws -> PRActivity
    func confirmReview(_ attempt: PRReviewUnconfirmed) async throws -> PRActivity?
}

extension GitHubCorePullRequestDetailService: PullRequestReviewSubmitting {
    func submitReview(_ address: PullRequestAddress, request: PRReviewSubmission) async throws -> PRActivity {
        try await client.submitPullRequestReview(address, request: request)
    }

    func confirmReview(_ attempt: PRReviewUnconfirmed) async throws -> PRActivity? {
        try await client.confirmPullRequestReview(attempt)
    }
}
