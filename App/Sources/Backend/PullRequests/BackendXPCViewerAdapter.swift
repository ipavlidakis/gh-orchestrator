import Foundation
import GitHubCoreModels

/// A viewer window backed by the request facade pinned to its original account.
struct BackendXPCViewerAdapter: PullRequestDetailLoading, PullRequestDiffLoading,
    PullRequestReviewSubmitting, PullRequestLifecycleEditing, ActionsCheckProviding {
    let address: PullRequestAddress
    let requests: any XPCBackendRequesting
    let actions: (any ActionsCheckProviding<PullRequestActionsRevision>)?

    func summary(_ address: PullRequestAddress) async throws -> PRSummary {
        guard case .summary(let value) = try await read(.summary, address: address) else { throw BackendXPCFailure.invalidMessage }
        return value
    }

    func checks(_ address: PullRequestAddress, after: String?) async throws -> PRCheckPage {
        let value = try await viewerChecks(address, after: after)
        return PRCheckPage(headRefOid: value.headRefOid, checks: value.checks)
    }

    func viewerChecks(_ address: PullRequestAddress, after: String?) async throws -> PullRequestViewerCheckPage {
        guard case .checks(let value) = try await read(.checks(after: after), address: address) else {
            throw BackendXPCFailure.invalidMessage
        }
        return PullRequestViewerCheckPage(
            headRefOid: value.headRefOid, checks: value.checks, actionsRevision: value.actionsReference.map(PullRequestActionsRevision.xpc)
        )
    }

    func invalidate(_ address: PullRequestAddress, resources: Set<PRReadResource>) async {
        _ = try? await read(.invalidate(resources: resources), address: address)
    }

    func activity(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRActivity> {
        guard case .activity(let value) = try await read(.activity(after: after), address: address) else {
            throw BackendXPCFailure.invalidMessage
        }
        return value
    }

    func threads(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRThread> {
        guard case .threads(let value) = try await read(.threads(after: after), address: address) else {
            throw BackendXPCFailure.invalidMessage
        }
        return value
    }

    func replies(threadID: String, after: String?) async throws -> PRConnection<PRComment> {
        guard case .replies(let value) = try await read(.replies(threadID: threadID, after: after)) else {
            throw BackendXPCFailure.invalidMessage
        }
        return value
    }

    func confirmComment(
        _ address: PullRequestAddress, threadID: String?, confirmation: PRCommentConfirmation
    ) async throws -> PRComment? {
        let result = try await read(.confirmComment(threadID: threadID, confirmation: confirmation), address: address)
        guard case .confirmedComment(let value) = result else { throw BackendXPCFailure.invalidMessage }
        return value
    }

    func addComment(pullRequestID: String, body: String) async throws -> PRComment {
        try await writeComment(.addComment(pullRequestID: pullRequestID, body: body))
    }

    func reply(threadID: String, body: String) async throws -> PRComment {
        try await writeComment(.reply(threadID: threadID, body: body))
    }

    func deleteComment(commentID: String) async throws {
        guard case .acknowledged = try await write(.deleteComment(commentID: commentID)) else { throw PRWriteUnconfirmed() }
    }

    func setResolved(threadID: String, resolved: Bool) async throws -> PRThreadResolution {
        guard case .resolution(let value) = try await write(.setResolved(threadID: threadID, resolved: resolved)) else {
            throw PRWriteUnconfirmed()
        }
        return value
    }

    func setReaction(subjectID: String, content: PRReactionContent, added: Bool) async throws -> PRReactionSubject {
        guard case .reaction(let value) = try await write(.setReaction(subjectID: subjectID, content: content, added: added)) else {
            throw PRWriteUnconfirmed()
        }
        return value
    }

    func setDescriptionTask(
        _ address: PullRequestAddress, offset: Int, checked: Bool, expectedBody: String
    ) async throws -> PRDescriptionUpdate {
        let result = try await write(.setDescriptionTask(offset: offset, checked: checked, expectedBody: expectedBody), address: address)
        guard case .description(let value) = result else { throw PRWriteUnconfirmed() }
        return value
    }

    func updateText(
        _ address: PullRequestAddress, title: String, body: String, expectedTitle: String, expectedBody: String
    ) async throws -> PRTextUpdate {
        let operation = BackendXPCViewerWrite.Operation.updateText(
            title: title, body: body, expectedTitle: expectedTitle, expectedBody: expectedBody
        )
        guard case .text(let value) = try await write(operation, address: address) else { throw PRWriteUnconfirmed() }
        return value
    }

    func reviewers(_ address: PullRequestAddress, query: String, after: String?) async throws -> PRConnection<PRReviewer> {
        guard case .reviewers(let value) = try await read(.reviewers(query: query, after: after), address: address) else {
            throw BackendXPCFailure.invalidMessage
        }
        return value
    }

    func requestReviewers(_ address: PullRequestAddress, userIDs: [String]) async throws -> PRReviewersUpdate {
        guard case .reviewers(let value) = try await write(.requestReviewers(userIDs: userIDs), address: address) else {
            throw PRWriteUnconfirmed()
        }
        return value
    }

    func merge(_ address: PullRequestAddress, request: PRMergeRequest) async throws -> PRMergeUpdate {
        guard case .merge(let value) = try await write(.merge(request), address: address) else { throw PRWriteUnconfirmed() }
        return value
    }

    func diffSnapshot(_ address: PullRequestAddress, after: String?) async throws -> PRDiffSnapshot {
        guard case .files(let value) = try await read(.files(after: after), address: address) else { throw BackendXPCFailure.invalidMessage }
        return value
    }

    func diffPatches(_ address: PullRequestAddress, page: Int, expected: PRDiffRevision) async throws -> [PRDiffPatch] {
        let page = BackendXPCViewerPatchPage(id: UUID(), number: page, revision: expected)
        var bytes = Data()
        var offset: Int? = 0
        while let current = offset {
            try Task.checkCancellation()
            let result = try await read(.patchPage(page, offset: current), address: address)
            guard case .patchPage(let chunk) = result, chunk.isValid(for: page, offset: current) else {
                throw BackendXPCFailure.invalidMessage
            }
            bytes.append(chunk.bytes)
            offset = chunk.nextOffset
        }
        try Task.checkCancellation()
#if BACKEND_NATIVE_PROBE
        let isProfiling = BackendNativeProbeEvents.isMeasuringFirstPatch
        if isProfiling {
            BackendNativeProbeEvents.emit("patchPageDecode", fields: ["page": page.number, "bytes": bytes.count])
        }
#endif
        let patches = try BackendXPCCodec.decode([PRDiffPatch].self, from: bytes, limit: BackendXPCViewerPatchPage.maximumBytes)
#if BACKEND_NATIVE_PROBE
        if isProfiling { BackendNativeProbeEvents.emit("patchPageDecoded", fields: ["page": page.number]) }
#endif
        return patches
    }

    func invalidateFiles(_ address: PullRequestAddress) async {
        await invalidate(address, resources: [.fileCatalog, .filePatches])
    }

    func fileViewed(_ address: PullRequestAddress, path: String, after: String?, expected: PRDiffRevision) async throws -> Bool {
        let result = try await read(.fileViewed(path: path, after: after, expected: expected), address: address)
        guard case .fileViewed(let viewed) = result else { throw BackendXPCFailure.invalidMessage }
        return viewed
    }

    func confirmLineComment(
        _ address: PullRequestAddress, selection: PRDiffLineSelection, confirmation: PRCommentConfirmation
    ) async throws -> PRComment? {
        let result = try await read(.confirmLineComment(selection: selection, confirmation: confirmation), address: address)
        guard case .confirmedComment(let value) = result else { throw BackendXPCFailure.invalidMessage }
        return value
    }

    func setFileViewed(_ address: PullRequestAddress, path: String, viewed: Bool, expected: PRDiffRevision) async throws {
        let result = try await write(.setFileViewed(path: path, viewed: viewed, expected: expected), address: address)
        guard case .acknowledged = result else { throw PRWriteUnconfirmed() }
    }

    func addLineComment(
        _ address: PullRequestAddress, selection: PRDiffLineSelection, body: String, expected: PRDiffRevision
    ) async throws -> PRComment {
        try await writeComment(.addLineComment(selection: selection, body: body, expected: expected), address: address)
    }

    func submitReview(_ address: PullRequestAddress, request: PRReviewSubmission) async throws -> PRActivity {
        let id = UUID()
        do {
            guard case .review(let value) = try await write(.submitReview(request), address: address, id: id) else {
                throw PRWriteUnconfirmed()
            }
            return value
        } catch is PRWriteUnconfirmed {
            throw PullRequestReviewPending.xpc(address: address, command: id)
        }
    }

    func confirmReview(_ attempt: PullRequestReviewPending) async throws -> PRActivity? {
        guard case .xpc(let address, let id) = attempt else { return nil }
        guard case .confirmedReview(let value) = try await read(.confirmReview(attempt: id), address: address) else {
            throw BackendXPCFailure.invalidMessage
        }
        return value
    }

    func lifecycleStatus(_ address: PullRequestAddress) async throws -> PRLifecycleStatus {
        guard case .lifecycleStatus(let value) = try await read(.lifecycleStatus, address: address) else {
            throw BackendXPCFailure.invalidMessage
        }
        return value
    }

    func updateLifecycle(
        _ address: PullRequestAddress, action: PRLifecycleAction, expected: PRLifecycleStatus
    ) async throws -> PRLifecycleStatus {
        let result = try await write(.updateLifecycle(action: action, expected: expected), address: address)
        guard case .lifecycle(let value) = result else { throw PRWriteUnconfirmed() }
        return value
    }

    func comment(_ target: PRCommentTarget) async throws -> PRComment {
        guard case .comment(let value) = try await read(.comment(target)) else { throw BackendXPCFailure.invalidMessage }
        return value
    }

    func updateComment(_ target: PRCommentTarget, body: String, expected: PRCommentVersion) async throws -> PRComment {
        try await writeComment(.updateComment(target, body: body, expected: expected))
    }

    func loadActionsCheckDetails(for revision: PullRequestActionsRevision, target: ActionsCheckTarget) async throws -> ActionsCheckDetails {
        guard let actions else { throw BackendXPCFailure.unavailable }
        return try await actions.loadActionsCheckDetails(for: revision, target: target)
    }

    func loadActionsJobLog(for details: ActionsCheckDetails) async throws -> ActionsJobLog {
        guard let actions else { throw BackendXPCFailure.unavailable }
        return try await actions.loadActionsJobLog(for: details)
    }

    func rerunFailedActionsJobs(for details: ActionsCheckDetails) async throws {
        guard let actions else { throw BackendXPCFailure.unavailable }
        try await actions.rerunFailedActionsJobs(for: details)
    }

    private func read(
        _ operation: BackendXPCViewerRead.Operation, address: PullRequestAddress? = nil
    ) async throws -> BackendXPCViewerReadResult {
        guard address == nil || address == self.address else { throw BackendXPCFailure.staleReference }
        let request = BackendXPCViewerRead(address: BackendXPCAddress(viewerAddress: self.address), operation: operation)
        do {
            guard case .viewer(let result) = try await requests.read(.viewer(request)), request.accepts(result) else {
                throw BackendXPCFailure.invalidMessage
            }
            return result
        } catch let failure as BackendXPCFailure {
            throw viewerError(failure)
        }
    }

    private func write(
        _ operation: BackendXPCViewerWrite.Operation, address: PullRequestAddress? = nil, id: UUID = UUID()
    ) async throws -> BackendXPCViewerWriteResult {
        guard address == nil || address == self.address else { throw BackendXPCFailure.staleReference }
        let request = BackendXPCViewerWrite(address: BackendXPCAddress(viewerAddress: self.address), operation: operation)
        do {
            guard case .viewer(let result) = try await requests.write(.viewer(request), id: id), request.accepts(result) else {
                throw PRWriteUnconfirmed()
            }
            return result
        } catch let failure as BackendXPCFailure {
            if case .uncertain = failure { throw PRWriteUnconfirmed() }
            throw viewerError(failure)
        }
    }

    private func writeComment(
        _ operation: BackendXPCViewerWrite.Operation, address: PullRequestAddress? = nil
    ) async throws -> PRComment {
        guard case .comment(let value) = try await write(operation, address: address) else { throw PRWriteUnconfirmed() }
        return value
    }

    private func viewerError(_ failure: BackendXPCFailure) -> any Error {
        switch failure {
        case .viewer(.diffRevisionChanged): PullRequestDiffRevisionChanged()
        case .viewer(.actionRejected(let error)): error
        case .viewer(.reviewRejected(let error)): error
        case .viewer(.fileViewedGraphQL), .viewer(.scopeMissing): appGitHubError(.graphQLRejected)
        case .viewer(.gitHub(let failure, _)): appGitHubError(failure)
        case .cancelled: CancellationError()
        default: failure
        }
    }

    private func appGitHubError(_ failure: BackendXPCViewerGitHubFailure) -> any Error {
        let message = failure.localizedDescription
        switch failure {
        case .missingSession: return GitHubAPIClientError.missingSession
        case .transportUnavailable: return GitHubAPIClientError.transportFailed(message: message)
        case .httpStatus(let status): return GitHubAPIClientError.requestFailed(statusCode: status, message: message)
        case .graphQLRejected: return GitHubAPIClientError.graphQLRequestFailed(messages: [message])
        case .invalidResponse: return GitHubAPIClientError.invalidResponse(message: message)
        case .throttled: return failure
        }
    }
}
