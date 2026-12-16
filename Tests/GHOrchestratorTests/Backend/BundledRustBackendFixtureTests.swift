#if RUST_BACKEND_BRIDGE_TESTS
import Darwin
import Foundation
import Testing
@testable import GHOrchestrator

struct BundledRustBackendFixtureTests {
    private let expected = Data(#"{"login":"signed-rust-fixture"}"#.utf8)

    @Test(.timeLimit(.minutes(1)))
    func signedRustFixtureWithConditionalReadsAndRetiredLeases() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        let account = UUID()

        let rejected = try await Connection.connect(identity: identity)
        await #expect(throws: BackendXPCFailure.signedOut) { try await rejected.read(account) }
        await #expect(throws: XPCSessionControlError.rejected) {
            try await rejected.install(account, endpoint: nil)
        }

        let superseded = try await Connection.connect(identity: identity)
        let delayedOffer = try await superseded.sessionControl.prepare()
        let first = try await Connection.connect(identity: identity)
        let pid = first.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        try await first.install(account, endpoint: endpoint)
        await #expect(throws: XPCSessionControlError.rejected) {
            try await superseded.install(account, endpoint: endpoint, prepared: delayedOffer)
        }
        await superseded.client.shutdown()
        #expect(try await first.read(account) == .rustFixtureRead(expected))
        #expect(try await first.read(account) == .rustFixtureRead(expected))
        let initialAudit = try await first.audit(account)
        #expect(initialAudit == .init(entered: 2, attempts: 2, terminal: 2, swiftEntries: 0))
        print("RUST_BRIDGE_INITIAL appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) audit=\(initialAudit)")
        let initial = try await calls(endpoint)
        #expect(initial.map(\.status) == [200, 304])
        #expect(initial.map(\.validator) == [nil, #""signed-fixture-v1""#])
        #expect(initial.map(\.bytes) == [expected.count, 0])
        #expect(initial.allSatisfy { $0.method == "GET" && $0.target == "/user" && $0.resource == "core" })

        // An unsupported feature cannot cross the negotiated fixture boundary.
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await first.client.send(.read(.repositories(after: nil), generation: .init()), on: first.peer)
        }
        #expect(try await first.audit(account).swiftEntries == 0)

        // Exercise the guard using an ordinary v2 connection left outside the Rust route.
        let incompatible = try await Connection.connect(identity: identity, rust: false)
        await #expect(throws: XPCSessionControlError.rejected) {
            try await incompatible.install(account, endpoint: nil)
        }
        let ordinary = try await Connection.connect(identity: identity, rust: false)
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await ordinary.client.send(.subscribe(scope: .status, after: nil), on: ordinary.peer)
        }
        await incompatible.client.shutdown()
        #expect(try await first.audit(account).swiftEntries == 1)

        let beforeAdmission = UUID()
        #expect(try await first.client.send(.cancel(beforeAdmission), on: first.peer) == .acknowledged)
        await #expect(throws: BackendXPCFailure.cancelled) { try await first.read(account, id: beforeAdmission) }
        #expect(try await calls(endpoint) == initial)

        try await command("hold", at: endpoint)
        let held = UUID()
        let pending = Task { try await first.read(account, id: held) }
        try await command("arrived", at: endpoint)
        let second = try await Connection.connect(identity: identity)
        #expect(second.peer.incarnation == first.peer.incarnation)
        await first.client.disconnect()
        await #expect(throws: (any Error).self) { try await pending.value }
        try await second.install(account, endpoint: endpoint)
        try await command("release", at: endpoint)
        #expect(try await second.read(account) == .rustFixtureRead(expected))
        let afterReconnect = try await calls(endpoint)
        #expect(afterReconnect.map(\.status) == [200, 304, 200, 304])
        #expect(afterReconnect.last?.validator == #""signed-fixture-v1""#)

        try await command("throttle", at: endpoint)
        await expectThrottle { try await second.read(account) }
        let afterLimit = try await calls(endpoint)
        let third = try await Connection.connect(identity: identity)
        await second.client.disconnect()
        try await third.install(account, endpoint: endpoint)
        await expectThrottle { try await third.read(account) }
        #expect(try await calls(endpoint) == afterLimit)
        let ownership = try await third.audit(account)
        #expect(ownership == .init(entered: 6, attempts: 5, terminal: 6, swiftEntries: 1))
        print("RUST_BRIDGE_RECONNECT audit=\(ownership)")

        try await command("normal", at: endpoint)
        let cleanup = try await Connection.connect(identity: identity)
        await third.client.disconnect()
        #expect(try await cleanup.client.send(.retireAccount(account), on: cleanup.peer) == .acknowledged)
        let replacementAccount = UUID()
        let replacement = try await Connection.connect(identity: identity)
        try await replacement.install(replacementAccount, endpoint: endpoint)
        await #expect(throws: BackendXPCFailure.staleGeneration) { try await replacement.read(account) }
        #expect(try await replacement.read(replacementAccount) == .rustFixtureRead(expected))
        #expect(try await calls(endpoint).last?.validator == nil)
        #expect(try await calls(endpoint).last?.status == 200)

        try await command("redirect", at: endpoint)
        let beforeRedirect = try await calls(endpoint).count
        await #expect(throws: BackendXPCFailure.unavailable) { try await replacement.read(replacementAccount) }
        #expect(try await calls(endpoint).count == beforeRedirect + 1)
        #expect(try await calls(endpoint).last?.status == 302)

        try await command("reject", at: endpoint)
        await #expect(throws: BackendXPCFailure.signedOut) { try await replacement.read(replacementAccount) }
        let rejectedAccount = try await Connection.connect(identity: identity)
        await #expect(throws: XPCSessionControlError.rejected) {
            try await rejectedAccount.install(replacementAccount, endpoint: endpoint)
        }

        // Stop only the verified helper embedded in this hosted test's isolated app.
        try Self.stopFixtureHelper(pid)
        await #expect(throws: (any Error).self) { try await rejectedAccount.channel.hello(Data()) }
        let fresh = try await Connection.connect(identity: identity, rust: false)
        #expect(fresh.peer.incarnation != replacement.peer.incarnation)
        #expect(fresh.channel.physicalConnection.processIdentifier != pid)
        print("RUST_BRIDGE_REPLACEMENT retiredPID=\(pid) freshPID=\(fresh.channel.physicalConnection.processIdentifier)")
        try await fresh.install(UUID(), endpoint: nil)
        let restored = try await fresh.client.send(.subscribe(scope: .status, after: nil), on: fresh.peer)
        if case .subscribed(let status) = restored {
            #expect(status.checkpoint.scope == .status)
        } else {
            Issue.record("Expected a Swift XPC status subscription after helper replacement")
        }
        await fresh.client.shutdown()
        try verifyInvalidationWinsTaskStart(endpoint)

        await rejected.client.shutdown()
        await ordinary.client.shutdown()
        await second.client.shutdown()
        await third.client.shutdown()
        await cleanup.client.shutdown()
        await replacement.client.shutdown()
        await rejectedAccount.client.shutdown()
    }

    /// Call with the PID of a peer verified by the signed fixture handshake.
    static func stopFixtureHelper(_ pid: Int32) throws {
        try verifyFixtureHelper(pid)
        try #require(kill(pid, SIGKILL) == 0)
    }

    static func verifyFixtureHelper(_ pid: Int32) throws {
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        let expected = Bundle.main.bundleURL
            .appending(path: "Contents/XPCServices/GHOrchestratorXPC.xpc/Contents/MacOS/GHOrchestratorXPC")
            .resolvingSymlinksInPath()
        var path = [CChar](repeating: 0, count: 4096)
        let capacity = UInt32(path.count)
        try #require(proc_pidpath(pid, &path, capacity) > 0)
        let bytes = path.prefix(while: { $0 != 0 }).map { UInt8(bitPattern: $0) }
        let actual = URL(fileURLWithPath: String(decoding: bytes, as: UTF8.self)).resolvingSymlinksInPath()
        try #require(actual == expected)
    }

    private func verifyInvalidationWinsTaskStart(_ endpoint: URL) throws {
        let session = XPCServiceSession()
        let account = UUID()
        session.authorizeHandshake(transport: .rustLoopback)
        let offer = try #require(session.prepare())
        var material = XPCSessionMaterial(accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", expiresAt: nil)
        material.rustFixtureEndpoint = endpoint
        try #require(session.install(try material.seal(for: offer, generation: account)))
        session.invalidate()
        var constructedTask = false
        #expect(throws: CancellationError.self) {
            try session.startFixtureTask(generation: account, id: UUID()) { _ in
                constructedTask = true
                return URLSession.shared.dataTask(with: endpoint.appending(path: "user"))
            }
        }
        #expect(!constructedTask)
    }

    private func expectThrottle(_ read: () async throws -> BackendXPCResult) async {
        do {
            _ = try await read()
            Issue.record("Expected Rust to report the retained throttle")
        } catch BackendXPCFailure.throttled(let limit) {
            #expect(limit.bucket == .rest)
            #expect(limit.retryAt.map { $0 > Date() } == true)
        } catch {
            Issue.record(error)
        }
    }

    private struct Call: Decodable, Equatable {
        let method: String
        let target: String
        let validator: String?
        let status: Int
        let bytes: Int
        let resource: String
    }

    private func command(_ action: String, at endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: action))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    private func calls(_ endpoint: URL) async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: "trace"))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
    }

    private struct Connection {
        let client: BackendXPCClient
        let peer: BackendXPCPeer
        let channel: BackendXPCMachConnection

        static func connect(identity: XPCPeerIdentity, rust: Bool = true) async throws -> Self {
            let client = BackendXPCClient(requiredCapabilities: rust ? [.rustFixture] : []) { _, onLoss in
                BackendXPCMachConnection(
                    connection: NSXPCConnection(serviceName: identity.identifier),
                    requirement: identity.requirement,
                    interface: NSXPCInterface(with: BackendXPCServiceWire.self),
                    onLoss: onLoss
                )
            }
            let peer = try await client.ready()
            let channel = try #require(try await client.channel(for: peer) as? BackendXPCMachConnection)
            return Self(client: client, peer: peer, channel: channel)
        }

        var sessionControl: XPCVerifiedSessionConnection {
            XPCVerifiedSessionConnection(
                id: peer.connectionID, verifiedConnection: channel.physicalConnection, isCurrent: { channel.isCurrent }
            )
        }

        func install(_ account: UUID, endpoint: URL?, prepared: XPCSessionMaterial.Offer? = nil) async throws {
            let control = sessionControl
            var material = XPCSessionMaterial(accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", expiresAt: nil)
            material.rustFixtureEndpoint = endpoint
            if let prepared {
                try await control.install(material.seal(for: prepared, generation: account))
            } else {
                let offer = try await control.prepare()
                try await control.install(material.seal(for: offer, generation: account))
            }
        }

        func read(_ account: UUID, id: UUID = UUID()) async throws -> BackendXPCResult {
            try await client.send(.rustFixtureRead(account: account), id: id, on: peer)
        }

        func audit(_ account: UUID) async throws -> BackendXPCRustFixtureAudit {
            guard case .rustFixtureAudit(let audit) = try await client.send(.rustFixtureAudit(account: account), on: peer) else {
                throw BackendXPCFailure.invalidMessage
            }
            return audit
        }
    }
}
#endif
