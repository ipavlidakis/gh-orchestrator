import GitHubCoreModels
import Foundation
import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import GitHubCore
import os
import Synchronization
import Testing
@testable import GHOrchestrator

struct XPCSessionControlTests {
    @Test func sealedRustGitHubCredentialRequiresMatchingHandshakeAndNoFixtureEndpoint() throws {
        let account = UUID()
        let ordinary = fixtureMaterial()
        var gitHub = ordinary
        gitHub.usesRustGitHub = true
        var loopback = XPCSessionMaterial(accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", expiresAt: nil)
        loopback.rustFixtureEndpoint = URL(string: "http://127.0.0.1:23456")

        for transport in [XPCSessionMaterial.Transport.swift, .rustLoopback, .rustGitHub] {
            for material in [ordinary, loopback, gitHub] {
                let session = XPCServiceSession()
                session.authorizeHandshake(transport: transport)
                let offer = try #require(session.prepare())
                let installation = try material.seal(for: offer, generation: account)
                #expect(session.install(installation) == (transport == material.transport))
                if transport == material.transport {
                    #expect(try session.material(for: account).transport == transport)
                }
            }
        }

        let session = XPCServiceSession()
        session.authorizeHandshake(transport: .rustGitHub)
        let offer = try #require(session.prepare())
        loopback.usesRustGitHub = true
        let installation = try loopback.seal(for: offer, generation: account)
        #expect(!session.install(installation))
    }

#if RUST_BACKEND_BRIDGE_TESTS
    @Test func accountCheckRouteCannotChangeAfterHandshake() throws {
        let session = XPCServiceSession()
        session.authorizeHandshake(accountCheck: .gitHub)
        #expect(session.prepare() == nil)
        try session.requireAccountCheck(.gitHub)
        #expect(throws: CancellationError.self) { try session.requireAccountCheck(.loopback) }
        session.authorizeHandshake(accountCheck: .loopback)
        #expect(throws: CancellationError.self) { try session.requireAccountCheck(.loopback) }
        session.invalidate()
        #expect(throws: CancellationError.self) { try session.requireAccountCheck(.gitHub) }
    }

    @Test func rustGitHubRoutesConstrainAuthorityMethodsAndCredentials() throws {
        let target = "/repos/Example/Project/actions/runs/99/attempts/2/jobs?page=2&per_page=30"
        let url = try #require(RustBackendHTTPRoute.gitHubReadTarget(target, post: false))
        #expect(url.absoluteString == "https://api.github.com" + target)
        let request = RustBackendHTTPRoute.request(to: url)
        #expect(request.value(forHTTPHeaderField: "X-GitHub-Api-Version") == "2022-11-28")
        #expect(request.value(forHTTPHeaderField: "Accept") == "application/vnd.github+json")
        #expect(request.value(forHTTPHeaderField: "Authorization") == nil)
        #expect(!request.httpShouldHandleCookies)
        #expect(RustBackendHTTPRoute.gitHubReadTarget("/graphql", post: true)?.path == "/graphql")
        #expect(RustBackendHTTPRoute.gitHubReadTarget("/graphql", post: false) == nil)
        #expect(RustBackendHTTPRoute.gitHubReadTarget(target, post: true) == nil)
        for invalid in ["https://elsewhere.test/user", "//elsewhere.test/user", "/repos/%2E%2e/user", "/user/#x", "/repos/\\x", "/repos/%xx"] {
            #expect(RustBackendHTTPRoute.gitHubReadTarget(invalid, post: false) == nil)
        }
        let rerun = "/repos/Example/Project/actions/jobs/50/rerun"
        #expect(RustBackendHTTPRoute.gitHubActionsTarget(rerun, resource: "jobs", suffix: "rerun")?.path == rerun)
        #expect(RustBackendHTTPRoute.gitHubActionsTarget(rerun + "?retry=1", resource: "jobs", suffix: "rerun") == nil)
        #expect(RustBackendHTTPRoute.gitHubActionsTarget(rerun, resource: "runs", suffix: "rerun") == nil)

        var material = fixtureMaterial()
        #expect(throws: BackendXPCFailure.self) { try RustBackendHTTPRoute.gitHub.authorization(material) }
        material.usesRustGitHub = true
        #expect(try RustBackendHTTPRoute.gitHub.authorization(material) == "Bearer \(material.accessToken)")
        #expect(throws: BackendXPCFailure.self) { try RustBackendHTTPRoute.loopback(23456).authorization(material) }
    }
#endif

    @Test func dashboardEngineDefaultsToSwiftAndRejectsUnsupportedSealedOptIn() throws {
        let key = "GH_ORCHESTRATOR_DASHBOARD_ENGINE"
        #expect(BackendXPCDashboardEngine.forLaunch(environment: [:]) == .swift)
        #expect(BackendXPCDashboardEngine.forLaunch(environment: [key: "invalid"]) == .swift)
        #expect(BackendXPCDashboardEngine.forLaunch(environment: [key: "swift"]) == .swift)

        let service = XPCServiceSession()
        service.authorizeHandshake()
        let offer = try #require(service.prepare())
        let account = UUID()
        var material = fixtureMaterial()
        material.dashboardEngine = .rust
        let installation = try material.seal(for: offer, generation: account)
#if RUST_DASHBOARD_FIXTURE
        #expect(BackendXPCDashboardEngine.forLaunch(environment: [key: "rust"]) == .rust)
        #expect(service.install(installation))
        #expect(try service.material(for: account).dashboardEngine == .rust)
#else
        #expect(BackendXPCDashboardEngine.forLaunch(environment: [key: "rust"]) == .swift)
        #expect(!service.install(installation))
#endif
    }

#if RUST_DASHBOARD_FIXTURE
    @Test func dashboardEngineSurvivesFreshSessionOffersAndAccountReplacement() async throws {
        let store = AppGitHubFixtureCredentialStore(session: legacyFixture())
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store), dashboardEngine: .rust)
        let first = XPCServiceSession()
        let initial = try await broker.beginConnection()
        _ = try #require(await broker.provision(on: channel(for: first), for: initial))
        #expect(try first.material(for: initial.accountGeneration).dashboardEngine == .rust)

