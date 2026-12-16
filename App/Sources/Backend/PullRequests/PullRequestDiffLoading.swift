import GitHubCoreModels

protocol PullRequestDiffLoading: Sendable {
    func diffSnapshot(_ address: PullRequestAddress, after: String?) async throws -> PRDiffSnapshot
    func diffPatches(_ address: PullRequestAddress, page: Int, expected: PRDiffRevision) async throws -> [PRDiffPatch]
    func invalidateFiles(_ address: PullRequestAddress) async
    func fileViewed(_ address: PullRequestAddress, path: String, after: String?, expected: PRDiffRevision) async throws -> Bool
    func confirmLineComment(_ address: PullRequestAddress, selection: PRDiffLineSelection, confirmation: PRCommentConfirmation) async throws -> PRComment?
    func setFileViewed(_ address: PullRequestAddress, path: String, viewed: Bool, expected: PRDiffRevision) async throws
    func addLineComment(_ address: PullRequestAddress, selection: PRDiffLineSelection, body: String, expected: PRDiffRevision) async throws -> PRComment
}

extension PullRequestDiffLoading {
    func invalidateFiles(_ address: PullRequestAddress) async {}
    func fileViewed(_ address: PullRequestAddress, path: String, after: String?, expected: PRDiffRevision) async throws -> Bool {
        try await diffSnapshot(address, after: after).confirmedViewedState(path: path, expected: expected)
    }

    func confirmLineComment(_ address: PullRequestAddress, selection: PRDiffLineSelection, confirmation: PRCommentConfirmation) async throws -> PRComment? { nil }
}

extension PRDiffSnapshot {
    func confirmedViewedState(path: String, expected: PRDiffRevision) throws -> Bool {
        guard revision == expected, let file = files.nodes.first(where: { $0.path == path }) else {
            throw PullRequestDiffRevisionChanged()
        }
        return file.isViewed
    }
}
