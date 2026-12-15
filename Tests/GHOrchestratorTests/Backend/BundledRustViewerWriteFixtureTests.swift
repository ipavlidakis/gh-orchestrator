#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Testing
@testable import GHOrchestrator

struct ViewerWriteWireFixture {
    typealias Connection = BundledRustViewerFilesFixtureTests.Connection

    static let capabilities: Set<BackendXPCCapability> = [
        .rustViewerConversationFixture, .rustViewerFreshReadsFixture, .rustViewerWritesFixture,
        .dashboard, .lifecycle, .scopedState, .pullRequests
    ]
    static var integrated: Bool {
        ProcessInfo.processInfo.environment["GH_RUST_VIEWER_WRITES_INTEGRATED"] == "1"
    }
    static var rustCapabilities: Set<BackendXPCCapability> {
        integrated ? BackendXPCCapability.ordinary.union([.rustIntegratedFixture]) : capabilities
    }
    let address = BackendXPCAddress(owner: "fixture", repository: "project", number: 1)
    let issue = PRCommentTarget(id: "IC_fixture_1", pullRequestID: "fixture-pr", kind: .issue)
    let review = PRCommentTarget(id: "PRRC_fixture_2", pullRequestID: "fixture-pr", kind: .review)
    let draft = "Review / \"quoted\"\nCafe\u{301}"
    let endpoint: URL

    init() throws {
        endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_VIEWER_WRITES_FIXTURE_URL"].flatMap(URL.init(string:)))
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
    }

    func write(
        _ operation: BackendXPCViewerWrite.Operation, _ peer: Connection,
        generation: BackendXPCGeneration, command: UUID = UUID()
    ) async throws -> BackendXPCViewerWriteResult {
        let write = BackendXPCWrite.viewer(.init(address: address, operation: operation))
        guard case .written(.viewer(let result), let released) = try await peer.client.send(
            .write(write, generation: generation), id: command, on: peer.peer
        ), released == generation else { throw BackendXPCFailure.invalidMessage }
        return result
    }

    func read(
        _ operation: BackendXPCViewerRead.Operation, _ peer: Connection, generation: BackendXPCGeneration
    ) async throws -> BackendXPCViewerReadResult {
        let read = BackendXPCRead.viewer(.init(address: address, operation: operation))
        guard case .read(.viewer(let result), let released) = try await peer.client.send(
            .read(read, generation: generation), on: peer.peer
        ), released == generation else { throw BackendXPCFailure.invalidMessage }
        return result
    }

    func catalog(_ peer: Connection, generation: BackendXPCGeneration) async throws -> (PRDiffRevision, String) {
        guard case .files(let first) = try await read(.files(after: nil), peer, generation: generation),
              let cursor = try first.files.pageInfo.nextCursor(),
              case .files(let second) = try await read(.files(after: cursor), peer, generation: generation),
              second.revision == first.revision, second.files.nodes.map(\.path) == ["File2.swift"] else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(cursor == "a/b\"é\\\t")
        return (first.revision, cursor)
    }

    func comment(_ target: PRCommentTarget, _ peer: Connection, generation: BackendXPCGeneration) async throws -> PRComment {
        guard case .comment(let value) = try await read(.comment(target), peer, generation: generation) else {
            throw BackendXPCFailure.invalidMessage
        }
        return value
    }