        let reconnected = XPCServiceSession()
        let reconnect = try await broker.beginConnection()
        _ = try #require(await broker.provision(on: channel(for: reconnected), for: reconnect))
        #expect(reconnect.accountGeneration == initial.accountGeneration)
        #expect(try reconnected.material(for: reconnect.accountGeneration).dashboardEngine == .rust)

        let replacement = GitHubCoreModels.GitHubSession(
            accessToken: UUID().uuidString, tokenType: "Bearer", username: "replacement"
        )
        let authorization = try await broker.beginAuthorization()
        try await broker.commitAuthorization(replacement, using: authorization)
        #expect(throws: CancellationError.self) { try reconnected.material(for: reconnect.accountGeneration) }
        let next = XPCServiceSession()
        let switched = try await broker.beginConnection()
        _ = try #require(await broker.provision(on: channel(for: next), for: switched))
        #expect(switched.accountGeneration != initial.accountGeneration)
        let current = try next.material(for: switched.accountGeneration)
        #expect(current.dashboardEngine == .rust)
        #expect(current.accessToken == replacement.accessToken)

        try await broker.signOut()
        #expect(throws: CancellationError.self) { try next.material(for: switched.accountGeneration) }
        let signedOut = try await broker.beginConnection()
        #expect(try await broker.provision(on: channel(for: XPCServiceSession()), for: signedOut) == nil)
    }
