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

    static func signed(historyLimit: Int = 64) async throws -> Self {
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
            BackendXPCMachConnection(connection: NSXPCConnection(listenerEndpoint: listener.endpoint), requirement: requirement, onLoss: onLoss)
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
        let client = BackendXPCClient(versions: versions) { _, onLoss in link.connect(onLoss: onLoss) }
        return Self(http: http, runtime: runtime, state: state, client: client, listener: nil, link: link)
    }
}

/// The host is the signed app. The anonymous fixture listener dies with its test host.
final class BackendXPCFixtureListener: NSObject, NSXPCListenerDelegate, @unchecked Sendable {
    private let listener = NSXPCListener.anonymous()
    private let state: BackendXPCState
    private let requirement: String
    var endpoint: NSXPCListenerEndpoint { listener.endpoint }

    init(state: BackendXPCState, requirement: String) {
        self.state = state
        self.requirement = requirement
        super.init()
        listener.delegate = self
        listener.resume()
    }

    func listener(_ listener: NSXPCListener, shouldAcceptNewConnection connection: NSXPCConnection) -> Bool {
        BackendXPCExport(session: BackendXPCServiceConnection(state: state)).install(on: connection, requirement: requirement)
        return true
    }

    func invalidate() { listener.invalidate() }
}

/// Deterministically loses replies or swaps the listener between sends. The service and wire codec
/// are the same as the signed fixture, and the fixture never inspects decrypted mutations.
final class BackendXPCLoopback: Sendable {
    private struct State {
        var state: BackendXPCState
        var replacement: BackendXPCServiceConnection?
        var dropReply = false
        var featureCount = 0
    }

    private struct Channel: BackendXPCChannel {
        let link: BackendXPCLoopback
        let service: BackendXPCServiceConnection
        let onLoss: @Sendable () -> Void

        func hello(_ bytes: Data) async throws -> Data {
            guard let reply = await service.hello(bytes) else { throw BackendXPCFailure.disconnected }
            return reply
        }

        func exchange(_ bytes: Data) async throws -> Data {
            let replacement = link.recordFeature()
            let reply = await (replacement ?? service).exchange(bytes)
            if link.shouldDropReply() {
                await service.close()
                onLoss()
                throw BackendXPCFailure.disconnected
            }
            guard let reply else { throw BackendXPCFailure.disconnected }
            return reply
        }

        func invalidate() { Task { await service.close() } }
    }

    private let lock: OSAllocatedUnfairLock<State>
    var featureCount: Int { lock.withLock { $0.featureCount } }

    init(state: BackendXPCState) { lock = OSAllocatedUnfairLock(initialState: State(state: state)) }

    func connect(onLoss: @escaping @Sendable () -> Void) -> any BackendXPCChannel {
        Channel(link: self, service: BackendXPCServiceConnection(state: lock.withLock { $0.state }), onLoss: onLoss)
    }

    func dropNextReply() { lock.withLock { $0.dropReply = true } }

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

    private func shouldDropReply() -> Bool {
        lock.withLock {
            let drop = $0.dropReply
            $0.dropReply = false
            return drop
        }
    }
}
