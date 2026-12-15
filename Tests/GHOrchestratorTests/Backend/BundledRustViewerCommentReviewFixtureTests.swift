#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Testing
@testable import GHOrchestrator

private struct ViewerCommentReviewProof {
    let fixture: ViewerWriteWireFixture
    let peer: ViewerWriteWireFixture.Connection
    let generation: BackendXPCGeneration
    let draft = "  Draft / Cafe\u{301}\n\"quoted\"  "

    func write(_ operation: BackendXPCViewerWrite.Operation, command: UUID = UUID()) async throws -> BackendXPCViewerWriteResult {
        try await fixture.write(operation, peer, generation: generation, command: command)
    }

    func read(_ operation: BackendXPCViewerRead.Operation) async throws -> BackendXPCViewerReadResult {
        try await fixture.read(operation, peer, generation: generation)
    }

    func confirmation(known: Set<String> = []) -> PRCommentConfirmation {
        PRCommentConfirmation(
            body: draft, started: Date(timeIntervalSince1970: 1_791_590_410.25),
            knownIDs: known.union(["known-e\u{301}"])
        )
    }

    func selection(start: Int = 15, side: PRDiffLineSelection.Side = .right) throws -> PRDiffLineSelection {
        try #require(PRDiffLineSelection(path: "File2.swift", start: start, end: 15, startSide: side, endSide: .right))
    }

