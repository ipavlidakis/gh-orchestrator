import GitHubCore

struct GitHubCorePullRequestDetailService: PullRequestDetailLoading, PullRequestDiffLoading, ActionsCheckProviding {
    typealias Revision = DashboardPullRequestRevision
    let client: GitHubClient
    var actionsCheckClient: GitHubClient { client }

    func summary(_ address: PullRequestAddress) async throws -> PRSummary {
        try await client.pullRequestSummary(address)
    }

    func checks(_ address: PullRequestAddress, after: String?) async throws -> PRCheckPage {
        try await client.pullRequestChecks(address, after: after)
    }

    func invalidate(_ address: PullRequestAddress, resources: Set<PRReadResource>) async {
        await client.invalidatePullRequestReads(address, resources: resources)
    }

    func invalidateFiles(_ address: PullRequestAddress) async {
        await invalidate(address, resources: [.fileCatalog, .filePatches])
    }

    func invalidateViewedFilePage(_ address: PullRequestAddress, after: String?) async {
        await invalidate(address, resources: [.fileCatalogPage(after: after)])
    }

    func activity(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRActivity> {
        try await client.pullRequestActivity(address, after: after)
    }

    func threads(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRThread> {
        try await client.pullRequestReviewThreads(address, after: after)
    }

    func replies(threadID: String, after: String?) async throws -> PRConnection<PRComment> {
        try await client.reviewThreadReplies(threadID: threadID, after: after)
    }

    func recentComments(_ address: PullRequestAddress, threadID: String?) async throws -> [PRComment] {
        try await client.recentPullRequestComments(address, threadID: threadID)
    }

    func recentReviewThreads(_ address: PullRequestAddress) async throws -> [PRThread] {
        try await client.recentPullRequestReviewThreads(address)
    }

    func addComment(pullRequestID: String, body: String) async throws -> PRComment {
        try await client.addPullRequestComment(pullRequestID: pullRequestID, body: body)
    }

    func reply(threadID: String, body: String) async throws -> PRComment {
        try await client.replyToReviewThread(threadID: threadID, body: body)
    }

    func deleteComment(commentID: String) async throws {
        try await client.deletePullRequestComment(commentID: commentID)
    }

    func setResolved(threadID: String, resolved: Bool) async throws -> PRThreadResolution {
        try await client.setReviewThreadResolved(threadID: threadID, resolved: resolved)
    }

    func setReaction(subjectID: String, content: PRReactionContent, added: Bool) async throws -> PRReactionSubject {
        try await client.setPullRequestReaction(subjectID: subjectID, content: content, added: added)
    }

    func setDescriptionTask(_ address: PullRequestAddress, offset: Int, checked: Bool, expectedBody: String) async throws -> PRDescriptionUpdate {
        try await client.setPullRequestDescriptionTask(address, offset: offset, checked: checked, expectedBody: expectedBody)
    }

    func updateText(_ address: PullRequestAddress, title: String, body: String, expectedTitle: String, expectedBody: String) async throws -> PRTextUpdate {
        try await client.updatePullRequestText(address, title: title, body: body, expectedTitle: expectedTitle, expectedBody: expectedBody)
    }

    func reviewers(_ address: PullRequestAddress, query: String, after: String?) async throws -> PRConnection<PRReviewer> {
        try await client.searchPullRequestReviewers(address, query: query, after: after)
    }

    func requestReviewers(_ address: PullRequestAddress, userIDs: [String]) async throws -> PRReviewersUpdate {
        try await client.requestPullRequestReviewers(address, userIDs: userIDs)
    }

    func merge(_ address: PullRequestAddress, request: PRMergeRequest) async throws -> PRMergeUpdate {
        try await client.mergePullRequest(address, request: request)
    }

    func diffSnapshot(_ address: PullRequestAddress, after: String?) async throws -> PRDiffSnapshot {
        try await client.pullRequestDiff(address, after: after)
    }

    func diffRevision(_ address: PullRequestAddress) async throws -> PRDiffRevision {
        try await client.pullRequestDiffRevision(address)
    }

    func diffPatches(_ address: PullRequestAddress, page: Int) async throws -> [PRDiffPatch] {
        try await client.pullRequestDiffPatches(address, page: page)
    }

    func setFileViewed(_ address: PullRequestAddress, path: String, viewed: Bool, expected: PRDiffRevision) async throws {
        try await client.setPullRequestFileViewed(address, path: path, viewed: viewed, expected: expected)
    }

    func addLineComment(_ address: PullRequestAddress, selection: PRDiffLineSelection, body: String, expected: PRDiffRevision) async throws -> PRComment {
        try await client.addPullRequestLineComment(address, selection: selection, body: body, expected: expected)
    }
}