    func control(_ action: String) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "viewer-writes/\(action)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    struct Call: Decodable, Equatable {
        let method: String
        let target: String
        let operation: String
        let status: Int
        let requestSHA256: String
        let applied: Bool
        let mutationID: String?
    }

    func trace() async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "viewer-writes/trace"))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
    }

    func verifyTraffic(_ calls: [Call]) {
        #expect(calls.allSatisfy { $0.method == "POST" && $0.target == "/graphql" && $0.requestSHA256.count == 64 })
        #expect(calls.allSatisfy { $0.operation != "unexpected-request" })
    }

    func verifyAudit(_ audit: BackendXPCRustFixtureAudit) async throws {
        #expect(audit.swiftEntries == 0)
        if Self.integrated {
            let (body, response) = try await URLSession.shared.data(from: endpoint.appending(path: "dashboard/trace"))
            try #require((response as? HTTPURLResponse)?.statusCode == 200)
            let dashboardCalls = try JSONDecoder().decode([DashboardCall].self, from: body)
            #expect(dashboardCalls.map(\.status) == [200, 200])
            let writes = try await trace()
            #expect(audit.attempts == UInt64(dashboardCalls.count + writes.count))
            #expect(audit.entered > 0 && audit.terminal >= audit.entered)
        } else {
            #expect(audit.entered == audit.terminal)
        }
    }

    private struct DashboardCall: Decodable {
        let status: Int
    }
}

struct BundledRustViewerWriteFixtureTests {
    private typealias Connection = ViewerWriteWireFixture.Connection

