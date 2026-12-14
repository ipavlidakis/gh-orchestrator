import Foundation

final class BackendXPCListener: NSObject, NSXPCListenerDelegate {
    private let peerIdentity: XPCPeerIdentity
    private let state = BackendXPCState(runtime: BackendXPCServiceRuntime(), requiresSessionInstallation: true)

    init(peerIdentity: XPCPeerIdentity) {
        self.peerIdentity = peerIdentity
    }

    func listener(_ listener: NSXPCListener, shouldAcceptNewConnection connection: NSXPCConnection) -> Bool {
        BackendXPCEndpoint(state: state).install(on: connection, requirement: peerIdentity.requirement)
        return true
    }
}
