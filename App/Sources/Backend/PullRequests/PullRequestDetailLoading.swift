import GitHubCoreModels

protocol PullRequestDetailLoading: Sendable {
    func summary(_ address: PullRequestAddress) async throws -> PRSummary
    func checks(_ address: PullRequestAddress, after: String?) async throws -> PRCheckPage
    func viewerChecks(_ address: PullRequestAddress, after: String?) async throws -> PullRequestViewerCheckPage
    func invalidate(_ address: PullRequestAddress, resources: Set<PRReadResource>) async
    func activity(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRActivity>
    func threads(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRThread>
    func replies(threadID: String, after: String?) async throws -> PRConnection<PRComment>
    func confirmComment(_ address: PullRequestAddress, threadID: String?, confirmation: PRCommentConfirmation) async throws -> PRComment?
    func addComment(pullRequestID: String, body: String) async throws -> PRComment
    func reply(threadID: String, body: String) async throws -> PRComment
    func deleteComment(commentID: String) async throws
    func setResolved(threadID: String, resolved: Bool) async throws -> PRThreadResolution
    func setReaction(subjectID: String, content: PRReactionContent, added: Bool) async throws -> PRReactionSubject
    func setDescriptionTask(_ address: PullRequestAddress, offset: Int, checked: Bool, expectedBody: String) async throws -> PRDescriptionUpdate
    func updateText(_ address: PullRequestAddress, title: String, body: String, expectedTitle: String, expectedBody: String) async throws -> PRTextUpdate
    func reviewers(_ address: PullRequestAddress, query: String, after: String?) async throws -> PRConnection<PRReviewer>
    func requestReviewers(_ address: PullRequestAddress, userIDs: [String]) async throws -> PRReviewersUpdate
    func merge(_ address: PullRequestAddress, request: PRMergeRequest) async throws -> PRMergeUpdate
}

extension PullRequestDetailLoading {
    func viewerChecks(_ address: PullRequestAddress, after: String?) async throws -> PullRequestViewerCheckPage {
        let page = try await checks(address, after: after)
        return PullRequestViewerCheckPage(
            headRefOid: page.headRefOid, checks: page.checks, actionsRevision: page.actionsRevision.map(PullRequestActionsRevision.inProcess)
        )
    }

    func invalidate(_ address: PullRequestAddress, resources: Set<PRReadResource>) async {}
    func confirmComment(_ address: PullRequestAddress, threadID: String?, confirmation: PRCommentConfirmation) async throws -> PRComment? { nil }
}
