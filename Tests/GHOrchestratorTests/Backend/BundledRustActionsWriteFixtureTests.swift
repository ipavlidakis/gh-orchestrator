#if RUST_BACKEND_BRIDGE_TESTS && RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
import Darwin
import Foundation
import struct GHOrchestratorCore.AppSettings
import GitHubCore
import Synchronization
import Testing
@testable import GHOrchestrator

struct BundledRustActionsWriteFixtureTests {
    private static let run = "/repos/fixture/project/actions/runs/99"
    private static let job = "/repos/fixture/project/actions/jobs/50/rerun"
    private static let failed = run + "/rerun-failed-jobs"
    private static var integrated: Bool {
        ProcessInfo.processInfo.environment["GH_RUST_ACTIONS_WRITES_INTEGRATED"] == "1"
    }

    @Test(.timeLimit(.minutes(1)))
    func signedRetriesFenceTheOriginalLeaseAndReconcileOnlyTheOriginalCommand() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_ACTIONS_WRITES_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        let fixture = WireFixture(endpoint: endpoint)
        if ProcessInfo.processInfo.environment["GH_RUST_ACTIONS_WRITES_ORIGIN"] == "viewer" {
            try await verifyViewerOrigin(identity, fixture: fixture)
            return
        }
        let account = UUID()
        try await verifyEndpointAdmission(identity, fixture: fixture)
        try await verifyRollbackTransport(fixture)

        let original = try await Connection.connect(identity, rust: true)
        try await original.install(account, endpoint: endpoint, rust: true)
        let pid = original.channel.mach.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        let reference = try await (Self.integrated ? original.configuredAuthoredReference() : original.list(account: account))
        let initialListing = try await fixture.listings()
        try #require(initialListing == 1)