    func verifyPosting(requireIssuedTarget: Bool) async throws {
        try await fixture.control("enable-posting")
        let add = BackendXPCViewerWrite.Operation.addComment(pullRequestID: "fixture-pr", body: draft)
        let reply = BackendXPCViewerWrite.Operation.reply(threadID: "PRRT_fixture_1", body: draft)
        if requireIssuedTarget {
            await #expect(throws: BackendXPCFailure.expiredReference) { try await write(add) }
            await #expect(throws: BackendXPCFailure.expiredReference) { try await write(reply) }
            #expect(try await fixture.trace().isEmpty)
        }
        guard case .summary(let summary) = try await read(.summary),
              case .threads(let threads) = try await read(.threads(after: nil)) else { throw BackendXPCFailure.invalidMessage }
        #expect(summary.id == "fixture-pr" && threads.nodes.first?.id == "PRRT_fixture_1")
        guard case .comment(let created) = try await write(add) else { throw BackendXPCFailure.invalidMessage }
        #expect(created.id == "new-issue-1" && created.author?.login == "fixture-user")
        #expect(created.body.utf8.elementsEqual(draft.utf8) && created.bodyHTML == "<p>Saved draft</p>")
        let lostCommand = UUID()
        try await fixture.control("lose-applied")
        await #expect(throws: BackendXPCFailure.uncertain(command: lostCommand)) { try await write(add, command: lostCommand) }
        let lost = try await fixture.trace()
        #expect(lost.last?.operation == "add-comment" && lost.last?.status == 0 && lost.last?.applied == true)
        await #expect(throws: BackendXPCFailure.alreadySubmitted) { try await write(add, command: lostCommand) }
        #expect(try await fixture.trace() == lost)
        #expect(try await read(.confirmComment(threadID: nil, confirmation: confirmation())) == .confirmedComment(nil))
        let issueLookup = BackendXPCViewerRead.Operation.confirmComment(threadID: nil, confirmation: confirmation(known: [created.id]))
        guard case .confirmedComment(let issue?) = try await read(issueLookup) else { throw BackendXPCFailure.invalidMessage }
        #expect(issue.id == "new-issue-2" && issue.viewerDidAuthor == true)

        try await fixture.control("deny-posting")
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.httpStatus(403)))) { try await write(reply) }
        guard case .comment(let sent) = try await write(reply) else { throw BackendXPCFailure.invalidMessage }
        #expect(sent.id == "new-reply-1" && sent.pullRequestReview?.id == "origin-review")
        try await fixture.control("lose-unapplied")
        let failedReply = UUID()
        await #expect(throws: BackendXPCFailure.uncertain(command: failedReply)) { try await write(reply, command: failedReply) }
        let replyLookup = BackendXPCViewerRead.Operation.confirmComment(
            threadID: "PRRT_fixture_1", confirmation: confirmation(known: [sent.id])
        )
        #expect(try await read(replyLookup) == .confirmedComment(nil))
        try await fixture.control("lose-applied")
        let lostReply = UUID()
        await #expect(throws: BackendXPCFailure.uncertain(command: lostReply)) { try await write(reply, command: lostReply) }
        guard case .confirmedComment(let matched?) = try await read(replyLookup) else { throw BackendXPCFailure.invalidMessage }
        #expect(matched.id == "new-reply-2" && matched.pullRequestReview?.id == "origin-review")
        let calls = try await fixture.trace()
        fixture.verifyTraffic(calls)
        #expect(calls.map(\.operation) == [
            "posting-summary", "posting-threads", "add-comment", "add-comment", "recent-comments", "recent-comments",
            "reply-comment", "reply-comment", "reply-comment", "recent-replies", "reply-comment", "recent-replies"
        ])
        #expect(calls.filter { $0.status == 0 }.map(\.applied) == [true, false, true])
    }

    func verifyLines(_ revision: PRDiffRevision) async throws {
        let start = try await fixture.trace().count
        try await fixture.control("enable-lines")
        let single = try selection()
        let range = try selection(start: 12)
        let cross = try selection(start: 19, side: .left)
        let singleWrite = BackendXPCViewerWrite.Operation.addLineComment(selection: single, body: draft, expected: revision)
        let rangeWrite = BackendXPCViewerWrite.Operation.addLineComment(selection: range, body: draft, expected: revision)
        try await fixture.control("wrong-revision")
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.invalidResponse))) { try await write(singleWrite) }
        guard case .comment(let line) = try await write(singleWrite) else { throw BackendXPCFailure.invalidMessage }
        #expect(line.id == "new-line-1" && line.pullRequestReview?.id == "line-review")
        let command = UUID()
        try await fixture.control("lose-applied")
        await #expect(throws: BackendXPCFailure.uncertain(command: command)) { try await write(rangeWrite, command: command) }
        let lost = try await fixture.trace()
        await #expect(throws: BackendXPCFailure.alreadySubmitted) { try await write(rangeWrite, command: command) }
        #expect(try await fixture.trace() == lost)
        let lookup = BackendXPCViewerRead.Operation.confirmLineComment(selection: range, confirmation: confirmation())
        try await fixture.control("multiple-comments")
        #expect(try await read(lookup) == .confirmedComment(nil))
        guard case .confirmedComment(let found?) = try await read(lookup) else { throw BackendXPCFailure.invalidMessage }
        #expect(found.id == "new-line-2" && found.body.utf8.elementsEqual(draft.utf8))
        guard case .comment(let crossLine) = try await write(.addLineComment(selection: cross, body: draft, expected: revision)) else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(crossLine.id == "new-line-3")
        let calls = Array(try await fixture.trace().dropFirst(start))
        fixture.verifyTraffic(calls)
        #expect(calls.map(\.operation) == [
            "revision-moved", "revision", "line-comment-single", "revision", "line-comment-range",
            "recent-line-comment-threads", "recent-line-comment-threads", "revision", "line-comment-cross-side"
        ])
        #expect(calls.filter(\.applied).map(\.status) == [200, 0, 200])
    }

    func review(_ event: PRReviewEvent, revision: PRDiffRevision) throws -> BackendXPCViewerWrite.Operation {
        switch event {
        case .approve: return .submitReview(.init(revision: revision, event: event, body: "", annotations: []))
        case .comment:
            let range = PRReviewAnnotation(selection: try selection(start: 19, side: .left), body: "Range")
            return .submitReview(.init(revision: revision, event: event, body: "", annotations: [range]))
        case .requestChanges:
            let single = PRReviewAnnotation(selection: try selection(), body: "  Annotation / Cafe\u{301}  ")
            let range = PRReviewAnnotation(selection: try selection(start: 19, side: .left), body: "Range")
            return .submitReview(.init(revision: revision, event: event, body: " \u{200B}Review / Cafe\u{301}\n", annotations: [single, range, single]))
        }
    }

    func verifyReviews(_ revision: PRDiffRevision) async throws -> UUID {
        let start = try await fixture.trace().count
        try await fixture.control("enable-formal-review")
        let invalid = BackendXPCViewerWrite.Operation.submitReview(.init(revision: revision, event: .comment, body: " ", annotations: []))
        await #expect(throws: BackendXPCFailure.viewer(.reviewRejected(.invalidContent))) { try await write(invalid) }
        #expect(try await read(.confirmReview(attempt: UUID())) == .confirmedReview(nil))
        #expect(try await fixture.trace().count == start)
        let approve = try review(.approve, revision: revision)
        try await fixture.control("review-closed")
        await #expect(throws: BackendXPCFailure.viewer(.reviewRejected(.closed))) { try await write(approve) }
        try await fixture.control("review-owned")
        await #expect(throws: BackendXPCFailure.viewer(.reviewRejected(.ownPullRequest))) { try await write(approve) }
        let approved = UUID()
        guard case .review(let accepted) = try await write(approve, command: approved) else { throw BackendXPCFailure.invalidMessage }
        #expect(accepted.id == "new-review-1" && accepted.state == "APPROVED" && accepted.reviewCommentCount == 0)
        #expect(accepted.kind == "PullRequestReview" && accepted.author?.login == "fixture-user" && accepted.viewerDidAuthor == true)
        let afterApprove = try await fixture.trace()
        #expect(try await read(.confirmReview(attempt: approved)) == .confirmedReview(accepted))
        #expect(try await fixture.trace() == afterApprove)

        let reviewComment = try review(.comment, revision: revision)
        try await fixture.control("wrong-review-echo")
        let wrongEcho = UUID()
        await #expect(throws: BackendXPCFailure.uncertain(command: wrongEcho)) { try await write(reviewComment, command: wrongEcho) }
        guard case .confirmedReview(let echoed?) = try await read(.confirmReview(attempt: wrongEcho)) else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(echoed.id == "new-review-2" && echoed.state == "COMMENTED" && echoed.reviewCommentCount == 1)

        let changes = try review(.requestChanges, revision: revision)
        let pending = UUID()
        try await fixture.control("lose-applied")
        await #expect(throws: BackendXPCFailure.uncertain(command: pending)) { try await write(changes, command: pending) }
        let lost = try await fixture.trace()
        #expect(lost.last?.operation == "submit-review-request-changes" && lost.last?.status == 0 && lost.last?.applied == true)
        await #expect(throws: BackendXPCFailure.alreadySubmitted) { try await write(changes, command: pending) }
        #expect(try await fixture.trace() == lost)
        try await fixture.control("multiple-reviews")
        #expect(try await read(.confirmReview(attempt: pending)) == .confirmedReview(nil))
        try await fixture.control("missing-annotation")
        #expect(try await read(.confirmReview(attempt: pending)) == .confirmedReview(nil))
        guard case .confirmedReview(let recovered?) = try await read(.confirmReview(attempt: pending)) else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(recovered.id == "new-review-3" && recovered.state == "CHANGES_REQUESTED" && recovered.reviewCommentCount == 3)
        #expect(recovered.body == "Review / Café" && recovered.bodyHTML == "<p>Submitted review</p>")
        let calls = Array(try await fixture.trace().dropFirst(start))
        fixture.verifyTraffic(calls)
        #expect(calls.map(\.operation) == [
            "review-preflight", "review-preflight", "review-preflight", "submit-review-approve",
            "review-preflight", "submit-review-comment", "confirm-review", "confirm-review-annotations",
            "review-preflight", "submit-review-request-changes", "confirm-review",
            "confirm-review", "confirm-review-annotations", "confirm-review", "confirm-review-annotations"
        ])
        let tokens = calls.compactMap(\.mutationID).compactMap(UUID.init(uuidString:))
        #expect(tokens.count == 3 && Set(tokens).isDisjoint(with: [approved, wrongEcho, pending]) && Set(tokens).count == 3)
        return approved
    }
}

struct BundledRustViewerCommentReviewFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func signedPostingAndExplicitConfirmationUseOriginalViewerAuthority() async throws {
        let fixture = try ViewerWriteWireFixture()
        let identity = try #require(XPCPeerIdentity())
        let peer = try await ViewerWriteWireFixture.Connection.connect(identity, requiring: ViewerWriteWireFixture.capabilities)
        let account = UUID()
        try await peer.install(account, endpoint: fixture.endpoint)
        let dashboard = try await peer.configureAndSubscribe(refresh: false)
        let reference = try await peer.reference(dashboard)
        try await peer.bind(reference, subscription: dashboard.id)
        let proof = ViewerCommentReviewProof(fixture: fixture, peer: peer, generation: reference.generation)
        try await proof.verifyPosting(requireIssuedTarget: true)
        let (revision, _) = try await fixture.catalog(peer, generation: reference.generation)
        try await proof.verifyLines(revision)
        let accepted = try await proof.verifyReviews(revision)

        let submission = try proof.review(.comment, revision: revision)
        let command = UUID()
        try await fixture.control("hold-review")
        let held = Task { try await proof.write(submission, command: command) }
        try await fixture.control("arrived")
        try await peer.unbind()
        await #expect(throws: BackendXPCFailure.uncertain(command: command)) { try await held.value }
        try await fixture.control("release")
        let trace = try await fixture.trace()
        #expect(trace.last?.operation == "submit-review-comment-held" && trace.last?.applied == true)
        try await peer.bind(reference, subscription: dashboard.id)
        #expect(try await proof.read(.confirmReview(attempt: accepted)) == .confirmedReview(nil))
        #expect(try await proof.read(.confirmReview(attempt: command)) == .confirmedReview(nil))
        let priorLine = BackendXPCViewerRead.Operation.confirmLineComment(
            selection: try proof.selection(start: 12), confirmation: proof.confirmation()
        )
        #expect(try await proof.read(priorLine) == .confirmedComment(nil))
        await #expect(throws: BackendXPCFailure.alreadySubmitted) { try await proof.write(submission, command: command) }
        #expect(try await fixture.trace() == trace)
        let audit = try await peer.audit(account)
        #expect(audit.entered == audit.terminal && audit.swiftEntries == 0)
        print("RUST_VIEWER_COMMENT_REVIEW_SIGNED helperPID=\(peer.channel.physicalConnection.processIdentifier) audit=\(audit)")
        _ = try await peer.client.send(.retireAccount(account), on: peer.peer)
        await peer.client.shutdown()
    }
}

