#if XPC_SESSION_PROOF
import Foundation
import GHOrchestratorCore
import struct GitHubCoreModels.GitHubSession
import Security
import os

@main
@MainActor
struct SessionProofClient {
    private static let legacyUser = "gho-legacy-session-fixture"
    private static let replacementUser = "gho-replacement-session-fixture"
    private let probe = TransportProofClient()

    static func main() async {
        do {
            try await SessionProofClient().run(Array(CommandLine.arguments.dropFirst()))
        } catch GitHubCredentialStoreError.keychainFailure(let operation, let status) {
            print("FAIL session proof Keychain \(operation) OSStatus=\(status)")
            exit(EXIT_FAILURE)
        } catch {
            // This runner prints only fixture assertions and numeric system errors.
            let failure = error as NSError
            let result = error as? Failure
            print("FAIL session proof \(result?.check ?? "\(failure.domain)/\(failure.code)")")
            exit(EXIT_FAILURE)
        }
    }

    private func run(_ arguments: [String]) async throws {
        guard arguments.count == 1, let mode = arguments.first else { throw Failure("specify one proof mode") }
        guard let peer = XPCPeerIdentity() else { throw Failure("invalid signed peer requirement") }
        if mode == "reject-client" || mode == "reject-service" {
            try checkDeniedPeer(mode, peer: peer)
            return
        }

        guard SecKeychainSetUserInteractionAllowed(false) == errSecSuccess else {
            throw Failure("disable Keychain authorization prompts")
        }
        let store: KeychainGitHubCredentialStore
        switch mode {
        case "host":
            store = KeychainGitHubCredentialStore(service: "GHOrchestrator.session-proof.\(UUID().uuidString)")
            let credentials = AppGitHubCredentials(store: store)
            try credentials.replaceSession(fixture(username: Self.legacyUser))
        case "guest-upgrade", "guest-lifecycle":
            try require(isVirtualMac(), "deployed Keychain fixture requires a dedicated virtual Mac")
            store = KeychainGitHubCredentialStore()
        default:
            throw Failure("unknown proof mode")
        }
        defer { if mode == "host" { try? store.deleteSession() } }

        let credentials = AppGitHubCredentials(store: store)
        guard let legacy = try credentials.loadSession(), legacy.username == Self.legacyUser else {
            throw Failure("legacy app-owned fixture session missing")
        }
        print("PASS restored synthetic legacy session with Keychain UI disabled")
        let broker = XPCSessionBroker(credentials: credentials)
        if mode != "guest-lifecycle" {
            try await checkRecovery(broker, peer: peer)
            if mode == "guest-upgrade" { await broker.shutdown() }
            try require(try credentials.loadSession() == legacy, "recovery preserved the legacy item")
            print("PASS helper recovery preserved the exact legacy session")
        }
        if mode != "guest-upgrade" {
            try await checkLifecycle(broker, credentials: credentials, peer: peer)
        }
    }

    private func checkRecovery(_ broker: XPCSessionBroker, peer: XPCPeerIdentity) async throws {
        let first = try await provision(broker, peer: peer)
        try first.connection.requireSession(first.receipt, eligible: true)
        // The signed handshake and path/inode check identify this proof's own embedded helper.
        try require(kill(first.pid, SIGKILL) == 0, "terminate only the verified synthetic helper")
        try require(first.connection.interrupted.wait(timeout: .now() + 10) == .success, "helper interruption")
        await broker.connectionEnded(first.receipt.connectionID)
        try await requireStale(first.receipt, on: broker)

        let second = try await provision(broker, peer: peer)
        try require(first.pid != second.pid, "independent helper process after failure")
        try require(first.receipt.connectionID != second.receipt.connectionID, "fresh verified connection identity")
        try require(first.receipt.accountGeneration == second.receipt.accountGeneration, "account retained on reconnect")
        try second.connection.requireSession(second.receipt, eligible: true)
        await broker.connectionEnded(second.receipt.connectionID)
        print("PASS helper recovery old-pid=\(first.pid) new-pid=\(second.pid)")
    }

    private func checkLifecycle(
        _ broker: XPCSessionBroker, credentials: AppGitHubCredentials, peer: XPCPeerIdentity
    ) async throws {
        let initial = try await provision(broker, peer: peer)
        let cancelled = try await broker.beginAuthorization()
        await broker.cancelAuthorization(cancelled)
        do {
            try await broker.commitAuthorization(fixture(username: Self.replacementUser), using: cancelled)
            throw Failure("cancelled auth completion changed the account")
        } catch is CancellationError {}
        try initial.connection.requireSession(initial.receipt, eligible: true)
        print("PASS cancelled authorization preserved the saved session and active account")

        let authorization = try await broker.beginAuthorization()
        try await broker.commitAuthorization(fixture(username: Self.replacementUser), using: authorization)
        try await requireStale(initial.receipt, on: broker)
        let replacement = try await provision(broker, peer: peer)
        try replacement.connection.requireSession(initial.receipt, eligible: false)
        try replacement.connection.requireSession(replacement.receipt, eligible: true)
        try require(try credentials.loadSession()?.username == Self.replacementUser, "legacy tuple updated in place")
        print("PASS account replacement rejected the previous generation and updated the legacy item")

        let expiring = try await broker.beginAuthorization()
        let expiry = Date().addingTimeInterval(6)
        try await broker.commitAuthorization(fixture(username: Self.replacementUser, expiry: expiry), using: expiring)
        let expired = try await provision(broker, peer: peer)
        try expired.connection.requireSession(expired.receipt, eligible: true)
        try await Task.sleep(for: .seconds(max(0, expiry.timeIntervalSinceNow) + 0.1))
        try expired.connection.requireSession(expired.receipt, eligible: false)
        do {
            try await broker.checkCurrent(expired.receipt)
            throw Failure("app accepted an expired session receipt")
        } catch XPCSessionControlError.expired {}
        print("PASS access-token expiry cleared service eligibility and fenced the app receipt")

        let lateAuthorization = try await broker.beginAuthorization()
        try await broker.signOut()
        do {
            try await broker.commitAuthorization(fixture(username: Self.replacementUser), using: lateAuthorization)
            throw Failure("in-flight authorization restored the signed-out session")
        } catch is CancellationError {}
        try require(try credentials.loadSession() == nil, "sign-out deletes the original item")
        let attempt = try await broker.beginConnection()
        let signedOut = ProofConnection(peer)
        _ = try verifiedHandshake(signedOut)
        let receipt = try await broker.provision(on: signedOut.channel, for: attempt)
        try require(receipt == nil, "signed-out connection received a session")
        try signedOut.requireSession(expired.receipt, eligible: false)
        await broker.shutdown()
        print("PASS sign-out removed the item and rejected late authorization and prior session generations")
    }

