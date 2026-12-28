#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Testing
@testable import GHOrchestrator

private struct ViewerLifecycleMergeProof {
    typealias Connection = ViewerWriteWireFixture.Connection

    let fixture: ViewerWriteWireFixture
    let peer: Connection
    let generation: BackendXPCGeneration

    func lifecycle() async throws -> PRLifecycleStatus {
        guard case .lifecycleStatus(let status) = try await fixture.read(.lifecycleStatus, peer, generation: generation) else {
            throw BackendXPCFailure.invalidMessage
        }
        return status
    }

    func lifecycle(_ action: PRLifecycleAction, expected: PRLifecycleStatus, command: UUID = UUID()) async throws -> PRLifecycleStatus {
        let result = try await fixture.write(.updateLifecycle(action: action, expected: expected), peer, generation: generation, command: command)
        guard case .lifecycle(let status) = result else { throw BackendXPCFailure.invalidMessage }
        return status
    }

    func summary() async throws -> PRSummary {
        guard case .summary(let summary) = try await fixture.read(.summary, peer, generation: generation) else {
            throw BackendXPCFailure.invalidMessage
        }
        return summary
    }

    func mergeRequest(_ action: PRMergeAction, using summary: PRSummary) throws -> PRMergeRequest {
        let head = try #require(summary.headRefOid)
        return PRMergeRequest(
            method: action == .merge ? .squash : .merge, action: action,
            expectedHeadOID: head, expectedBaseRefName: summary.baseRefName
        )
    }

    func merge(_ request: PRMergeRequest, command: UUID = UUID()) async throws -> PRMergeUpdate {
        guard case .merge(let update) = try await fixture.write(.merge(request), peer, generation: generation, command: command) else {
            throw BackendXPCFailure.invalidMessage
        }
        return update
    }

    func verifyLifecycle() async throws {
        let draft = try await lifecycle()
        #expect(draft.isDraft && draft.permits(.readyForReview))
        let ready = try await lifecycle(.readyForReview, expected: draft)
        #expect(ready.id == draft.id && ready.state == .open && !ready.isDraft && ready.permits(.close))
        try await fixture.control("limit-policy")
        let noOp = try await lifecycle(.readyForReview, expected: draft)
        #expect(noOp.hasSameState(as: ready) && !noOp.permits(.convertToDraft) && !noOp.permits(.close))
        await #expect(throws: BackendXPCFailure.viewer(.actionRejected(.unavailableLifecycle))) {
            try await lifecycle(.convertToDraft, expected: ready)
        }
        try await fixture.control("restore-policy")
        let draftAgain = try await lifecycle(.convertToDraft, expected: ready)
        #expect(draftAgain.hasSameState(as: draft))
        await #expect(throws: BackendXPCFailure.viewer(.actionRejected(.staleLifecycle))) {
            try await lifecycle(.close, expected: ready)
        }
        try await fixture.control("lose-applied")
        let closed = try await lifecycle(.close, expected: draftAgain)
        #expect(closed.id == draft.id && closed.state == .closed && closed.permits(.reopen))
        try await fixture.control("lose-unapplied")
        let lost = UUID()
        await #expect(throws: BackendXPCFailure.uncertain(command: lost)) {
            try await lifecycle(.reopen, expected: closed, command: lost)
        }
        let uncertain = try await fixture.trace()
        await #expect(throws: BackendXPCFailure.alreadySubmitted) {
            try await lifecycle(.reopen, expected: closed, command: lost)
        }
        #expect(try await fixture.trace() == uncertain)
        #expect(try await lifecycle() == closed)
        let reopened = try await lifecycle(.reopen, expected: closed)
        #expect(reopened.id == draft.id && reopened.state == .open && reopened.permits(.close))

        let calls = try await fixture.trace()
        fixture.verifyTraffic(calls)
        #expect(calls.map(\.operation) == [
            "lifecycle", "lifecycle", "lifecycle-ready", "lifecycle", "lifecycle", "lifecycle", "lifecycle-draft",
            "lifecycle", "lifecycle", "lifecycle-close", "lifecycle", "lifecycle", "lifecycle-reopen", "lifecycle",
            "lifecycle", "lifecycle", "lifecycle-reopen"
        ])
        #expect(calls.filter { $0.status == 0 }.map(\.operation) == ["lifecycle-close", "lifecycle-reopen"])
        #expect(calls.filter(\.applied).map(\.operation) == ["lifecycle-ready", "lifecycle-draft", "lifecycle-close", "lifecycle-reopen"])
    }

    func verifyMerge(refusal: BackendXPCViewerFailure = .actionRejected(.refusedMerge)) async throws -> PRMergeRequest {
        let offset = try await fixture.trace().count
        try await fixture.control("reset-merge-state")
        let original = try await summary()
        let immediate = try mergeRequest(.merge, using: original)
        let enable = try mergeRequest(.enableAutoMerge, using: original)
        let disable = try mergeRequest(.disableAutoMerge, using: original)
        for movement in ["moved-head", "moved-base"] {
            try await fixture.control(movement)
            await #expect(throws: BackendXPCFailure.viewer(refusal)) { try await merge(immediate) }
        }
        try await fixture.control("wrong-auto-method")
        let scheduled = try await merge(enable)
        #expect(scheduled.id == original.id && scheduled.state == "OPEN" && scheduled.autoMergeRequest?.mergeMethod == .merge)
        try await fixture.control("limit-policy")
        #expect(try await merge(enable) == scheduled)
        await #expect(throws: BackendXPCFailure.viewer(refusal)) { try await merge(disable) }
        try await fixture.control("restore-policy")
        try await fixture.control("omit-auto-merge")
        let cleared = try await merge(disable)
        #expect(cleared.id == scheduled.id && cleared.state == "OPEN" && cleared.autoMergeRequest == nil)
        try await fixture.control("deny-action")
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.httpStatus(403)))) { try await merge(immediate) }
        let denied = try await fixture.trace()
        #expect(denied.suffix(2).map(\.operation) == ["merge-summary", "merge"] && denied.last?.status == 403)
        try await fixture.control("lose-applied")
        let merged = try await merge(immediate)
        #expect(merged.id == cleared.id && merged.state == "MERGED" && merged.autoMergeRequest == nil)
        try await fixture.control("limit-policy")
        #expect(try await merge(immediate) == merged)

        let calls = Array(try await fixture.trace().dropFirst(offset))
        fixture.verifyTraffic(calls)
        #expect(calls.map(\.operation) == [
            "merge-summary", "merge-summary-moved-head", "merge-summary-moved-base",
            "merge-summary", "enable-auto-merge", "merge-summary", "merge-summary", "merge-summary",
            "merge-summary", "disable-auto-merge", "merge-summary", "merge-summary", "merge",
            "merge-summary", "merge", "merge-summary", "merge-summary"
        ])
        #expect(calls.filter(\.applied).map(\.operation) == ["enable-auto-merge", "disable-auto-merge", "merge"])
        #expect(calls.filter(\.applied).map(\.status) == [200, 200, 0])
        return immediate
    }
}

struct BundledRustViewerLifecycleMergeFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func signedLifecycleAndMergeShareTheOriginalViewerCommandAndTaskGate() async throws {
        let fixture = try ViewerWriteWireFixture()
        let identity = try #require(XPCPeerIdentity())
        let required = ViewerWriteWireFixture.rustCapabilities
        let first = try await ViewerWriteWireFixture.Connection.connect(identity, requiring: required)
        let helper = first.channel.physicalConnection.processIdentifier
        try #require(helper > 0 && helper != ProcessInfo.processInfo.processIdentifier)
        let account = UUID()
        try await first.install(account, endpoint: fixture.endpoint)
        try await fixture.control("enable-lifecycle-merge")
        let dashboard = try await first.configureAndSubscribe(refresh: false)
        let reference = try await first.reference(dashboard)
        #expect(reference.address == fixture.address)
        try await first.bind(reference, subscription: dashboard.id)
        let proof = ViewerLifecycleMergeProof(fixture: fixture, peer: first, generation: reference.generation)
        try await proof.verifyLifecycle()
        let immediate = try await proof.verifyMerge()

        try await fixture.control("reset-merge-state")
        try await fixture.control("hold-merge")
        let command = UUID()
        let start = try await fixture.trace().count
        let posted = Task { try await proof.merge(immediate, command: command) }
        try await fixture.control("arrived")
        let replacement = try await ViewerWriteWireFixture.Connection.connect(identity, requiring: required)
        #expect(replacement.peer.incarnation == first.peer.incarnation)
        try await replacement.install(account, endpoint: fixture.endpoint)
        try await fixture.control("release")
        await #expect(throws: BackendXPCFailure.uncertain(command: command)) { try await posted.value }
        let restored = try await replacement.subscribe(.dashboard(.observed))
        let current = try await replacement.reference(restored)
        try await replacement.bind(current, subscription: restored.id)
        let next = ViewerLifecycleMergeProof(fixture: fixture, peer: replacement, generation: current.generation)
        await #expect(throws: BackendXPCFailure.alreadySubmitted) { try await next.merge(immediate, command: command) }
        let calls = try await fixture.trace()
        #expect(calls.dropFirst(start).map(\.operation) == ["merge-summary", "merge-held"])
        #expect(calls.last?.applied == true)
        #expect(try await next.summary().state == "MERGED")
        let audit = try await replacement.audit(account)
        try await fixture.verifyAudit(audit)
        print("RUST_VIEWER_LIFECYCLE_MERGE_SIGNED helperPID=\(helper) audit=\(audit)")
        _ = try await replacement.client.send(.retireAccount(account), on: replacement.peer)
        await first.client.shutdown()
        await replacement.client.shutdown()
    }
}

#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
struct BundledSwiftViewerLifecycleMergeRollbackFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func ordinarySwiftConfirmsLifecycleAndMergeInAFreshScope() async throws {
        let fixture = try ViewerWriteWireFixture()
        let identity = try #require(XPCPeerIdentity())
        let peer = try await ViewerWriteWireFixture.Connection.connect(identity, requiring: [.pullRequests, .scopedState])
        #expect(!peer.peer.capabilities.contains(.rustViewerWritesFixture))
        let account = UUID()
        var material = XPCSessionMaterial(accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", expiresAt: nil)
        material.fixtureEndpoint = fixture.endpoint
        let control = XPCVerifiedSessionConnection(
            id: peer.peer.connectionID, verifiedConnection: peer.channel.physicalConnection, isCurrent: { peer.channel.isCurrent }
        )
        let offer = try await control.prepare()
        try await control.install(material.seal(for: offer, generation: account))
        try await fixture.control("enable-lifecycle-merge")
        let status = try await peer.subscribe(.status)
        let proof = ViewerLifecycleMergeProof(fixture: fixture, peer: peer, generation: status.checkpoint.generation)
        try await proof.verifyLifecycle()
        _ = try await proof.verifyMerge(refusal: .gitHub(.invalidResponse))
        print("SWIFT_VIEWER_LIFECYCLE_MERGE_ROLLBACK helperPID=\(peer.channel.physicalConnection.processIdentifier)")
        _ = try await peer.client.send(.retireAccount(account), on: peer.peer)
        await peer.client.shutdown()
    }
}
#endif
#endif
