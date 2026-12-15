import Foundation
import os
@testable import GHOrchestrator

struct Fixture {
    let http: BackendXPCHTTPFixture
    let runtime: BackendXPCGitHubFixture
    let state: BackendXPCState
    let client: BackendXPCClient
    let listener: BackendXPCFixtureListener?
    let link: BackendXPCLoopback?

    static func signed(historyLimit: Int = 64, dropNextReply: OSAllocatedUnfairLock<Bool>? = nil) async throws -> Self {
        let http = try BackendXPCHTTPFixture()
        let runtime = BackendXPCGitHubFixture(transport: http)
        let state = BackendXPCState(runtime: runtime, historyLimit: historyLimit)
        await runtime.bind(state)
        await state.replaceAccountGeneration(signedIn: true)
        guard let identifier = Bundle.main.bundleIdentifier,
              let team = Bundle.main.object(forInfoDictionaryKey: "XPCSigningTeamIdentifier") as? String,
              identifier.wholeMatch(of: /[A-Za-z0-9.-]+/) != nil,
              team.wholeMatch(of: /[A-Z0-9]{10}/) != nil else { throw BackendXPCFailure.unavailable }
        let requirement = "anchor apple generic and identifier \"\(identifier)\" and certificate leaf[subject.OU] = \"\(team)\""
        let listener = BackendXPCFixtureListener(state: state, requirement: requirement)
        let client = BackendXPCClient { _, onLoss in
            let channel = BackendXPCMachConnection(
                connection: NSXPCConnection(listenerEndpoint: listener.endpoint), requirement: requirement, onLoss: onLoss
            )
            if let dropNextReply { return ReplyDroppingChannel(channel: channel, dropNextReply: dropNextReply) }
            return channel
        }
        return Self(http: http, runtime: runtime, state: state, client: client, listener: listener, link: nil)
    }

    static func loopback(versions: BackendXPCVersionRange = .current) async throws -> Self {
        let http = try BackendXPCHTTPFixture()
        let runtime = BackendXPCGitHubFixture(transport: http)
        let state = BackendXPCState(runtime: runtime)
        await runtime.bind(state)
        await state.replaceAccountGeneration(signedIn: true)
        let link = BackendXPCLoopback(state: state)
        let client = BackendXPCClient(versions: versions) { _, _ in link.connect() }
        return Self(http: http, runtime: runtime, state: state, client: client, listener: nil, link: link)
    }
}

/// Drops an opaque reply after the signed Mach exchange completes, then closes that connection.
private struct ReplyDroppingChannel: BackendXPCChannel {
    let channel: BackendXPCMachConnection
    let dropNextReply: OSAllocatedUnfairLock<Bool>

    func hello(_ bytes: Data) async throws -> Data {
        try await channel.hello(bytes)
    }

    func exchange(_ bytes: Data) async throws -> Data {
        let reply = try await channel.exchange(bytes)
        let drop = dropNextReply.withLock {
            let requested = $0
            $0 = false
            return requested
        }
        if drop {
            invalidate()
            throw BackendXPCFailure.disconnected
        }
        return reply
    }

    func invalidate() { channel.invalidate() }
}

/// The host is the signed app. The anonymous fixture listener dies with its test host.
final class BackendXPCFixtureListener: NSObject, NSXPCListenerDelegate, @unchecked Sendable {
    private let listener = NSXPCListener.anonymous()
    private let state: BackendXPCState
    private let requirement: String
    private let installsSession: Bool
    private let versions: BackendXPCVersionRange
    private let accept: @Sendable (@escaping @Sendable () -> Void) -> Bool
    var endpoint: NSXPCListenerEndpoint { listener.endpoint }

    init(
        state: BackendXPCState, requirement: String, installsSession: Bool = false,
        versions: BackendXPCVersionRange = .current,
        accept: @escaping @Sendable (@escaping @Sendable () -> Void) -> Bool = { resume in
            resume()
            return true
        }
    ) {
        self.state = state
        self.requirement = requirement
        self.installsSession = installsSession
        self.versions = versions
        self.accept = accept
        super.init()
        listener.delegate = self
        listener.resume()
    }

    func listener(_ listener: NSXPCListener, shouldAcceptNewConnection connection: NSXPCConnection) -> Bool {
        accept { [state, installsSession, versions, requirement] in
            if installsSession {
                BackendXPCEndpoint(state: state, versions: versions).install(on: connection, requirement: requirement)
            } else {
                BackendXPCExport(session: BackendXPCServiceConnection(state: state, versions: versions))
                    .install(on: connection, requirement: requirement)
            }
        }
    }

    func invalidate() { listener.invalidate() }
}

/// Deterministically swaps the listener between sends using the same service and wire codec.
final class BackendXPCLoopback: Sendable {
    private struct State {
        var state: BackendXPCState
        var replacement: BackendXPCServiceConnection?
        var featureCount = 0
    }

    private struct Channel: BackendXPCChannel {
        let link: BackendXPCLoopback
        let service: BackendXPCServiceConnection

        func hello(_ bytes: Data) async throws -> Data {
            guard let reply = await service.hello(bytes) else { throw BackendXPCFailure.disconnected }
            return reply
        }

        func exchange(_ bytes: Data) async throws -> Data {
            let replacement = link.recordFeature()
            let reply = await (replacement ?? service).exchange(bytes)
            guard let reply else { throw BackendXPCFailure.disconnected }
            return reply
        }

        func invalidate() { Task { await service.close() } }
    }

    private let lock: OSAllocatedUnfairLock<State>
    var featureCount: Int { lock.withLock { $0.featureCount } }

    init(state: BackendXPCState) { lock = OSAllocatedUnfairLock(initialState: State(state: state)) }

    func connect() -> any BackendXPCChannel {
        Channel(link: self, service: BackendXPCServiceConnection(state: lock.withLock { $0.state }))
    }

    func replaceService(with state: BackendXPCState) async {
        // The outstanding channel's first post-replacement message reaches a fresh unnegotiated session.
        lock.withLock {
            $0.state = state
            $0.replacement = BackendXPCServiceConnection(state: state)
        }
    }

    private func recordFeature() -> BackendXPCServiceConnection? {
        lock.withLock {
            $0.featureCount += 1
            let replacement = $0.replacement
            $0.replacement = nil
            return replacement
        }
    }
}