    @Test(.timeLimit(.minutes(1)))
    func signedViewerWritesUsePhysicalAdmissionAndKeepTheOriginalCommand() async throws {
        let fixture = try ViewerWriteWireFixture()
        let identity = try #require(XPCPeerIdentity())
        let required = ViewerWriteWireFixture.rustCapabilities
        if !ViewerWriteWireFixture.integrated {
            await #expect(throws: BackendXPCFailure.unavailable) {
                try await Connection.connect(identity, requiring: required.subtracting([.rustViewerFreshReadsFixture]))
            }
        }
        let first = try await Connection.connect(identity, requiring: required)
        #expect(first.peer.capabilities == required)
        let helper = first.channel.physicalConnection.processIdentifier
        try #require(helper > 0 && helper != ProcessInfo.processInfo.processIdentifier)
        let account = UUID()
        try await first.install(account, endpoint: fixture.endpoint)
        let dashboard = try await first.configureAndSubscribe(refresh: false)
        let reference = try await first.reference(dashboard)
        #expect(reference.address == fixture.address)
        try await first.bind(reference, subscription: dashboard.id)
        let generation = reference.generation
        let scope = try await first.subscribe(.pullRequest(reference.address))
        let (revision, cursor) = try await fixture.catalog(first, generation: generation)
        let mark = BackendXPCViewerWrite.Operation.setFileViewed(path: "File2.swift", viewed: true, expected: revision)
        let unmark = BackendXPCViewerWrite.Operation.setFileViewed(path: "File2.swift", viewed: false, expected: revision)
        let fileViewed = BackendXPCViewerRead.Operation.fileViewed(path: "File2.swift", after: cursor, expected: revision)
        try await fixture.control("wrong-revision")
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.invalidResponse))) {
            try await fixture.write(mark, first, generation: generation)
        }
        #expect(try await fixture.trace().map(\.operation) == ["file-first", "file-next", "revision-moved"])
        #expect(try await fixture.write(mark, first, generation: generation) == .acknowledged)
        #expect(try await fixture.read(fileViewed, first, generation: generation) == .fileViewed(true))
        #expect(try await fixture.write(unmark, first, generation: generation) == .acknowledged)
        #expect(try await fixture.read(fileViewed, first, generation: generation) == .fileViewed(false))
        let delivery = try await first.client.send(
            .next(subscription: scope.id, after: scope.checkpoint, wait: false), on: first.peer
        )
        let invalidation = try #require({
            if case .delivery(.snapshot(let event)) = delivery { return event }
            return nil
        }())
        #expect(invalidation.update == .snapshot(.invalidation))
        #expect(invalidation.cursor.scope == scope.checkpoint.scope)
        #expect(invalidation.cursor.revision == scope.checkpoint.revision + 2)
        #expect(try await fixture.trace().map(\.operation) == [
            "file-first", "file-next", "revision-moved", "revision", "mark", "file-next", "revision", "unmark", "file-next"
        ])
        try await verifyEdits(fixture, first, generation: generation)

        try await fixture.control("hold-preflight")
        let preflight = Task { try await fixture.write(mark, first, generation: generation) }
        try await fixture.control("arrived")
        try await first.unbind()
        await #expect(throws: BackendXPCFailure.cancelled) { try await preflight.value }
        try await fixture.control("release")
        #expect(try await fixture.trace().last?.operation == "revision-held")
        try await first.bind(reference, subscription: dashboard.id)
        _ = try await fixture.catalog(first, generation: generation)

        let postedCommand = UUID()
        try await fixture.control("hold-post")
        let posted = Task { try await fixture.write(mark, first, generation: generation, command: postedCommand) }
        try await fixture.control("arrived")
        let replacement = try await Connection.connect(identity, requiring: required)
        #expect(replacement.peer.incarnation == first.peer.incarnation)
        try await replacement.install(account, endpoint: fixture.endpoint)
        try await fixture.control("release")
        await #expect(throws: BackendXPCFailure.uncertain(command: postedCommand)) { try await posted.value }
        let restored = try await replacement.subscribe(.dashboard(.observed))
        let current = try await replacement.reference(restored)
        try await replacement.bind(current, subscription: restored.id)
        _ = try await fixture.catalog(replacement, generation: generation)
        let beforeReplay = try await fixture.trace()
        await #expect(throws: BackendXPCFailure.alreadySubmitted) {
            try await fixture.write(mark, replacement, generation: generation, command: postedCommand)
        }
        #expect(try await fixture.trace() == beforeReplay)
        #expect(try await fixture.read(fileViewed, replacement, generation: generation) == .fileViewed(true))
        fixture.verifyTraffic(beforeReplay)
        #expect(beforeReplay.filter(\.applied).map(\.operation) == ["mark", "unmark", "issue-edit", "review-edit", "mark-held"])
        let audit = try await replacement.audit(account)
        try await fixture.verifyAudit(audit)
        print("RUST_VIEWER_WRITES_SIGNED helperPID=\(helper) audit=\(audit)")
        _ = try await replacement.client.send(.retireAccount(account), on: replacement.peer)
        await first.client.shutdown()
        await replacement.client.shutdown()
    }

    private func verifyEdits(
        _ fixture: ViewerWriteWireFixture, _ peer: Connection, generation: BackendXPCGeneration
    ) async throws {
        guard case .summary = try await fixture.read(.summary, peer, generation: generation) else {
            throw BackendXPCFailure.invalidMessage
        }
        let baseline = try await fixture.comment(fixture.issue, peer, generation: generation)
        let issue = BackendXPCViewerWrite.Operation.updateComment(fixture.issue, body: fixture.draft, expected: baseline.editVersion)
        let command = UUID()
        let before = try await fixture.trace().count
        try await fixture.control("lose-applied")
        guard case .comment(let edited) = try await fixture.write(issue, peer, generation: generation, command: command) else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(edited.id == baseline.id && edited.url == baseline.url && edited.author == baseline.author)
        #expect(edited.body.utf8.elementsEqual(fixture.draft.utf8) && edited.bodyHTML == "<p>Edited Markdown</p>")
        #expect(edited.lastEditedAt != baseline.lastEditedAt && edited.reactionGroups == baseline.reactionGroups)
        #expect(try await fixture.comment(fixture.issue, peer, generation: generation) == edited)
        let confirmed = try await fixture.trace()
        #expect(confirmed.dropFirst(before).map(\.operation) == ["issue", "issue-edit", "issue", "issue"])
        #expect(confirmed.dropFirst(before).map(\.status) == [200, 0, 200, 200])
        await #expect(throws: BackendXPCFailure.alreadySubmitted) {
            try await fixture.write(issue, peer, generation: generation, command: command)
        }
        #expect(try await fixture.trace() == confirmed)

        try await fixture.control("reset-comments")
        try await fixture.control("lose-unapplied")
        let lost = UUID()
        await #expect(throws: BackendXPCFailure.uncertain(command: lost)) {
            try await fixture.write(issue, peer, generation: generation, command: lost)
        }
        let unmatched = try await fixture.trace()
        #expect(unmatched.dropFirst(confirmed.count).map(\.operation) == ["issue", "issue-edit", "issue"])
        #expect(unmatched.dropFirst(confirmed.count).map(\.status) == [200, 0, 200])
        try await fixture.control("deny-edit")
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.httpStatus(403)))) {
            try await fixture.write(issue, peer, generation: generation)
        }
        let denied = try await fixture.trace()
        #expect(denied.dropFirst(unmatched.count).map(\.operation) == ["issue", "issue-edit"])
        #expect(denied.last?.status == 403)
        let review = try await fixture.comment(fixture.review, peer, generation: generation)
        guard case .comment(let updated) = try await fixture.write(
            .updateComment(fixture.review, body: fixture.draft, expected: review.editVersion), peer, generation: generation
        ) else { throw BackendXPCFailure.invalidMessage }
        #expect(updated.body.utf8.elementsEqual(fixture.draft.utf8) && updated.pullRequestReview == review.pullRequestReview)
        #expect(try await fixture.trace().dropFirst(denied.count).map(\.operation) == ["review", "review", "review-edit"])
    }
}

