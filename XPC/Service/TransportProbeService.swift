import Foundation
import OSLog

final class TransportProbeService: NSObject, NSXPCListenerDelegate, XPCTransportProbe {
    let peerIdentity: XPCPeerIdentity
    private let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? ""
    private let logger = Logger(subsystem: "com.ipavlidakis.GHOrchestrator.Backend", category: "TransportProof")

    init(peerIdentity: XPCPeerIdentity) {
        self.peerIdentity = peerIdentity
    }

    func listener(_ listener: NSXPCListener, shouldAcceptNewConnection connection: NSXPCConnection) -> Bool {
        connection.setCodeSigningRequirement(peerIdentity.requirement)
        #if XPC_SESSION_PROOF
        let endpoint = SessionProofEndpoint(probe: self)
        let session = endpoint.session
        connection.exportedInterface = NSXPCInterface(with: XPCSessionProof.self)
        connection.exportedObject = endpoint
        connection.interruptionHandler = { session.invalidate() }
        connection.invalidationHandler = { session.invalidate() }
        #else
        connection.exportedInterface = NSXPCInterface(with: XPCTransportProbe.self)
        connection.exportedObject = self
        #endif
        connection.resume()
        return true
    }

    func echo(_ nonce: String, reply: @escaping (String, Int32, String) -> Void) {
        logger.info("Handled synthetic transport probe")
        reply(nonce, ProcessInfo.processInfo.processIdentifier, build)
    }
}
