import Foundation
import GitHubCore

/// Routes the signed viewer protocol through the helper's authenticated pull request backend.
actor BackendXPCViewerService {
    private struct ActionsRevision {
        let reference: BackendXPCReference
        let stamp: DashboardPullRequestRevision
    }

    private struct ReviewReceipt {
        enum Outcome {
            case confirmed(PRActivity)
            case unconfirmed(PRReviewUnconfirmed)
        }

        let id: UUID
        let address: PullRequestAddress
        let generation: BackendXPCGeneration
        let outcome: Outcome
    }

    private let backend: PullRequestBackend
    private let incarnation: UUID
    private var patches = BackendXPCViewerPatchTransfers()
    private var actions: [ActionsRevision] = []
    private var reviews: [ReviewReceipt] = []

    init(backend: PullRequestBackend, incarnation: UUID) {
        self.backend = backend
        self.incarnation = incarnation
    }

    func read(_ request: BackendXPCViewerRead, generation: BackendXPCGeneration) async throws -> BackendXPCViewerReadResult {
        guard let address = request.address.viewerAddress else { throw BackendXPCFailure.invalidMessage }
        do {
            switch request.operation {
            case .summary:
                return .summary(try await backend.summary(address))
            case .checks(let after):
                let page = try await backend.checks(address, after: after)
                try Task.checkCancellation()
                let reference = page.actionsRevision.flatMap { issueActionsReference($0, generation: generation) }
                return .checks(BackendXPCViewerCheckPage(
                    headRefOid: page.headRefOid, checks: page.checks, actionsReference: reference
                ))
            case .activity(let after):
                return .activity(try await backend.activity(address, after: after))
            case .threads(let after):
                return .threads(try await backend.threads(address, after: after))
            case .replies(let threadID, let after):
                return .replies(try await backend.replies(threadID: threadID, after: after))
            case .confirmComment(let threadID, let confirmation):
                return .confirmedComment(try await backend.confirmComment(address, threadID: threadID, confirmation: confirmation))
            case .confirmLineComment(let selection, let confirmation):
                return .confirmedComment(try await backend.confirmLineComment(address, selection: selection, confirmation: confirmation))
            case .confirmFileComment, .labels, .milestones, .projects, .teams, .projectItems, .reviewRequests:
                throw BackendXPCFailure.unavailable
            case .reviewers(let query, let after):
                return .reviewers(try await backend.reviewers(address, query: query, after: after))
            case .files(let after):
                return .files(try await backend.diffSnapshot(address, after: after))
            case .patchPage(let page, let offset):
                return .patchPage(try await patchChunk(address, page: page, offset: offset, generation: generation))
            case .fileText:
                throw BackendXPCFailure.unavailable
            case .fileViewed(let path, let after, let expected):
                return .fileViewed(try await backend.fileViewed(address, path: path, after: after, expected: expected))
            case .confirmReview(let id):
                return .confirmedReview(try await confirmReview(id: id, address: address, generation: generation))
            case .lifecycleStatus:
                return .lifecycleStatus(try await backend.lifecycleStatus(address))
            case .comment(let target):
                return .comment(try await backend.comment(target))
            case .invalidate(let resources):
                await backend.invalidate(address, resources: resources)
                return .invalidated
            }
        } catch {
            throw featureFailure(error)
        }
    }

    func write(
        _ request: BackendXPCViewerWrite, id: UUID, generation: BackendXPCGeneration
    ) async throws -> BackendXPCViewerWriteResult {
        guard let address = request.address.viewerAddress else { throw BackendXPCFailure.invalidMessage }
        do {
            switch request.operation {
            case .addComment(let pullRequestID, let body):
                return .comment(try await backend.addComment(pullRequestID: pullRequestID, body: body))
            case .reply(let threadID, let body):
                return .comment(try await backend.reply(threadID: threadID, body: body))
            case .deleteComment(let commentID):
                try await backend.deleteComment(commentID: commentID)
                return .acknowledged
            case .setResolved(let threadID, let resolved):
                return .resolution(try await backend.setResolved(threadID: threadID, resolved: resolved))
            case .setReaction(let subjectID, let content, let added):
                return .reaction(try await backend.setReaction(subjectID: subjectID, content: content, added: added))
            case .setDescriptionTask(let offset, let checked, let expectedBody):
                return .description(try await backend.setDescriptionTask(address, offset: offset, checked: checked, expectedBody: expectedBody))
            case .updateText(let title, let body, let expectedTitle, let expectedBody):
                return .text(try await backend.updateText(address, title: title, body: body, expectedTitle: expectedTitle, expectedBody: expectedBody))
            case .requestReviewers(let userIDs):
                return .reviewers(try await backend.requestReviewers(address, userIDs: userIDs))
            case .merge(let merge):
                return .merge(try await backend.merge(address, request: merge))
            case .setFileViewed(let path, let viewed, let expected):
                try await backend.setFileViewed(address, path: path, viewed: viewed, expected: expected)
                return .acknowledged
            case .addLineComment(let selection, let body, let expected):
                return .comment(try await backend.addLineComment(address, selection: selection, body: body, expected: expected))
            case .addFileComment, .updateReviewers, .setAssignees, .setLabels, .setMilestone, .addProjectItem, .removeProjectItem,
                 .setProjectStatus:
                throw BackendXPCFailure.unavailable
            case .submitReview(let review):
                return .review(try await submitReview(review, id: id, address: address, generation: generation))
            case .updateLifecycle(let action, let expected):
                return .lifecycle(try await backend.updateLifecycle(address, action: action, expected: expected))
            case .updateComment(let target, let body, let expected):
                return .comment(try await backend.updateComment(target, body: body, expected: expected))
            }
        } catch {
            throw featureFailure(error)
        }
    }

    func resolveActionsRevision(
        _ reference: BackendXPCReference, generation: BackendXPCGeneration
    ) throws -> DashboardPullRequestRevision {
        guard reference.incarnation == incarnation, reference.generation == generation else {
            throw BackendXPCFailure.expiredReference
        }
        guard let revision = actions.first(where: { $0.reference == reference }) else {
            throw BackendXPCFailure.staleReference
        }
        return revision.stamp
    }

    func retireAccount(_ account: UUID) {
        retire { $0.account == account }
    }

    func retireConfiguration(_ generation: BackendXPCGeneration) {
        retire { $0 == generation }
    }

    private func retire(where matches: (BackendXPCGeneration) -> Bool) {
        actions.removeAll { matches($0.reference.generation) }
        reviews.removeAll { matches($0.generation) }
        patches.retire(where: matches)
    }

    private func issueActionsReference(
        _ stamp: DashboardPullRequestRevision, generation: BackendXPCGeneration
    ) -> BackendXPCReference? {
        guard let head = stamp.headOID else { return nil }
        if let index = actions.firstIndex(where: { $0.stamp == stamp && $0.reference.generation == generation }) {
            let revision = actions.remove(at: index)
            actions.append(revision)
            return revision.reference
        }
        let address = BackendXPCAddress(viewerAddress: stamp.address)
        let reference = BackendXPCReference(incarnation: incarnation, generation: generation, scope: .pullRequest(address),
                                            id: UUID(), address: address, head: head, base: nil)
        if actions.count == 256 { actions.removeFirst() }
        actions.append(ActionsRevision(reference: reference, stamp: stamp))
        return reference
    }

    private func submitReview(
        _ review: PRReviewSubmission, id: UUID, address: PullRequestAddress, generation: BackendXPCGeneration
    ) async throws -> PRActivity {
        do {
            let result = try await backend.submitReview(address, request: review)
            recordReview(.confirmed(result), id: id, address: address, generation: generation)
            return result
        } catch let attempt as PRReviewUnconfirmed {
            recordReview(.unconfirmed(attempt), id: id, address: address, generation: generation)
            // The common write envelope marks the outcome uncertain and returns the original command ID.
            throw attempt
        }
    }

    private func recordReview(
        _ outcome: ReviewReceipt.Outcome, id: UUID, address: PullRequestAddress, generation: BackendXPCGeneration
    ) {
        guard !Task.isCancelled else { return }
        if reviews.count == 32 { reviews.removeFirst() }
        reviews.append(ReviewReceipt(id: id, address: address, generation: generation, outcome: outcome))
    }

    private func confirmReview(id: UUID, address: PullRequestAddress, generation: BackendXPCGeneration) async throws -> PRActivity? {
        guard let receipt = reviews.first(where: {
            $0.id == id && $0.address == address && $0.generation == generation
        }) else { return nil }
        switch receipt.outcome {
        case .confirmed(let activity): return activity
        case .unconfirmed(let attempt): return try await backend.confirmReview(attempt)
        }
    }

    private func patchChunk(
        _ address: PullRequestAddress, page: BackendXPCViewerPatchPage, offset: Int, generation: BackendXPCGeneration
    ) async throws -> BackendXPCViewerPatchChunk {
        guard (1...30).contains(page.number), offset >= 0, offset < BackendXPCViewerPatchPage.maximumBytes else {
            throw BackendXPCFailure.invalidMessage
        }
        let key = BackendXPCViewerPatchTransfers.Key(address: address, page: page, generation: generation)
        // The Swift reference runtime has no commit reads.
        guard page.commit == nil else { throw BackendXPCFailure.unavailable }
        if offset == 0 {
            let result = try await backend.diffPatches(address, page: page.number, expected: page.revision)
            try Task.checkCancellation()
            let bytes = try BackendXPCCodec.encode(result, limit: BackendXPCViewerPatchPage.maximumBytes)
            return patches.start(key, bytes: bytes)
        }
        return try patches.next(key, offset: offset)
    }

    private func featureFailure(_ error: any Error) -> any Error {
        switch error {
        case is PullRequestDiffRevisionChanged: BackendXPCFailure.viewer(.diffRevisionChanged)
        case let rejection as PRActionRejection: BackendXPCFailure.viewer(.actionRejected(rejection))
        case let rejection as PRReviewRejection: BackendXPCFailure.viewer(.reviewRejected(rejection))
        case let failure as GitHubAPIClientError: BackendXPCFailure.viewer(.gitHub(BackendXPCViewerGitHubFailure(failure)))
        default: error
        }
    }
}
