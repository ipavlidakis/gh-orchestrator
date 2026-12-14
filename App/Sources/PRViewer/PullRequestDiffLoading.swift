import GitHubCore

protocol PullRequestDiffLoading: Sendable {
    func diffSnapshot(_ address: PullRequestAddress, after: String?) async throws -> PRDiffSnapshot
    func diffRevision(_ address: PullRequestAddress) async throws -> PRDiffRevision
    func diffPatches(_ address: PullRequestAddress, page: Int) async throws -> [PRDiffPatch]
    func invalidateFiles(_ address: PullRequestAddress) async
    func invalidateViewedFilePage(_ address: PullRequestAddress, after: String?) async
    func recentReviewThreads(_ address: PullRequestAddress) async throws -> [PRThread]
    func setFileViewed(_ address: PullRequestAddress, path: String, viewed: Bool, expected: PRDiffRevision) async throws
    func addLineComment(_ address: PullRequestAddress, selection: PRDiffLineSelection, body: String, expected: PRDiffRevision) async throws -> PRComment
}

extension PullRequestDiffLoading {
    func invalidateFiles(_ address: PullRequestAddress) async {}
    func invalidateViewedFilePage(_ address: PullRequestAddress, after: String?) async {}
    func recentReviewThreads(_ address: PullRequestAddress) async throws -> [PRThread] { [] }
}