#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
struct BundledSwiftViewerCommentReviewRollbackFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func ordinarySwiftPostsAndConfirmsTheSameRequests() async throws {
        let fixture = try ViewerWriteWireFixture()
        let identity = try #require(XPCPeerIdentity())
        let peer = try await ViewerWriteWireFixture.Connection.connect(identity, requiring: [.pullRequests, .scopedState])
        #expect(!peer.peer.capabilities.contains(.rustViewerWritesFixture))
        let account = UUID()
        var material = XPCSessionMaterial(accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", expiresAt: nil)
        material.fixtureEndpoint = fixture.endpoint
        let connection = XPCVerifiedSessionConnection(
            id: peer.peer.connectionID, verifiedConnection: peer.channel.physicalConnection, isCurrent: { peer.channel.isCurrent }
        )
        let offer = try await connection.prepare()
        try await connection.install(material.seal(for: offer, generation: account))
        let status = try await peer.subscribe(.status)
        let generation = status.checkpoint.generation
        let proof = ViewerCommentReviewProof(fixture: fixture, peer: peer, generation: generation)
        try await proof.verifyPosting(requireIssuedTarget: false)
        let (revision, _) = try await fixture.catalog(peer, generation: generation)
        try await proof.verifyLines(revision)
        _ = try await proof.verifyReviews(revision)
        print("SWIFT_VIEWER_COMMENT_REVIEW_ROLLBACK helperPID=\(peer.channel.physicalConnection.processIdentifier)")
        _ = try await peer.client.send(.retireAccount(account), on: peer.peer)
        await peer.client.shutdown()
    }
}
#endif
#endif
