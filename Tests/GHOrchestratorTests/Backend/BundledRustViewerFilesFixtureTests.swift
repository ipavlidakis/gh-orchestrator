import GitHubCoreModels
#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GHOrchestratorCore
import GitHubCore
import struct GitHubCoreModels.PRDiffPatch
import struct GitHubCoreModels.PRDiffRevision
import struct GitHubCoreModels.PRDiffSnapshot
import Testing
@testable import GHOrchestrator

struct BundledRustViewerFilesFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func signedFilesReplayAndBoundedContinuationStayWithTheirPeer() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        let account = UUID()
        let first = try await Connection.connect(identity)
        let pid = first.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        #expect(first.peer.capabilities == Connection.required)
        await #expect(throws: BackendXPCFailure.signedOut) { try await first.audit(account) }
        try await first.install(account, endpoint: endpoint)

        let subscription = try await first.configureAndSubscribe()
        let reference = try await first.reference(subscription)
        #expect(reference.address == .init(owner: "fixture", repository: "project", number: 1))
        #expect(reference.generation == subscription.checkpoint.generation)
        #expect(reference.incarnation == first.peer.incarnation)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await first.bind(reference, subscription: UUID())
        }
        let forged = BackendXPCReference(
            incarnation: reference.incarnation, generation: reference.generation, scope: reference.scope,
            id: UUID(), address: reference.address, head: reference.head, base: nil
        )
        await #expect(throws: BackendXPCFailure.staleReference) {
            try await first.bind(forged, subscription: subscription.id)
        }
        try await first.bind(reference, subscription: subscription.id)
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await first.read(.summary, reference: reference)
        }
        let before = try await trace(endpoint)
        #expect(before.isEmpty)
        let auditBefore = try await first.audit(account)

        let catalog = try await first.files(reference)
        #expect(catalog.changedFiles == 101)
        #expect(catalog.files.nodes.count == 100)
        let after = try #require(try catalog.files.pageInfo.nextCursor())
        #expect(after == "catalog-next")
        let tail = try await first.files(reference, after: after)
        #expect(tail.revision == catalog.revision)
        #expect(tail.files.nodes.map(\.path) == ["File101.swift"])
        #expect(try tail.files.pageInfo.nextCursor() == nil)
        let firstPage = BackendXPCViewerPatchPage(id: UUID(), number: 1, revision: catalog.revision)
        let secondPage = BackendXPCViewerPatchPage(id: UUID(), number: 2, revision: catalog.revision)
        let firstChunk = try await first.patch(firstPage, reference: reference)
        let secondChunk = try await first.patch(secondPage, reference: reference)
        #expect(firstChunk.nextOffset == nil && secondChunk.nextOffset == nil)
        let firstPatches = try JSONDecoder().decode([PRDiffPatch].self, from: firstChunk.bytes)
        let secondPatches = try JSONDecoder().decode([PRDiffPatch].self, from: secondChunk.bytes)
        #expect(firstPatches.count == 100)
        #expect(secondPatches.map(\.filename) == ["File101.swift"])
        verifyBaseline(try await trace(endpoint))
        let audit = try await first.audit(account)
        #expect(audit.entered == auditBefore.entered + 4)
        #expect(audit.terminal == auditBefore.terminal + 4)
        #expect(audit.attempts == auditBefore.attempts + 6)
        #expect(audit.swiftEntries == 0)

        try await first.unbind()
        try await control("late", endpoint)
        try await first.bind(reference, subscription: subscription.id)
        let late = try await first.files(reference)
        #expect(late.changedFiles == 2_100 && late.files.nodes.map(\.path) == ["File2100.swift"])
        let wrongRevision = try JSONDecoder().decode(
            PRDiffRevision.self, from: Data(#"{"id":"fixture-pr","baseRefOid":"wrong","headRefOid":"fixture-head"}"#.utf8)
        )
        let wrongPage = BackendXPCViewerPatchPage(id: UUID(), number: 21, revision: wrongRevision)
        let beforeWrongRevision = try await trace(endpoint)
        await #expect(throws: BackendXPCFailure.viewer(.diffRevisionChanged)) {
            try await first.patch(wrongPage, reference: reference)
        }
        #expect(try await trace(endpoint) == beforeWrongRevision)
        try await control("moved-base", endpoint)
        let latePage = BackendXPCViewerPatchPage(id: UUID(), number: 21, revision: late.revision)
        await #expect(throws: BackendXPCFailure.viewer(.diffRevisionChanged)) {
            try await first.patch(latePage, reference: reference)
        }
        let mismatched = try await trace(endpoint)
        #expect(mismatched.count == beforeWrongRevision.count + 2)
        #expect(mismatched.suffix(2).map(\.operation) == ["patch", "revision"])

        try await first.unbind()
        try await control("late", endpoint)
        try await first.bind(reference, subscription: subscription.id)
        _ = try await first.files(reference)
        let markerPage = BackendXPCViewerPatchPage(id: UUID(), number: 21, revision: late.revision)
        let marker = try await first.patch(markerPage, reference: reference)
        let markerOffset = try #require(marker.nextOffset)
        #expect(markerOffset == BackendXPCViewerPatchChunk.maximumBytes)
        let beforeChunks = try await trace(endpoint)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await first.patch(markerPage, offset: markerOffset + 1, reference: reference)
        }
        var joined = marker.bytes
        var offset: Int? = markerOffset
        while let current = offset {
            let chunk = try await first.patch(markerPage, offset: current, reference: reference)
            #expect(chunk.isValid(for: markerPage, offset: current))
            joined.append(chunk.bytes)
            offset = chunk.nextOffset
        }
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await first.patch(markerPage, offset: markerOffset, reference: reference)
        }
        #expect(try await trace(endpoint) == beforeChunks)
        let decoded = try JSONDecoder().decode([PRDiffPatch].self, from: joined)
        let patch = try #require(decoded.first)
        #expect(patch.filename == "File2100.swift")
        let text = try #require(patch.patch)
        let lines = text.split(separator: "\n")
        #expect(lines.count == 6_001 && lines.first == "@@ -1,6000 +1,6000 @@")
        #expect(lines.dropFirst(5_500).first == " line 5500 of the selected fixture file")

        let abandoned = BackendXPCViewerPatchPage(id: UUID(), number: 21, revision: late.revision)
        let abandonedRequest = UUID()
        let chunk = try await first.patch(abandoned, reference: reference, request: abandonedRequest)
        let abandonedOffset = try #require(chunk.nextOffset)
        let beforeAbandon = try await trace(endpoint)
        #expect(try await first.client.send(.cancel(abandonedRequest), on: first.peer) == .acknowledged)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await first.patch(abandoned, offset: abandonedOffset, reference: reference)
        }
        #expect(try await trace(endpoint) == beforeAbandon)

        try await control("hold", endpoint)
        let held = UUID()
        let pending = Task { try await first.patch(abandoned, reference: reference, request: held) }
        try await control("arrived", endpoint)
        _ = try await first.client.send(.cancel(held), on: first.peer)
        await #expect(throws: BackendXPCFailure.cancelled) { try await pending.value }
        try await control("release", endpoint)
        let cancelled = try await trace(endpoint)
        #expect(cancelled.count == beforeAbandon.count + 1 && cancelled.last?.operation == "patch")

        let crossing = BackendXPCViewerPatchPage(id: UUID(), number: 21, revision: late.revision)
        let crossingChunk = try await first.patch(crossing, reference: reference)
        let crossingOffset = try #require(crossingChunk.nextOffset)
        let beforeReplacement = try await trace(endpoint)
        let replacement = try await Connection.connect(identity)
        #expect(replacement.peer.incarnation == first.peer.incarnation && replacement.peer.connectionID != first.peer.connectionID)
        try await replacement.install(account, endpoint: endpoint)
        await #expect(throws: (any Error).self) {
            try await first.patch(crossing, offset: crossingOffset, reference: reference)
        }
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await replacement.bind(reference, subscription: subscription.id)
        }
        let nextSubscriber = try await replacement.subscribe(.dashboard(.observed))
        #expect(nextSubscriber.checkpoint.generation == reference.generation)
        try await replacement.bind(reference, subscription: nextSubscriber.id)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await replacement.patch(crossing, offset: crossingOffset, reference: reference)
        }
        #expect(try await trace(endpoint) == beforeReplacement)
        _ = try await replacement.client.send(.unsubscribe(nextSubscriber.id), on: replacement.peer)
        await #expect(throws: BackendXPCFailure.expiredReference) { try await replacement.files(reference) }
        #expect(try await trace(endpoint) == beforeReplacement)
        let terminal = try await replacement.audit(account)
        #expect(terminal.entered == terminal.terminal && terminal.swiftEntries == 0)
        print("RUST_VIEWER_FILES appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) audit=\(terminal)")
        _ = try await replacement.client.send(.retireAccount(account), on: replacement.peer)
        await first.client.shutdown()
        await replacement.client.shutdown()
    }

    private func verifyBaseline(_ calls: [Call]) {
        #expect(calls.map(\.operation) == ["catalog", "catalog-next", "patch", "revision", "patch", "revision"])
        #expect(calls.map(\.bytes) == [10_905, 295, 7_685, 115, 80, 115])
        #expect(calls.map(\.method) == ["POST", "POST", "GET", "POST", "GET", "POST"])
        let patch = "/repos/fixture/project/pulls/1/files?per_page=100&page="
        #expect(calls.map(\.target) == ["/graphql", "/graphql", patch + "1", "/graphql", patch + "2", "/graphql"])
        #expect(calls.allSatisfy { $0.status == 200 })
        let revision = "276901d5fa3751ec9c05d547731137a508b340ca9100d309b53fcd6610aa6e35"
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        #expect(calls.map(\.requestSHA256) == [
            "4c888465f4d34aa94fa41ec276b7dcc12e5f1e556a8da02836f459e0294bf5ea",
            "7eca712ab7850ecb07d4a8c53e6c4cba4b7946e93b02cd809d014331eeab5e40",
            empty, revision, empty, revision
        ])
        #expect(calls.map(\.quota.used) == [1, 2, 1, 3, 2, 4])
    }

    private struct Call: Decodable, Equatable {
        struct Quota: Decodable, Equatable { let used: Int }
        let method: String
        let target: String
        let operation: String
        let status: Int
        let bytes: Int
        let requestSHA256: String
        let responseSHA256: String
        let quota: Quota
    }

    private func control(_ command: String, _ endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "viewer/\(command)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    private func trace(_ endpoint: URL) async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "viewer/trace"))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
    }

    struct Connection {
        static let required: Set<BackendXPCCapability> = [.rustViewerFilesFixture, .dashboard, .lifecycle, .scopedState, .pullRequests]
        let client: BackendXPCClient
        let peer: BackendXPCPeer
        let channel: BackendXPCMachConnection

        static func connect(
            _ identity: XPCPeerIdentity, requiring required: Set<BackendXPCCapability> = Connection.required,
            requesting requested: Set<BackendXPCCapability> = BackendXPCCapability.ordinary
        ) async throws -> Self {
            let client = BackendXPCClient(capabilities: requested, requiredCapabilities: required) { _, onLoss in
                BackendXPCMachConnection(
                    connection: NSXPCConnection(serviceName: identity.identifier),
                    requirement: identity.requirement,
                    interface: NSXPCInterface(with: BackendXPCServiceWire.self), onLoss: onLoss
                )
            }
            let peer = try await client.ready()
            let channel = try #require(try await client.channel(for: peer) as? BackendXPCMachConnection)
            return Self(client: client, peer: peer, channel: channel)
        }

        func install(_ account: UUID, endpoint: URL) async throws {
            let control = XPCVerifiedSessionConnection(
                id: peer.connectionID, verifiedConnection: channel.physicalConnection, isCurrent: { channel.isCurrent }
            )
            var material = XPCSessionMaterial(accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", expiresAt: nil)
            material.rustFixtureEndpoint = endpoint
            let offer = try await control.prepare()
            try await control.install(material.seal(for: offer, generation: account))
        }

        func configureAndSubscribe(refresh: Bool = true, authored: Bool = false) async throws -> BackendXPCSubscription {
            let status = try await subscribe(.status)
            let category: BackendXPCDashboardCategory = authored ? .authored : .observed
            let settings = AppSettings(
                observedRepositories: [.init(owner: "fixture", name: "project"), .init(owner: "fixture", name: "another")],
                dashboardPullRequestScope: authored ? .mine : .all, graphQLSearchResultLimit: authored ? 2 : 3
            )
            let change = BackendXPCConfigurationChange(
                id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
                configuration: .init(settings), retiredNotificationScopes: []
            )
            _ = try await client.send(.configure(change, generation: status.checkpoint.generation), on: peer)
            let dashboard = try await subscribe(.dashboard(category))
            if refresh {
                _ = try await client.send(.refresh(category, generation: dashboard.checkpoint.generation), on: peer)
            }
            return dashboard
        }

        func subscribe(_ scope: BackendXPCScope) async throws -> BackendXPCSubscription {
            guard case .subscribed(let value) = try await client.send(.subscribe(scope: scope, after: nil), on: peer)
            else { throw BackendXPCFailure.invalidMessage }
            return value
        }

        func reference(
            _ subscription: BackendXPCSubscription,
            address: BackendXPCAddress = .init(owner: "fixture", repository: "project", number: 1)
        ) async throws -> BackendXPCReference {
            var after: BackendXPCCursor?
            for _ in 0..<4 {
                guard case .delivery(let delivery) = try await client.send(
                    .next(subscription: subscription.id, after: after, wait: true), on: peer
                ) else { throw BackendXPCFailure.invalidMessage }
                let events: [BackendXPCEvent] = switch delivery {
                case .snapshot(let event): [event]
                case .events(let events): events
                }
                for event in events {
                    after = event.cursor
                    if case .snapshot(.dashboard(let snapshot)) = event.update,
                       let reference = snapshot.rows.first(where: { $0.address == address })?.reference {
                        return reference
                    }
                }
            }
            throw BackendXPCFailure.invalidMessage
        }

        func bind(_ reference: BackendXPCReference, subscription: UUID) async throws {
            #expect(try await client.send(.rustViewerFiles(.bind(reference: reference, subscription: subscription)), on: peer) == .acknowledged)
        }

        func unbind() async throws {
            #expect(try await client.send(.rustViewerFiles(.unbind), on: peer) == .acknowledged)
        }

        func audit(_ account: UUID) async throws -> BackendXPCRustFixtureAudit {
            guard case .rustFixtureAudit(let audit) = try await client.send(.rustViewerFiles(.audit(account: account)), on: peer)
            else { throw BackendXPCFailure.invalidMessage }
            return audit
        }

        func files(_ reference: BackendXPCReference, after: String? = nil) async throws -> PRDiffSnapshot {
            guard case .files(let result) = try await read(.files(after: after), reference: reference)
            else { throw BackendXPCFailure.invalidMessage }
            return result
        }

        func patch(
            _ page: BackendXPCViewerPatchPage, offset: Int = 0, reference: BackendXPCReference, request: UUID = UUID()
        ) async throws -> BackendXPCViewerPatchChunk {
            guard case .patchPage(let result) = try await read(.patchPage(page, offset: offset), reference: reference, request: request)
            else { throw BackendXPCFailure.invalidMessage }
            return result
        }

        func read(
            _ operation: BackendXPCViewerRead.Operation, reference: BackendXPCReference, request: UUID = UUID()
        ) async throws -> BackendXPCViewerReadResult {
            let read = BackendXPCRead.viewer(.init(address: reference.address, operation: operation))
            guard case .read(.viewer(let result), _) = try await client.send(
                .read(read, generation: reference.generation), id: request, on: peer
            ) else { throw BackendXPCFailure.invalidMessage }
            return result
        }
    }
}
#endif