#endif

    @Test(.timeLimit(.minutes(1)), arguments: WithheldSessionReply.allCases)
    func connectedPeerThatWithholdsReplyRetiresOnlyItsAttempt(_ withheld: WithheldSessionReply) async throws {
        let store = AppGitHubFixtureCredentialStore(session: legacyFixture())
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let peer = WithholdingSessionPeer(withheld: withheld)
        let listener = NSXPCListener.anonymous()
        listener.delegate = peer
        listener.resume()
        defer { listener.invalidate() }

        let connection = NSXPCConnection(listenerEndpoint: listener.endpoint)
        connection.remoteObjectInterface = NSXPCInterface(with: XPCPrivateSessionControl.self)
        connection.resume()
        defer { connection.invalidate() }

        let attempt = try await broker.beginConnection()
        let pinned = XPCVerifiedSessionConnection(
            id: UUID(), verifiedConnection: connection, timeout: .seconds(1), isCurrent: { true }
        )
        await #expect(throws: XPCSessionControlError.timedOut) {
            try await broker.provision(on: pinned, for: attempt)
        }
        var closed = peer.closed.stream.makeAsyncIterator()
        try #require(await closed.next() != nil)
        #expect(peer.installAccepted.withLock { $0 } == (withheld == .install))
        #expect(throws: CancellationError.self) {
            try peer.session.checkCurrent(generation: attempt.accountGeneration)
        }
        await #expect(throws: CancellationError.self) {
            try await broker.provision(on: pinned, for: attempt)
        }

        let replacement = channel(for: XPCServiceSession())
        let freshAttempt = try await broker.beginConnection()
        let receipt = try #require(await broker.provision(on: replacement, for: freshAttempt))
        try #require(peer.releaseReply())
        await broker.connectionEnded(pinned.id)
        try await broker.checkCurrent(receipt)
        #expect(receipt.connectionID == replacement.id)
        #expect(receipt.accountGeneration == attempt.accountGeneration)
        #expect(try store.loadSession()?.username == "legacy-fixture")
    }

    @Test func oneInstallationFollowsHandshakeAndIsBoundToItsRecipientAndAccount() async throws {
        let first = XPCServiceSession()
        let other = XPCServiceSession()
        #expect(first.prepare() == nil)
        first.authorizeHandshake()
        other.authorizeHandshake()
        let offer = try #require(first.prepare())
        let otherOffer = try #require(other.prepare())
        let account = UUID()
        let material = fixtureMaterial()
        let install = try material.seal(for: offer, generation: account)
        let redirected = XPCSessionMaterial.Installation(
            offer: otherOffer.id, generation: account,
            encapsulatedKey: install.encapsulatedKey, ciphertext: install.ciphertext
        )
        #expect(!other.install(redirected))
        #expect(first.install(install))
        #expect(!first.install(install))
        first.authorizeHandshake()
        #expect(first.prepare() == nil)
        await #expect(throws: CancellationError.self) {
            try await first.withSession(generation: UUID()) { _ in }
        }
        let eligible = try await first.withSession(generation: account) { current in
            current.accessToken == material.accessToken && current.tokenType == material.tokenType
        }
        #expect(eligible)
    }

    @Test func changingGenerationOnTheWireConsumesTheOfferAndRejectsItsCiphertext() throws {
        let service = XPCServiceSession()
        service.authorizeHandshake()
        let offer = try #require(service.prepare())
        let original = try fixtureMaterial().seal(for: offer, generation: UUID())
        let replaced = XPCSessionMaterial.Installation(
            offer: original.offer, generation: UUID(), encapsulatedKey: original.encapsulatedKey,
            ciphertext: original.ciphertext
        )
        #expect(!service.install(replaced))
        #expect(!service.install(original))
    }

    @Test func disconnectCancelsWorkAndSuppressesNonCooperativeCompletion() async throws {
        let service = XPCServiceSession()
        service.authorizeHandshake()
        let offer = try #require(service.prepare())
        let generation = UUID()
        #expect(try service.install(fixtureMaterial().seal(for: offer, generation: generation)))
        let started = AsyncStream<Void>.makeStream()
        let cancelled = AsyncStream<Void>.makeStream()
        let release = AsyncStream<Void>.makeStream()
        let work = Task {
            try await service.withSession(generation: generation) { _ in
                await withTaskCancellationHandler {
                    // This independent task can still complete after its parent is cancelled.
                    await Task.detached {
                        started.continuation.yield(())
                        for await _ in release.stream { break }
                    }.value
                } onCancel: {
                    cancelled.continuation.yield(())
                }
                return true
            }
        }
        var start = started.stream.makeAsyncIterator()
        await start.next()
        service.invalidate()
        var cancellation = cancelled.stream.makeAsyncIterator()
        await cancellation.next()
        release.continuation.finish()
        await #expect(throws: CancellationError.self) { try await work.value }
        #expect(service.prepare() == nil)
        #expect(throws: CancellationError.self) { try service.checkCurrent(generation: generation) }
    }

    @Test func expiredSessionCannotBeInstalledOrUsed() throws {
        let start = Date()
        let clock = Mutex(start)
        let service = XPCServiceSession(now: { clock.withLock { $0 } })
        let expired = XPCServiceSession(now: { start.addingTimeInterval(60) })
        let material = fixtureMaterial(expiresAt: start.addingTimeInterval(30))
        let generation = UUID()
        for endpoint in [service, expired] { endpoint.authorizeHandshake() }
        let offer = try #require(service.prepare())
        let expiredOffer = try #require(expired.prepare())
        #expect(try service.install(material.seal(for: offer, generation: generation)))
        #expect(try !expired.install(material.seal(for: expiredOffer, generation: generation)))
        clock.withLock { $0 = start.addingTimeInterval(31) }
        #expect(throws: XPCSessionControlError.expired) { try service.checkCurrent(generation: generation) }
        #expect(throws: CancellationError.self) { try service.checkCurrent(generation: generation) }
    }

    @Test func signOutWhileWaitingForOfferFencesLateInstallation() async throws {
        let store = AppGitHubFixtureCredentialStore(session: legacyFixture())
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let attempt = try await broker.beginConnection()
        let started = AsyncStream<Void>.makeStream()
        let release = AsyncStream<Void>.makeStream()
        let service = XPCServiceSession()
        service.authorizeHandshake()
        let offer = try #require(service.prepare())
        let sent = Mutex(false)
        let channel = XPCVerifiedSessionConnection(
            id: UUID(), prepare: {
                started.continuation.yield(())
                for await _ in release.stream { break }
                return offer
            }, install: { _ in
                sent.withLock { $0 = true }
            }, invalidate: { service.invalidate() }, isCurrent: { true }
        )
        let pending = Task { try await broker.provision(on: channel, for: attempt) }
        var start = started.stream.makeAsyncIterator()
        await start.next()
        try await broker.signOut()
        release.continuation.finish()
        await #expect(throws: CancellationError.self) { try await pending.value }
        #expect(!sent.withLock { $0 })
        #expect(try store.loadSession() == nil)
    }

    @Test func delayedInstallationReplyCannotReplaceAReconnectedReceipt() async throws {
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(
            store: AppGitHubFixtureCredentialStore(session: legacyFixture())
        ))
        let oldAttempt = try await broker.beginConnection()
        let retired = XPCServiceSession()
        let ordinary = channel(for: retired)
        let installed = AsyncStream<Void>.makeStream()
        let release = AsyncStream<Void>.makeStream()
        let delayed = XPCVerifiedSessionConnection(
            id: ordinary.id, prepare: ordinary.prepare, install: {
                try await ordinary.install($0)
                installed.continuation.yield(())
                for await _ in release.stream { break }
            }, invalidate: ordinary.invalidate, isCurrent: ordinary.isCurrent
        )
        let pending = Task { try await broker.provision(on: delayed, for: oldAttempt) }
        var wait = installed.stream.makeAsyncIterator()
        await wait.next()

        let newAttempt = try await broker.beginConnection()
        #expect(throws: CancellationError.self) {
            try retired.checkCurrent(generation: oldAttempt.accountGeneration)
        }
        let replacement = channel(for: XPCServiceSession())
        let current = try #require(await broker.provision(on: replacement, for: newAttempt))
        release.continuation.finish()
        await #expect(throws: CancellationError.self) { try await pending.value }
        try await broker.checkCurrent(current)
    }

    @Test func legacySessionWithoutResolvedAccountStaysSignedOut() async throws {
        let anonymous = GitHubSession(accessToken: UUID().uuidString, tokenType: "Bearer", username: " ")
        let store = AppGitHubFixtureCredentialStore(session: anonymous)
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let service = XPCServiceSession()
        let verified = channel(for: service)
        let attempt = try await broker.beginConnection()
        #expect(try await broker.provision(on: verified, for: attempt) == nil)
        // The key offer is still available because the broker sent no private message.
        #expect(service.prepare() != nil)
        #expect(try store.loadSession() == anonymous)
        await broker.shutdown()
    }

    @Test func deniedKeychainDeletionRetiresTheSessionAndBlocksReprovisioning() async throws {
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(
            store: ReadOnlyCredentialStore(saved: legacyFixture())
        ))
        let service = XPCServiceSession()
        let verified = channel(for: service)
        let attempt = try await broker.beginConnection()
        let receipt = try #require(await broker.provision(on: verified, for: attempt))

        await #expect(throws: ReadOnlyCredentialStore.Denied.self) { try await broker.signOut() }
        await #expect(throws: CancellationError.self) { try await broker.checkCurrent(receipt) }
        #expect(throws: CancellationError.self) { try service.checkCurrent(generation: receipt.accountGeneration) }
        await #expect(throws: XPCSessionControlError.unavailable) { try await broker.beginConnection() }
    }

    @Test func cancelledAuthorizationAndLateHandshakeCannotResurrectAnAccount() async throws {
        let store = AppGitHubFixtureCredentialStore(session: legacyFixture())
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let authorization = try await broker.beginAuthorization()
        await broker.cancelAuthorization(authorization)
        let candidate = GitHubCoreModels.GitHubSession(accessToken: UUID().uuidString, tokenType: "Bearer", username: "next-fixture")
        await #expect(throws: CancellationError.self) {
            try await broker.commitAuthorization(candidate, using: authorization)
        }

        let oldAttempt = try await broker.beginConnection()
        let newAuthorization = try await broker.beginAuthorization()
        try await broker.commitAuthorization(candidate, using: newAuthorization)
        let service = XPCServiceSession()
        let oldChannel = channel(for: service)
        await #expect(throws: CancellationError.self) {
            try await broker.provision(on: oldChannel, for: oldAttempt)
        }
        #expect(service.prepare() == nil)

        let active = XPCServiceSession()
        let activeChannel = channel(for: active)
        let attempt = try await broker.beginConnection()
        let receipt = try #require(await broker.provision(on: activeChannel, for: attempt))
        await broker.connectionEnded(oldChannel.id)
        try await broker.checkCurrent(receipt)
        let renewedAuthorization = try await broker.beginAuthorization()
        await #expect(throws: CancellationError.self) { try await broker.checkCurrent(receipt) }
        await #expect(throws: XPCSessionControlError.unavailable) { try await broker.beginConnection() }
        await broker.shutdown()
        await #expect(throws: CancellationError.self) { try await broker.checkCurrent(receipt) }
        await #expect(throws: CancellationError.self) {
            try await broker.commitAuthorization(candidate, using: renewedAuthorization)
        }
        #expect(try store.loadSession()?.username == candidate.username)
    }

    @Test func lostPeerCannotReplaceTheCurrentSession() async throws {
        let saved = legacyFixture()
        let store = AppGitHubFixtureCredentialStore(session: saved)
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let generation = await broker.accountGeneration
        let candidate = GitHubCoreModels.GitHubSession(accessToken: UUID().uuidString, tokenType: "Bearer", username: "candidate")
        let authorization = try await broker.beginAuthorization()
        await #expect(throws: CancellationError.self) {
            try await broker.commitAuthorization(candidate, using: authorization, isCurrent: { false })
        }
        let preserved = try store.loadSession() == saved
        #expect(preserved)
        #expect(await broker.accountGeneration == generation)
    }

    private func channel(for service: XPCServiceSession) -> XPCVerifiedSessionConnection {
        service.authorizeHandshake()
        return XPCVerifiedSessionConnection(
            id: UUID(), prepare: {
                guard let offer = service.prepare() else { throw XPCSessionControlError.rejected }
                return offer
            }, install: {
                guard service.install($0) else { throw XPCSessionControlError.rejected }
            }, invalidate: { service.invalidate() }, isCurrent: { true }
        )
    }

    private func fixtureMaterial(expiresAt: Date? = nil) -> XPCSessionMaterial {
        XPCSessionMaterial(accessToken: UUID().uuidString, tokenType: "Bearer", expiresAt: expiresAt)
    }

    private func legacyFixture() -> GitHubSession {
        GitHubSession(accessToken: UUID().uuidString, tokenType: "Bearer", username: "legacy-fixture")
    }

    private struct ReadOnlyCredentialStore: GitHubCredentialStore {
        struct Denied: Error {}
        let saved: GitHubSession

        func loadSession() throws -> GitHubSession? { saved }
        func saveSession(_ session: GitHubSession) throws { throw Denied() }
        func deleteSession() throws { throw Denied() }
    }
}