        try await fixture.begin("accepted-job")
        let jobCommand = UUID()
        let jobOperation = jobWrite(reference, command: jobCommand)
        #expect(try await original.send(jobOperation, id: jobCommand) == .written(.dashboard(.rerunAccepted), generation: reference.generation))
        #expect(try await original.send(jobConfirm(reference, command: jobCommand))
                == .read(.dashboard(.retryConfirmed(true)), generation: reference.generation))
        await #expect(throws: BackendXPCFailure.alreadySubmitted) { try await original.send(jobOperation, id: jobCommand) }
        try await fixture.check([
            "initial-run", "jobs-page-1", "jobs-page-2", "fresh-permission", "current-run", "rerun-job"
        ], mutations: [Self.job])
        let firstAudit = try await original.audit(account)
        #expect(firstAudit.swiftEntries == 0)

        try await fixture.begin("fresh-permission-denied")
        let permittedDisplay = try await original.details(reference)
        let rejectedID = UUID()
        await #expect(throws: BackendXPCFailure.actions(.diagnostics(.retryNotPermitted))) {
            try await original.send(failedWrite(permittedDisplay, generation: reference.generation, command: rejectedID), id: rejectedID)
        }
        try await fixture.check(["display-run", "display-permission", "fresh-permission"], mutations: [])

        try await fixture.begin("cancelled-before-start")
        let preStart = try await original.details(reference)
        let preStartID = UUID()
        let cancelled = Task {
            try await original.send(failedWrite(preStart, generation: reference.generation, command: preStartID), id: preStartID)
        }
        try await fixture.control("arrived")
        #expect(try await original.send(.cancel(preStartID)) == .acknowledged)
        await #expect(throws: BackendXPCFailure.cancelled) { try await cancelled.value }
        try await fixture.control("release")
        try await fixture.check(["display-run", "display-permission", "fresh-permission", "current-run"], mutations: [])

        try await fixture.begin("retired-before-start")
        let pendingSelection = try await original.details(reference)
        let pendingID = UUID()
        let pending = Task {
            try await original.send(failedWrite(pendingSelection, generation: reference.generation, command: pendingID), id: pendingID)
        }
        try await fixture.control("arrived")
        let beforeStartReplacement = try await Connection.connect(identity, rust: true)
        try await beforeStartReplacement.install(account, endpoint: endpoint, rust: true)
        try await fixture.control("release")
        do {
            _ = try await pending.value
            Issue.record("Expected the retired preflight to stop before POST start")
        } catch let failure as BackendXPCFailure {
            #expect(failure == .cancelled || failure == .uncertain(command: pendingID))
        }
        try await fixture.check(["display-run", "display-permission", "fresh-permission", "current-run"], mutations: [])

        try await fixture.begin("retired-after-start")
        let started = try await beforeStartReplacement.details(reference)
        let startedID = UUID()
        let lost = Task {
            try await beforeStartReplacement.send(failedWrite(started, generation: reference.generation, command: startedID), id: startedID)
        }
        try await fixture.control("arrived")
        beforeStartReplacement.channel.mach.physicalConnection.invalidate()
        await #expect(throws: BackendXPCFailure.uncertain(command: startedID)) { try await lost.value }
        try await fixture.control("release")
        let replacement = try await Connection.connect(identity, rust: true)
        try await replacement.install(account, endpoint: endpoint, rust: true)
        #expect(replacement.peer.incarnation == original.peer.incarnation)
        #expect(replacement.peer.connectionID != beforeStartReplacement.peer.connectionID)
        try await assertUnconfirmed(replacement, reference: reference, selection: started, command: startedID)
        try await fixture.check([
            "display-run", "display-permission", "fresh-permission", "current-run",
            "rerun-failed-jobs", "confirmation-run"
        ], mutations: [Self.failed])

        try await fixture.begin("accepted-lost-ipc")
        let accepted = try await replacement.details(reference)
        let acceptedID = UUID()
        replacement.channel.dropNextReply()
        await #expect(throws: BackendXPCFailure.uncertain(command: acceptedID)) {
            try await replacement.send(failedWrite(accepted, generation: reference.generation, command: acceptedID), id: acceptedID)
        }
        #expect(replacement.channel.didDropReply)
        let reconnect = try await Connection.connect(identity, rust: true)
        try await reconnect.install(account, endpoint: endpoint, rust: true)
        #expect(reconnect.peer.incarnation == replacement.peer.incarnation)
        #expect(try await reconnect.send(failedConfirm(accepted, generation: reference.generation, command: acceptedID))
                == .read(.actionsFeature(.retryConfirmed(true)), generation: reference.generation))
        await #expect(throws: BackendXPCFailure.alreadySubmitted) {
            try await reconnect.send(failedWrite(accepted, generation: reference.generation, command: acceptedID), id: acceptedID)
        }
        try await fixture.check([
            "display-run", "display-permission", "fresh-permission", "current-run", "rerun-failed-jobs"
        ], mutations: [Self.failed])

        try await fixture.begin("uncertain-upstream")
        let uncertain = try await reconnect.details(reference)
        let uncertainID = UUID()
        await #expect(throws: BackendXPCFailure.uncertain(command: uncertainID)) {
            try await reconnect.send(failedWrite(uncertain, generation: reference.generation, command: uncertainID), id: uncertainID)
        }
        try await assertUnconfirmed(reconnect, reference: reference, selection: uncertain, command: uncertainID)
        try await fixture.check([
            "display-run", "display-permission", "fresh-permission", "current-run", "rerun-failed-jobs", "confirmation-run"
        ], mutations: [Self.failed], lostMutationReply: true)

        try await fixture.begin("uncertain-throttled-confirmation")
        let throttled = try await reconnect.details(reference)
        let throttledID = UUID()
        await #expect(throws: BackendXPCFailure.uncertain(command: throttledID)) {
            try await reconnect.send(failedWrite(throttled, generation: reference.generation, command: throttledID), id: throttledID)
        }
        let confirmation = failedConfirm(throttled, generation: reference.generation, command: throttledID)
        do {
            _ = try await reconnect.send(confirmation)
            Issue.record("Expected a typed throttle from the only confirmation GET")
        } catch BackendXPCFailure.throttled(let limit) {
            #expect(limit.bucket == .secondary)
        }
        #expect(try await reconnect.send(confirmation) == .read(.actionsFeature(.retryConfirmed(false)), generation: reference.generation))
        try await fixture.check([
            "display-run", "display-permission", "fresh-permission", "current-run", "rerun-failed-jobs", "confirmation-throttled"
        ], mutations: [Self.failed])
        #expect(try await fixture.trace().first?.validator == "\"retry-fixture-v1\"")
        #expect(try await fixture.listings() == initialListing)
        let audit = try await reconnect.audit(account)
        #expect(audit.swiftEntries == 0)
        #expect(audit.attempts - firstAudit.attempts == 34)

        let livePID = reconnect.channel.mach.physicalConnection.processIdentifier
        try #require(livePID == pid)
        try stopFixtureHelper(livePID)
        let swift = try await Connection.connect(identity, rust: false)
        try #require(swift.peer.incarnation != reconnect.peer.incarnation)
        try #require(swift.channel.mach.physicalConnection.processIdentifier != livePID)
        try await swift.install(account, endpoint: endpoint, rust: false)

        try await fixture.begin("swift-rollback")
        let restored = try await swift.configuredAuthoredReference()
        #expect(restored.address == reference.address)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await swift.send(failedConfirm(uncertain, generation: restored.generation, command: uncertainID))
        }
        #expect(try await fixture.trace().isEmpty)
        let restoredSelection = try await swift.details(restored)
        #expect(try await swift.send(failedConfirm(restoredSelection, generation: restored.generation, command: uncertainID))
                == .read(.actionsFeature(.retryConfirmed(false)), generation: restored.generation))
        try await fixture.check(["display-run", "display-permission"], mutations: [])
        let explicit = UUID()
        #expect(try await swift.send(jobWrite(restored, command: explicit), id: explicit)
                == .written(.dashboard(.rerunAccepted), generation: restored.generation))
        try await fixture.check([
            "display-run", "display-permission", "initial-run", "jobs-page-1", "jobs-page-2",
            "fresh-permission", "current-run", "rerun-job"
        ], mutations: [Self.job])
        #expect(try await fixture.listings() == initialListing + 1)
        await swift.client.shutdown()

        await original.client.shutdown()
        await beforeStartReplacement.client.shutdown()
        await replacement.client.shutdown()
        await reconnect.client.shutdown()
    }

    private func verifyViewerOrigin(_ identity: XPCPeerIdentity, fixture: WireFixture) async throws {
        typealias ViewerConnection = BundledRustViewerFilesFixtureTests.Connection
        let exclusive: Set<BackendXPCCapability> = [
            .rustViewerActionsFixture, .rustActionsWritesFixture, .dashboard, .lifecycle, .scopedState, .pullRequests, .actions
        ]
        let capabilities = Self.integrated ? BackendXPCCapability.ordinary.union([.rustIntegratedFixture]) : exclusive
        let connection = try await ViewerConnection.connect(identity, requiring: capabilities, requesting: [])
        #expect(connection.peer.capabilities == capabilities)
        let account = UUID()
        try await connection.install(account, endpoint: fixture.endpoint)
        let subscription = try await connection.configureAndSubscribe(refresh: false)
        let dashboard = try await connection.reference(subscription)
        try await connection.bind(dashboard, subscription: subscription.id)
        guard case .checks(let page) = try await connection.read(.checks(after: nil), reference: dashboard)
        else { throw BackendXPCFailure.invalidMessage }
        let reference = try #require(page.actionsReference)
        #expect(reference.scope == .pullRequest(dashboard.address) && reference.address == dashboard.address)
        #expect(reference.incarnation == connection.peer.incarnation && reference.generation == dashboard.generation)
        let repository = try #require(reference.address.viewerAddress?.repository)
        let target = try #require(page.checks.nodes.first?.actionsTarget(in: repository))
        try #require(target == .job(id: 50, runID: 99))
        let listings = try await fixture.listings()
        let before = try await connection.audit(account)

        try await fixture.begin("viewer-origin")
        let details = BackendXPCOperation.read(.actionsFeature(.details(.viewer(reference), target: target)),
                                               generation: reference.generation)
        guard case .read(.actionsFeature(.details(let selection, let presentation)), let generation) =
            try await connection.client.send(details, on: connection.peer)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(generation == reference.generation && selection.address == reference.address)
        #expect(presentation.runID == 99 && presentation.runAttempt == 3 && presentation.jobID == 50 && presentation.viewerCanRetry)
        let command = UUID()
        let write = failedWrite(selection, generation: generation, command: command)
        let confirm = failedConfirm(selection, generation: generation, command: command)
        #expect(try await connection.client.send(write, id: command, on: connection.peer)
                == .written(.actionsFeature(.rerunAccepted), generation: generation))
        let accepted = try await fixture.trace()
        try await fixture.check([
            "display-job", "display-run", "display-permission", "fresh-permission", "current-run", "rerun-failed-jobs"
        ], mutations: [Self.failed])
        #expect(accepted.last?.status == 201 && accepted.last?.mutationApplied == true)
        #expect(try await connection.client.send(confirm, on: connection.peer)
                == .read(.actionsFeature(.retryConfirmed(true)), generation: generation))
        #expect(try await fixture.trace() == accepted)

        try await connection.unbind()
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await connection.client.send(confirm, on: connection.peer)
        }
        let retiredCommand = UUID()
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await connection.client.send(
                failedWrite(selection, generation: generation, command: retiredCommand), id: retiredCommand, on: connection.peer
            )
        }
        #expect(try await fixture.trace() == accepted)
        #expect(try await fixture.listings() == listings)
        let audit = try await connection.audit(account)
        #expect(audit.entered - before.entered == 5)
        let terminals = audit.terminal - before.terminal
        if Self.integrated {
            #expect(terminals >= 5)
        } else {
            #expect(terminals == 5)
        }
        #expect(audit.attempts - before.attempts == 6 && audit.swiftEntries == 0)
        print("RUST_VIEWER_ACTIONS_WRITE_SIGNED entered=5 effects=6 terminals=\(terminals) swiftEntries=0")
        await connection.client.shutdown()
    }

    private func verifyEndpointAdmission(_ identity: XPCPeerIdentity, fixture: WireFixture) async throws {
        let endpoint = fixture.endpoint
        let port = try #require(endpoint.port)
        typealias Negotiation = BundledRustViewerFilesFixtureTests.Connection
        let writes: BackendXPCCapability = .rustActionsWritesFixture
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Negotiation.connect(identity, requiring: [.actions, writes], requesting: [])
        }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Negotiation.connect(identity, requiring: [.rustDashboardActionsFixture, writes], requesting: [])
        }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Negotiation.connect(identity, requiring: [.rustSchedulerFixture, .actions, writes], requesting: [])
        }
        let validSwift = XPCSessionMaterial.rollbackMaterial(endpoint: endpoint)
        var rustOnly = XPCSessionMaterial.rollbackMaterial(endpoint: nil)
        rustOnly.rustFixtureEndpoint = endpoint
        var both = validSwift
        both.rustFixtureEndpoint = endpoint

        let malformed = [
            "http://localhost:\(port)",
            "http://127.0.0.1",
            "https://127.0.0.1:\(port)",
            "http://127.0.0.1:\(port)/feature",
            "http://127.0.0.1:\(port)?feature=fixture",
            "http://fixture@127.0.0.1:\(port)",
        ]
        var rejects: [(material: XPCSessionMaterial, rust: Bool)] = [
            (.rollbackMaterial(endpoint: nil), false),
            (.rollbackMaterial(endpoint: endpoint, token: "rejected-fixture-token"), false),
            (.rollbackMaterial(endpoint: endpoint, tokenType: "Basic"), false),
            (both, false),
            (both, true),
            (rustOnly, false),
            (validSwift, true),
        ]
        for value in malformed {
            let invalid = try #require(URL(string: value))
            rejects.append((.rollbackMaterial(endpoint: invalid), false))
        }

        let actionCount = try await fixture.trace().count
        let userCount = try await fixture.userCalls().count
        for (material, rust) in rejects {
            let connection = try await Connection.connect(identity, rust: rust)
            await #expect(throws: XPCSessionControlError.rejected) {
                try await connection.install(UUID(), material: material)
            }
            await connection.client.shutdown()
        }
        #expect(try await fixture.trace().count == actionCount)
        #expect(try await fixture.userCalls().count == userCount)
    }

    private func verifyRollbackTransport(_ fixture: WireFixture) async throws {
        let transport = BackendNativeProbeHTTPTransport()
        let url = try #require(URL(string: "https://api.github.com/user"))
        var authenticated = URLRequest(url: url)
        authenticated.setValue(BackendNativeProbeHTTPTransport.authorization, forHTTPHeaderField: "Authorization")
        let request = authenticated
        let before = try await fixture.userCalls().count
        await #expect(throws: URLError(.unsupportedURL)) { try await transport.data(for: request) }

        let account = UUID()
        let session = XPCServiceSession()
        defer { session.invalidate() }
        session.authorizeHandshake()
        let offer = try #require(session.prepare())
        let material = XPCSessionMaterial.rollbackMaterial(endpoint: fixture.endpoint)
        try #require(session.install(try material.seal(for: offer, generation: account)))
        let context = BackendXPCSessionContext(session: session, account: account)
        authenticated.setValue("Bearer rejected-fixture-token", forHTTPHeaderField: "Authorization")
        let wrongBearer = authenticated
        await #expect(throws: URLError(.unsupportedURL)) {
            try await BackendXPCSessionContext.$current.withValue(context) { try await transport.data(for: wrongBearer) }
        }
        authenticated = request
        authenticated.url = try #require(URL(string: "https://example.test/user"))
        let wrongOrigin = authenticated
        await #expect(throws: URLError(.unsupportedURL)) {
            try await BackendXPCSessionContext.$current.withValue(context) { try await transport.data(for: wrongOrigin) }
        }
        #expect(try await fixture.userCalls().count == before)

        try await fixture.userMode("redirect")
        let (_, response) = try await BackendXPCSessionContext.$current.withValue(context) {
            try await transport.data(for: request)
        }
        try await fixture.userMode("normal")
        #expect((response as? HTTPURLResponse)?.statusCode == 302)
        let calls = try await fixture.userCalls()
        #expect(calls.dropFirst(before).map(\.status) == [302])
    }

    private func assertUnconfirmed(
        _ connection: Connection, reference: BackendXPCReference, selection: BackendXPCActionsSelection, command: UUID
    ) async throws {
        let confirm = failedConfirm(selection, generation: reference.generation, command: command)
        for _ in 0..<2 {
            #expect(try await connection.send(confirm)
                    == .read(.actionsFeature(.retryConfirmed(false)), generation: reference.generation))
        }
        await #expect(throws: BackendXPCFailure.alreadySubmitted) {
            try await connection.send(failedWrite(selection, generation: reference.generation, command: command), id: command)
        }
    }

    private func jobWrite(_ reference: BackendXPCReference, command: UUID) -> BackendXPCOperation {
        .write(.dashboard(.rerunJob(reference, runID: 99, jobID: 50, command: command)), generation: reference.generation)
    }

    private func jobConfirm(_ reference: BackendXPCReference, command: UUID) -> BackendXPCOperation {
        .read(.dashboard(.confirmRetry(reference, runID: 99, jobID: 50, command: command)), generation: reference.generation)
    }

    private func failedWrite(
        _ selection: BackendXPCActionsSelection, generation: BackendXPCGeneration, command: UUID
    ) -> BackendXPCOperation {
        .write(.actionsFeature(.rerunFailedJobs(selection, command: command)), generation: generation)
    }

    private func failedConfirm(
        _ selection: BackendXPCActionsSelection, generation: BackendXPCGeneration, command: UUID
    ) -> BackendXPCOperation {
        .read(.actionsFeature(.confirmRetry(selection, command: command)), generation: generation)
    }

    private func stopFixtureHelper(_ pid: Int32) throws {
        let expected = Bundle.main.bundleURL
            .appending(path: "Contents/XPCServices/GHOrchestratorXPC.xpc/Contents/MacOS/GHOrchestratorXPC")
            .resolvingSymlinksInPath()
        var path = [CChar](repeating: 0, count: 4096)
        let capacity = UInt32(path.count)
        try #require(proc_pidpath(pid, &path, capacity) > 0)
        let bytes = path.prefix(while: { $0 != 0 }).map { UInt8(bitPattern: $0) }
        let actual = URL(fileURLWithPath: String(decoding: bytes, as: UTF8.self)).resolvingSymlinksInPath()
        try #require(actual == expected)
        try #require(kill(pid, SIGKILL) == 0)
    }

    private struct WireFixture {
        let endpoint: URL

        struct UserCall: Decodable { let status: Int }

        struct Call: Decodable, Equatable {
            let operation: String
            let method: String
            let target: String
            let status: Int?
            let validator: String?
            let requestSHA256: String
            let responseSHA256: String
            let mutationApplied: Bool
        }

        func begin(_ name: String) async throws { try await control("begin/" + name) }

        func control(_ action: String) async throws {
            let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "actions-writes-fixture/" + action))
            try #require((response as? HTTPURLResponse)?.statusCode == 204)
        }

        func trace() async throws -> [Call] {
            let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "actions-writes-fixture/trace"))
            try #require((response as? HTTPURLResponse)?.statusCode == 200)
            return try JSONDecoder().decode([Call].self, from: data)
        }

        func listings() async throws -> Int {
            let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "dashboard/trace"))
            try #require((response as? HTTPURLResponse)?.statusCode == 200)
            return try #require(JSONSerialization.jsonObject(with: data) as? [Any]).count
        }

        func userMode(_ mode: String) async throws {
            let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: mode))
            try #require((response as? HTTPURLResponse)?.statusCode == 204)
        }

        func userCalls() async throws -> [UserCall] {
            let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "trace"))
            try #require((response as? HTTPURLResponse)?.statusCode == 200)
            return try JSONDecoder().decode([UserCall].self, from: data)
        }

        func check(_ operations: [String], mutations: [String], lostMutationReply: Bool = false) async throws {
            let calls = try await trace()
            #expect(calls.map(\.operation) == operations)
            #expect(calls.filter { $0.method == "POST" && $0.target != "/graphql" }.map(\.target) == mutations)
            #expect(calls.filter { $0.operation == "current-run" || $0.operation.hasPrefix("confirmation") }
                .allSatisfy { $0.method == "GET" && $0.target == BundledRustActionsWriteFixtureTests.run && $0.validator == nil })
            let permissionHash = "ccd74b7c1d3abac9147e9da8e5b04281055cc4f5744d25eb0c28fe73ce6346ec"
            #expect(calls.filter { $0.target == "/graphql" }.allSatisfy { $0.requestSHA256 == permissionHash })
            let newerRunHash = "d3527b6b6457d9a6a123bee4b217822239b10ba73d0a3e28a6e9c16d2c3e3dd2"
            #expect(calls.filter { $0.operation == "confirmation-run" }.allSatisfy { $0.responseSHA256 == newerRunHash })
            let lost = calls.filter { $0.status == nil }
            #expect(lost.count == (lostMutationReply ? 1 : 0))
            #expect(lost.allSatisfy { $0.mutationApplied && $0.method == "POST" && $0.target == BundledRustActionsWriteFixtureTests.failed })
            #expect(calls.filter { $0.operation == "confirmation-throttled" }.allSatisfy { $0.status == 429 })
        }
    }

    private final class LossChannel: BackendXPCChannel {
        let mach: BackendXPCMachConnection
        private struct Drop {
            var next = false
            var consumed = false
        }
        private let drop = Mutex(Drop())

        init(_ mach: BackendXPCMachConnection) { self.mach = mach }

        var didDropReply: Bool { drop.withLock { $0.consumed } }
        func dropNextReply() { drop.withLock { $0.next = true } }

        func hello(_ bytes: Data) async throws -> Data { try await mach.hello(bytes) }

        func exchange(_ bytes: Data) async throws -> Data {
            let reply = try await mach.exchange(bytes)
            let lose = drop.withLock { state in
                guard state.next else { return false }
                state.next = false
                state.consumed = true
                return true
            }
            if lose {
                mach.physicalConnection.invalidate()
                throw BackendXPCFailure.disconnected
            }
            return reply
        }

        func invalidate() { mach.invalidate() }
    }

    private struct Connection {
        let client: BackendXPCClient
        let peer: BackendXPCPeer
        let channel: LossChannel

        static func connect(_ identity: XPCPeerIdentity, rust: Bool) async throws -> Self {
            let fixtures: Set<BackendXPCCapability>
            if rust {
                fixtures = integrated ? BackendXPCCapability.ordinary.union([.rustIntegratedFixture])
                    : [.rustDashboardActionsFixture, .rustActionsWritesFixture]
            } else {
                fixtures = []
            }
            let client = BackendXPCClient(
                capabilities: [.scopedState, .dashboard, .actions, .lifecycle], requiredCapabilities: fixtures
            ) { _, onLoss in
                LossChannel(BackendXPCMachConnection(
                    connection: NSXPCConnection(serviceName: identity.identifier),
                    requirement: identity.requirement,
                    interface: NSXPCInterface(with: BackendXPCServiceWire.self),
                    onLoss: onLoss
                ))
            }
            let peer = try await client.ready()
            let channel = try #require(try await client.channel(for: peer) as? LossChannel)
            return .init(client: client, peer: peer, channel: channel)
        }

        func install(_ account: UUID, endpoint: URL, rust: Bool) async throws {
            var material = XPCSessionMaterial.rollbackMaterial(endpoint: rust ? nil : endpoint)
            if rust { material.rustFixtureEndpoint = endpoint }
            try await install(account, material: material)
        }

        func install(_ account: UUID, material: XPCSessionMaterial) async throws {
            let mach = channel.mach
            let control = XPCVerifiedSessionConnection(
                id: peer.connectionID, verifiedConnection: mach.physicalConnection, isCurrent: { mach.isCurrent }
            )
            let offer = try await control.prepare()
            try await control.install(material.seal(for: offer, generation: account))
        }

        func send(_ operation: BackendXPCOperation, id: UUID = UUID()) async throws -> BackendXPCResult {
            try await client.send(operation, id: id, on: peer)
        }

        func audit(_ account: UUID) async throws -> BackendXPCRustFixtureAudit {
            guard case .rustDashboard(.audit(let result)) = try await send(.rustDashboard(.audit(account: account)))
            else { throw BackendXPCFailure.invalidMessage }
            return result
        }

        func list(account: UUID) async throws -> BackendXPCReference {
            let listing = BackendXPCRustDashboardListing(category: .authored, pageSize: 2, repositories: [])
            guard case .rustDashboard(.listing(let snapshot)) = try await send(.rustDashboard(.list(account: account, listing)))
            else { throw BackendXPCFailure.invalidMessage }
            return try #require(snapshot.rows.first { $0.address.owner == "fixture" }?.reference)
        }

        func details(_ reference: BackendXPCReference) async throws -> BackendXPCActionsSelection {
            guard case .read(.actionsFeature(.details(let selection, let presentation)), _) = try await send(
                .read(.actionsFeature(.details(.dashboard(reference), target: .run(id: 99))), generation: reference.generation)
            ) else { throw BackendXPCFailure.invalidMessage }
            #expect(presentation.runAttempt == 3 && presentation.viewerCanRetry && !presentation.retryLimitReached)
            return selection
        }

        func configuredAuthoredReference() async throws -> BackendXPCReference {
            let scope = BackendXPCScope.dashboard(.authored)
            guard case .subscribed(let initial) = try await send(.subscribe(scope: scope, after: nil))
            else { throw BackendXPCFailure.invalidMessage }
            var settings = AppSettings(dashboardPullRequestScope: .mine, pollingIntervalSeconds: 60)
            settings.graphQLSearchResultLimit = 2
            let change = BackendXPCConfigurationChange(
                id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
                configuration: .init(settings), retiredNotificationScopes: []
            )
            guard case .configured(let checkpoint) = try await send(.configure(change, generation: initial.checkpoint.generation))
            else { throw BackendXPCFailure.invalidMessage }
            let deadline = ContinuousClock.now + .seconds(5)
            while ContinuousClock.now < deadline {
                if case .subscribed(let current) = try await send(.subscribe(scope: scope, after: nil)),
                   current.checkpoint.generation == checkpoint.generation,
                   case .snapshot(let event) = current.delivery,
                   case .snapshot(.dashboard(.ready(let rows))) = event.update,
                   let reference = rows.first(where: { $0.address.owner == "fixture" })?.reference {
                    return reference
                }
                try await Task.sleep(for: .milliseconds(5))
            }
            throw BackendXPCFailure.unavailable
        }
    }
}

private extension XPCSessionMaterial {
    static func rollbackMaterial(
        endpoint: URL?, token: String = XPCSessionMaterial.rustFixtureToken, tokenType: String = "Bearer"
    ) -> Self {
        var material = Self(accessToken: token, tokenType: tokenType, expiresAt: nil)
        material.fixtureEndpoint = endpoint
        return material
    }
}
#endif