    private func provision(
        _ broker: XPCSessionBroker, peer: XPCPeerIdentity
    ) async throws -> (connection: ProofConnection, receipt: XPCSessionBroker.Receipt, pid: Int32) {
        let attempt = try await broker.beginConnection()
        let connection = ProofConnection(peer)
        let reply = try verifiedHandshake(connection)
        guard let receipt = try await broker.provision(on: connection.channel, for: attempt) else {
            throw Failure("saved session yielded no receipt")
        }
        return (connection, receipt, reply.processID)
    }

    private func checkDeniedPeer(_ mode: String, peer: XPCPeerIdentity) throws {
        let connection = ProofConnection(peer)
        let expected = mode == "reject-service" ? [NSXPCConnectionCodeSigningRequirementFailure]
            : [NSXPCConnectionInterrupted, NSXPCConnectionInvalid]
        do {
            _ = try verifiedHandshake(connection)
        } catch let error as NSError where error.domain == NSCocoaErrorDomain && expected.contains(error.code) {
            print("PASS \(mode) client-pid=\(getpid()) error=\(error.domain)/\(error.code) reached-private-control=false")
            return
        }
        throw Failure("mismatched signing identity completed readiness")
    }

    private func verifiedHandshake(_ connection: ProofConnection) throws -> TransportProofClient.Reply {
        let reply = try probe.echo(on: connection.xpc, timeout: 45)
        try probe.verify(reply)
        return reply
    }

    private func requireStale(_ receipt: XPCSessionBroker.Receipt, on broker: XPCSessionBroker) async throws {
        do {
            try await broker.checkCurrent(receipt)
            throw Failure("old receipt survived retirement")
        } catch is CancellationError {}
    }

    private func fixture(username: String, expiry: Date? = nil) -> GitHubSession {
        GitHubSession(accessToken: UUID().uuidString, tokenType: "Bearer", accessTokenExpirationDate: expiry, username: username)
    }

    private func isVirtualMac() -> Bool {
        var buffer = [CChar](repeating: 0, count: 128)
        var count = buffer.count
        guard sysctlbyname("hw.model", &buffer, &count, nil, 0) == 0 else { return false }
        return String(decoding: buffer.prefix { $0 != 0 }.map(UInt8.init(bitPattern:)), as: UTF8.self)
            .hasPrefix("VirtualMac")
    }

    private func require(_ condition: @autoclosure () throws -> Bool, _ check: String) throws {
        guard try condition() else { throw Failure(check) }
    }

    private struct Failure: Error {
        let check: String
        init(_ check: String) { self.check = check }
    }

    private final class ProofConnection {
        let xpc: NSXPCConnection
        let interrupted = DispatchSemaphore(value: 0)
        let id = UUID()
        private let current = OSAllocatedUnfairLock(initialState: true)

        init(_ peer: XPCPeerIdentity) {
            let xpc = NSXPCConnection(serviceName: peer.identifier)
            xpc.setCodeSigningRequirement(peer.requirement)
            xpc.remoteObjectInterface = NSXPCInterface(with: XPCSessionProof.self)
            let disconnected: @Sendable () -> Void = { [current, interrupted] in
                current.withLock { $0 = false }
                interrupted.signal()
            }
            xpc.interruptionHandler = disconnected
            xpc.invalidationHandler = disconnected
            xpc.resume()
            self.xpc = xpc
        }

        deinit { xpc.invalidate() }

        var channel: XPCVerifiedSessionConnection {
            XPCVerifiedSessionConnection(id: id, verifiedConnection: xpc) { [current] in
                current.withLock { $0 }
            }
        }

        func requireSession(_ receipt: XPCSessionBroker.Receipt, eligible: Bool) throws {
            let done = DispatchSemaphore(value: 0)
            let observed = OSAllocatedUnfairLock<Bool?>(initialState: nil)
            guard let proxy = xpc.remoteObjectProxyWithErrorHandler({ _ in done.signal() }) as? XPCSessionProof else {
                throw Failure("could not create signed session probe")
            }
            proxy.checkSession(receipt.accountGeneration.uuidString) { active in
                observed.withLock { $0 = active }
                done.signal()
            }
            guard done.wait(timeout: .now() + 10) == .success, observed.withLock({ $0 }) == eligible else {
                throw Failure("unexpected signed service session eligibility")
            }
        }
    }
}
#endif