private final class ProvisionalPeer: Sendable {
    private let current = Mutex(true)

    func isCurrent() -> Bool { current.withLock { $0 } }
    func invalidate() { current.withLock { $0 = false } }
}

enum WithheldSessionReply: CaseIterable, Sendable {
    case prepare
    case install
}

private final class WithholdingSessionPeer: NSObject, NSXPCListenerDelegate, XPCPrivateSessionControl, Sendable {
    let session = XPCServiceSession()
    let closed = AsyncStream<Void>.makeStream()
    let installAccepted = Mutex(false)
    private let held = OSAllocatedUnfairLock<(() -> Void)?>(uncheckedState: nil)
    private let withheld: WithheldSessionReply

    init(withheld: WithheldSessionReply) {
        self.withheld = withheld
    }

    func listener(_ listener: NSXPCListener, shouldAcceptNewConnection connection: NSXPCConnection) -> Bool {
        // The anonymous listener injects readiness while exercising both real XPC selectors.
        session.authorizeHandshake()
        connection.exportedInterface = NSXPCInterface(with: XPCPrivateSessionControl.self)
        connection.exportedObject = self
        connection.invalidationHandler = { [session, closed] in
            session.invalidate()
            closed.continuation.yield(())
            closed.continuation.finish()
        }
        connection.resume()
        return true
    }

    func prepareSession(reply: @escaping (String?, Data?) -> Void) {
        let offer = session.prepare()
        respond(.prepare) { reply(offer?.id.uuidString, offer?.publicKey) }
    }

    func installSession(
        _ offer: String, accountGeneration: String, encapsulatedKey: Data, ciphertext: Data,
        reply: @escaping (Bool) -> Void
    ) {
        guard let id = UUID(uuidString: offer), let generation = UUID(uuidString: accountGeneration) else {
            return reply(false)
        }
        let accepted = session.install(.init(
            offer: id, generation: generation, encapsulatedKey: encapsulatedKey, ciphertext: ciphertext
        ))
        installAccepted.withLock { $0 = accepted }
        respond(.install) { reply(accepted) }
    }

    func releaseReply() -> Bool {
        let reply = held.withLockUnchecked {
            let reply = $0
            $0 = nil
            return reply
        }
        reply?()
        return reply != nil
    }

    private func respond(_ operation: WithheldSessionReply, reply: @escaping () -> Void) {
        if operation == withheld {
            held.withLockUnchecked { $0 = reply }
        } else {
            reply()
        }
    }
}
