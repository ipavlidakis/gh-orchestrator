import Foundation

final class BackendXPCListener: NSObject, NSXPCListenerDelegate {
    private let peerIdentity: XPCPeerIdentity
    private let state = BackendXPCState(runtime: StatusRuntime(), requiresSessionInstallation: true)

    init(peerIdentity: XPCPeerIdentity) {
        self.peerIdentity = peerIdentity
    }

    func listener(_ listener: NSXPCListener, shouldAcceptNewConnection connection: NSXPCConnection) -> Bool {
        BackendXPCEndpoint(state: state).install(on: connection, requirement: peerIdentity.requirement)
        return true
    }

    /// The listener advertises scoped state until the authenticated feature runtime is wired.
    private struct StatusRuntime: BackendXPCFeatureRuntime {
        func read(_ operation: BackendXPCRead, generation: BackendXPCGeneration) async throws -> BackendXPCReadResult {
            throw BackendXPCFailure.unavailable
        }

        func write(_ operation: BackendXPCWrite, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult {
            throw BackendXPCFailure.unavailable
        }

        func refresh(
            _ category: BackendXPCDashboardCategory, generation: BackendXPCGeneration
        ) async throws -> BackendXPCDashboardSnapshot {
            throw BackendXPCFailure.unavailable
        }
    }
}