#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
struct BundledSwiftViewerWriteRollbackFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func ordinarySwiftUsesFreshScopeForTheSameFileAndLostEdit() async throws {
        let fixture = try ViewerWriteWireFixture()
        let identity = try #require(XPCPeerIdentity())
        let peer = try await ViewerWriteWireFixture.Connection.connect(identity, requiring: [.pullRequests, .scopedState])
        #expect(peer.peer.capabilities.isDisjoint(with: ViewerWriteWireFixture.capabilities.subtracting(BackendXPCCapability.ordinary)))
        let account = UUID()
        var material = XPCSessionMaterial(accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", expiresAt: nil)
        material.fixtureEndpoint = fixture.endpoint
        let control = XPCVerifiedSessionConnection(
            id: peer.peer.connectionID, verifiedConnection: peer.channel.physicalConnection, isCurrent: { peer.channel.isCurrent }
        )
        let offer = try await control.prepare()
        try await control.install(material.seal(for: offer, generation: account))
        let status = try await peer.subscribe(.status)
        let generation = status.checkpoint.generation
        let (revision, cursor) = try await fixture.catalog(peer, generation: generation)
        let mark = BackendXPCViewerWrite.Operation.setFileViewed(path: "File2.swift", viewed: true, expected: revision)
        #expect(try await fixture.write(mark, peer, generation: generation) == .acknowledged)
        #expect(try await fixture.read(.fileViewed(path: "File2.swift", after: cursor, expected: revision), peer, generation: generation) == .fileViewed(true))
        let original = try await fixture.comment(fixture.issue, peer, generation: generation)
        try await fixture.control("lose-applied")
        let issue = BackendXPCViewerWrite.Operation.updateComment(fixture.issue, body: fixture.draft, expected: original.editVersion)
        let command = UUID()
        guard case .comment(let edited) = try await fixture.write(issue, peer, generation: generation, command: command) else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(edited.body.utf8.elementsEqual(fixture.draft.utf8))
        #expect(try await fixture.comment(fixture.issue, peer, generation: generation) == edited)
        let calls = try await fixture.trace()
        await #expect(throws: BackendXPCFailure.alreadySubmitted) {
            try await fixture.write(issue, peer, generation: generation, command: command)
        }
        fixture.verifyTraffic(calls)
        #expect(calls.map(\.operation) == ["file-first", "file-next", "revision", "mark", "file-next", "issue", "issue", "issue-edit", "issue", "issue"])
        #expect(calls.filter(\.applied).map(\.status) == [200, 0])
        #expect(try await fixture.trace() == calls)
        print("SWIFT_VIEWER_WRITES_ROLLBACK helperPID=\(peer.channel.physicalConnection.processIdentifier)")
        _ = try await peer.client.send(.retireAccount(account), on: peer.peer)
        await peer.client.shutdown()
    }
}
#endif
#endif
