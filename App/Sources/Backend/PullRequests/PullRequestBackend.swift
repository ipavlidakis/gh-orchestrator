import GitHubCore

/// A window's feature service, created by the backend from its shared runtime.
actor PullRequestBackend: PullRequestDetailLoading, PullRequestDiffLoading {
    private let client: GitHubClient
    private let pinsWindowSession: Bool
    private var scopedClient: GitHubClient?

    init(client: GitHubClient, pinsWindowSession: Bool = true) {
        self.client = client
        self.pinsWindowSession = pinsWindowSession
    }

    private func sessionClient() async throws -> GitHubClient {
        if let scopedClient { return scopedClient }
        let pinned = try await client.authenticatedSessionClient()
        guard pinsWindowSession else { return pinned }
        // The first successful binding belongs to the window for its lifetime.
        if let scopedClient { return scopedClient }
        scopedClient = pinned
        return pinned
    }

    private func read<Value: Sendable>(
        _ operation: @Sendable (GitHubClient) async throws -> Value
    ) async throws -> Value {
        try await sessionClient().withAuthenticatedReads(operation)
    }

    func summary(_ address: PullRequestAddress) async throws -> PRSummary {
        try await read { try await $0.pullRequestSummary(address) }
    }

    func checks(_ address: PullRequestAddress, after: String?) async throws -> PRCheckPage {
        try await read { try await $0.pullRequestChecks(address, after: after) }
    }

    func invalidate(_ address: PullRequestAddress, resources: Set<PRReadResource>) async {
        guard let session = try? await sessionClient() else { return }
        await session.invalidatePullRequestReads(address, resources: resources)
    }

    func invalidateFiles(_ address: PullRequestAddress) async {
        await invalidate(address, resources: [.fileCatalog, .filePatches])
    }

    func activity(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRActivity> {
        try await read { try await $0.pullRequestActivity(address, after: after) }
    }

    func threads(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRThread> {
        try await read { try await $0.pullRequestReviewThreads(address, after: after) }
    }

    func replies(threadID: String, after: String?) async throws -> PRConnection<PRComment> {
        try await read { try await $0.reviewThreadReplies(threadID: threadID, after: after) }
    }

    func confirmComment(
        _ address: PullRequestAddress, threadID: String?, confirmation: PRCommentConfirmation
    ) async throws -> PRComment? {
        try await read { session in
            let comments = try await session.recentPullRequestComments(address, threadID: threadID)
            return confirmation.match(in: comments)
        }
    }

    func confirmLineComment(
        _ address: PullRequestAddress, selection: PRDiffLineSelection, confirmation: PRCommentConfirmation
    ) async throws -> PRComment? {
        try await read { session in
            let threads = try await session.recentPullRequestReviewThreads(address)
            let matching = threads.filter {
                $0.path == selection.path && ($0.line ?? $0.originalLine) == selection.end &&
                $0.diffSide == selection.endSide.rawValue &&
                (!selection.isRange || ($0.startLine == selection.start && $0.startDiffSide == selection.startSide.rawValue))
            }
            return confirmation.match(in: matching.flatMap(\.comments.nodes))
        }
    }

    func addComment(pullRequestID: String, body: String) async throws -> PRComment {
        try await sessionClient().addPullRequestComment(pullRequestID: pullRequestID, body: body)
    }

    func reply(threadID: String, body: String) async throws -> PRComment {
        try await sessionClient().replyToReviewThread(threadID: threadID, body: body)
    }

    func deleteComment(commentID: String) async throws {
        try await sessionClient().deletePullRequestComment(commentID: commentID)
    }

    func setResolved(threadID: String, resolved: Bool) async throws -> PRThreadResolution {
        try await sessionClient().setReviewThreadResolved(threadID: threadID, resolved: resolved)
    }

    func setReaction(subjectID: String, content: PRReactionContent, added: Bool) async throws -> PRReactionSubject {
        try await sessionClient().setPullRequestReaction(subjectID: subjectID, content: content, added: added)
    }

    func setDescriptionTask(_ address: PullRequestAddress, offset: Int, checked: Bool, expectedBody: String) async throws -> PRDescriptionUpdate {
        try await sessionClient().setPullRequestDescriptionTask(address, offset: offset, checked: checked, expectedBody: expectedBody)
    }

    func updateText(_ address: PullRequestAddress, title: String, body: String, expectedTitle: String, expectedBody: String) async throws -> PRTextUpdate {
        try await sessionClient().updatePullRequestText(address, title: title, body: body, expectedTitle: expectedTitle, expectedBody: expectedBody)
    }

    func reviewers(_ address: PullRequestAddress, query: String, after: String?) async throws -> PRConnection<PRReviewer> {
        try await read { try await $0.searchPullRequestReviewers(address, query: query, after: after) }
    }

    func requestReviewers(_ address: PullRequestAddress, userIDs: [String]) async throws -> PRReviewersUpdate {
        try await sessionClient().requestPullRequestReviewers(address, userIDs: userIDs)
    }

    func merge(_ address: PullRequestAddress, request: PRMergeRequest) async throws -> PRMergeUpdate {
        try await sessionClient().mergePullRequest(address, request: request)
    }

    func diffSnapshot(_ address: PullRequestAddress, after: String?) async throws -> PRDiffSnapshot {
        try await read { try await $0.pullRequestDiff(address, after: after) }
    }

    func diffPatches(_ address: PullRequestAddress, page: Int, expected: PRDiffRevision) async throws -> [PRDiffPatch] {
        try await read { session in
            let patches = try await session.pullRequestDiffPatches(address, page: page)
            // REST file pages do not identify their base or head.
            guard try await session.pullRequestDiffRevision(address) == expected else {
                throw PullRequestDiffRevisionChanged()
            }
            return patches
        }
    }

    func fileViewed(_ address: PullRequestAddress, path: String, after: String?, expected: PRDiffRevision) async throws -> Bool {
        try await read { session in
            await session.invalidatePullRequestReads(address, resources: [.fileCatalogPage(after: after)])
            let snapshot = try await session.pullRequestDiff(address, after: after)
            return try snapshot.confirmedViewedState(path: path, expected: expected)
        }
    }

    func setFileViewed(_ address: PullRequestAddress, path: String, viewed: Bool, expected: PRDiffRevision) async throws {
        try await sessionClient().setPullRequestFileViewed(address, path: path, viewed: viewed, expected: expected)
    }

    func addLineComment(_ address: PullRequestAddress, selection: PRDiffLineSelection, body: String, expected: PRDiffRevision) async throws -> PRComment {
        try await sessionClient().addPullRequestLineComment(address, selection: selection, body: body, expected: expected)
    }
}

extension PullRequestBackend: PullRequestReviewSubmitting {
    func submitReview(_ address: PullRequestAddress, request: PRReviewSubmission) async throws -> PRActivity {
        try await sessionClient().submitPullRequestReview(address, request: request)
    }

    func confirmReview(_ attempt: PullRequestReviewPending) async throws -> PRActivity? {
        guard case .inProcess(let attempt) = attempt else { return nil }
        return try await confirmReview(attempt)
    }

    func confirmReview(_ attempt: PRReviewUnconfirmed) async throws -> PRActivity? {
        try await read { try await $0.confirmPullRequestReview(attempt) }
    }
}

extension PullRequestBackend: PullRequestLifecycleEditing {
    func lifecycleStatus(_ address: PullRequestAddress) async throws -> PRLifecycleStatus {
        try await read { try await $0.pullRequestLifecycleStatus(address) }
    }

    func updateLifecycle(_ address: PullRequestAddress, action: PRLifecycleAction, expected: PRLifecycleStatus) async throws -> PRLifecycleStatus {
        try await sessionClient().updatePullRequestLifecycle(address, action: action, expected: expected)
    }

    func comment(_ target: PRCommentTarget) async throws -> PRComment {
        try await read { try await $0.pullRequestComment(target) }
    }

    func updateComment(_ target: PRCommentTarget, body: String, expected: PRCommentVersion) async throws -> PRComment {
        try await sessionClient().updatePullRequestComment(target, body: body, expected: expected)
    }
}

extension PullRequestBackend: ActionsCheckProviding {
    func loadActionsCheckDetails(
        for revision: PullRequestActionsRevision, target: ActionsCheckTarget
    ) async throws -> ActionsCheckDetails {
        guard case .inProcess(let stamp) = revision else { throw BackendXPCFailure.staleReference }
        return try await read { try await $0.loadActionsCheckDetails(for: stamp, target: target) }
    }

    func loadActionsJobLog(for details: ActionsCheckDetails) async throws -> ActionsJobLog {
        try await read { try await $0.loadActionsJobLog(for: details) }
    }

    func rerunFailedActionsJobs(for details: ActionsCheckDetails) async throws {
        try await sessionClient().rerunFailedActionsJobs(for: details)
    }
}
