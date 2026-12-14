import Foundation
import GitHubCore
import os
import XCTest
@testable import GHOrchestrator

struct BackendXPCViewerFixture {
    let adapter: BackendXPCViewerAdapter
    let requests: ViewerFixtureRequests
    let client: BackendXPCClient
    let state: BackendXPCState
    let listener: BackendXPCFixtureListener
    let dropNextReply: OSAllocatedUnfairLock<Bool>
    let replySizes: OSAllocatedUnfairLock<[Int]>

    static func signed(
        transport: any GitHubHTTPTransport,
        url: String = "https://github.com/orbit/nova/pull/42",
        account: UUID = UUID()
    ) async throws -> Self {
        let address = try XCTUnwrap(PullRequestAddress(url: XCTUnwrap(URL(string: url)), host: "github.com"))
        let api = try XCTUnwrap(URL(string: "https://api.example.test"))
        let gitHub = GitHubClient(
            transport: transport, credentialSource: PRViewerFixtureCredentials(),
            apiBaseURL: api, graphQLURL: api.appendingPathComponent("graphql"), now: { .now }
        )
        let runtime = ViewerFixtureRuntime()
        let state = BackendXPCState(runtime: runtime)
        await runtime.bind(BackendXPCViewerService(backend: PullRequestBackend(client: gitHub), incarnation: state.incarnation))
        let generation = await state.replaceAccountGeneration(account: account, signedIn: true)
        let identifier = try XCTUnwrap(Bundle.main.bundleIdentifier)
        let team = try XCTUnwrap(Bundle.main.object(forInfoDictionaryKey: "XPCSigningTeamIdentifier") as? String)
        guard identifier.wholeMatch(of: /[A-Za-z0-9.-]+/) != nil,
              team.wholeMatch(of: /[A-Z0-9]{10}/) != nil else { throw BackendXPCFailure.unavailable }
        let requirement = "anchor apple generic and identifier \"\(identifier)\" and certificate leaf[subject.OU] = \"\(team)\""
        let listener = BackendXPCFixtureListener(state: state, requirement: requirement)
        let dropNextReply = OSAllocatedUnfairLock(initialState: false)
        let replySizes = OSAllocatedUnfairLock(initialState: [Int]())
        let client = BackendXPCClient { _, onLoss in
            ViewerFixtureChannel(
                channel: BackendXPCMachConnection(
                    connection: NSXPCConnection(listenerEndpoint: listener.endpoint), requirement: requirement, onLoss: onLoss
                ),
                dropNextReply: dropNextReply, replySizes: replySizes
            )
        }
        let requests = ViewerFixtureRequests(client: client, state: state, account: generation.account)
        return Self(
            adapter: BackendXPCViewerAdapter(address: address, requests: requests, actions: nil),
            requests: requests, client: client, state: state, listener: listener, dropNextReply: dropNextReply,
            replySizes: replySizes
        )
    }

    func dropReply() {
        dropNextReply.withLock { $0 = true }
    }
}

actor ViewerFixtureRequests: XPCBackendRequesting {
    private let client: BackendXPCClient
    private let state: BackendXPCState
    private let account: UUID
    private(set) var patchOffsets: [Int] = []
    private(set) var lastWriteFailure: BackendXPCFailure?

    init(client: BackendXPCClient, state: BackendXPCState, account: UUID) {
        self.client = client
        self.state = state
        self.account = account
    }

    func read(_ operation: BackendXPCRead) async throws -> BackendXPCReadResult {
        let generation = try await currentGeneration()
        if case .viewer(let request) = operation, case .patchPage(_, let offset) = request.operation {
            patchOffsets.append(offset)
        }
        guard case .read(let result, _) = try await client.send(.read(operation, generation: generation)) else {
            throw BackendXPCFailure.invalidMessage
        }
        return result
    }

    func write(_ operation: BackendXPCWrite, id: UUID) async throws -> BackendXPCWriteResult {
        let generation = try await currentGeneration()
        do {
            guard case .written(let result, _) = try await client.send(.write(operation, generation: generation), id: id) else {
                throw BackendXPCFailure.uncertain(command: id)
            }
            return result
        } catch let failure as BackendXPCFailure {
            lastWriteFailure = failure
            throw failure
        }
    }

    private func currentGeneration() async throws -> BackendXPCGeneration {
        let current = await state.generation
        guard current.account == account else { throw BackendXPCFailure.staleGeneration }
        return current
    }
}

private actor ViewerFixtureRuntime: BackendXPCFeatureRuntime {
    private var viewer: BackendXPCViewerService?

    func bind(_ viewer: BackendXPCViewerService) { self.viewer = viewer }

    func read(_ operation: BackendXPCRead, generation: BackendXPCGeneration) async throws -> BackendXPCReadResult {
        guard let viewer, case .viewer(let request) = operation else { throw BackendXPCFailure.unavailable }
        return .viewer(try await viewer.read(request, generation: generation))
    }

    func write(_ operation: BackendXPCWrite, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult {
        throw BackendXPCFailure.unavailable
    }

    func write(_ operation: BackendXPCWrite, id: UUID, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult {
        guard let viewer, case .viewer(let request) = operation else { throw BackendXPCFailure.unavailable }
        return .viewer(try await viewer.write(request, id: id, generation: generation))
    }

    func refresh(_ category: BackendXPCDashboardCategory, generation: BackendXPCGeneration) async throws -> BackendXPCDashboardSnapshot {
        throw BackendXPCFailure.unavailable
    }
}

private struct ViewerFixtureChannel: BackendXPCChannel {
    let channel: BackendXPCMachConnection
    let dropNextReply: OSAllocatedUnfairLock<Bool>
    let replySizes: OSAllocatedUnfairLock<[Int]>

    func hello(_ bytes: Data) async throws -> Data {
        try await channel.hello(bytes)
    }

    func exchange(_ bytes: Data) async throws -> Data {
        let reply = try await channel.exchange(bytes)
        replySizes.withLock { $0.append(reply.count) }
        let dropped = dropNextReply.withLock {
            let drop = $0
            $0 = false
            return drop
        }
        if dropped {
            invalidate()
            throw BackendXPCFailure.disconnected
        }
        return reply
    }

    func invalidate() { channel.invalidate() }
}
