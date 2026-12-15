#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Synchronization
import Testing
@testable import GHOrchestrator

struct ScopedOAuthFixtureBrokerTests {
    @Test
    func injectedScopedStoreRequiresKnownOutcomeForInstallation() async throws {
        let candidate = GitHubSession(accessToken: "synthetic-candidate", tokenType: "Bearer", username: "candidate")
        for fault in [ScopedOAuthFixtureCredentialStore.Fault.loseAcknowledgement, .unreadableOutcome] {
            let raw = Item()
            let store = ScopedOAuthFixtureCredentialStore(store: raw, fault: fault)
            let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
            let generation = await broker.accountGeneration
            let authorization = try await broker.beginAuthorization()
            if fault == .loseAcknowledgement {
                try await broker.commitProvisionalAuthorization(candidate, using: authorization, isCurrent: { true })
                let ready = try await broker.beginConnection()
                #expect(ready.accountGeneration != generation)
            } else {
                await #expect(throws: XPCSessionControlError.persistenceRecoveryFailed) {
                    try await broker.commitProvisionalAuthorization(candidate, using: authorization, isCurrent: { true })
                }
                await #expect(throws: XPCSessionControlError.unavailable) {
                    _ = try await broker.beginConnection()
                }
            }
            #expect(try store.loadSession()?.accessToken == candidate.accessToken)
            #expect(raw.writes.withLock { $0 } == 1)
            await broker.shutdown()
        }
    }

    @Test
    func lossAtFinalAdmissionLeavesPriorScopedItem() async throws {
        // The adapter and broker share a state object representing physical peer liveness.
        let peer = Peer()
        let item = Item()
        let store = ScopedOAuthFixtureCredentialStore(store: item, fault: .losePeerBeforeAdmission) {
            peer.live.withLock { $0 = false }
        }
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let prior = GitHubSession(accessToken: "synthetic-prior", tokenType: "Bearer", username: "prior")
        let seed = try await broker.beginAuthorization()
        try await broker.commitAuthorization(prior, using: seed)
        let baseline = try FixtureSlot.read(in: item)
        let candidate = GitHubSession(accessToken: "synthetic-other", tokenType: "Bearer", username: "candidate")
        let next = try await broker.beginAuthorization()
        await #expect(throws: CancellationError.self) {
            try await broker.commitProvisionalAuthorization(candidate, using: next, isCurrent: { peer.live.withLock { $0 } })
        }
        #expect(try FixtureSlot.read(in: item) == baseline)
        #expect(item.writes.withLock { $0 } == 0)
        await broker.shutdown()
    }
}

private final class Peer: Sendable {
    let live = Mutex(true)
}

private final class Item: FixturePublicationStore {
    private let data = Mutex<Data?>(nil)
    let writes = Mutex(0)

    func readData(service: String, account: String) throws -> Data? {
        data.withLock { $0 }
    }

    func writeData(_ data: Data, service: String, account: String) throws {
        self.data.withLock { $0 = data }
    }

    func deleteData(service: String, account: String) throws {
        data.withLock { $0 = nil }
    }

    func publish(_ data: Data, replacingExisting: Bool) throws {
        try self.data.withLock {
            guard replacingExisting == ($0 != nil) else { throw PublicationFailure.changedBaseline }
            $0 = data
        }
        writes.withLock { $0 += 1 }
    }
}
#endif
