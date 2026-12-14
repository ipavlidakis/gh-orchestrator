#if XPC_SESSION_PROOF
import Foundation

@objc(GHOrchestratorXPCSessionProof)
protocol XPCSessionProof: XPCTransportProbe, XPCPrivateSessionControl {
    func checkSession(_ generation: String, reply: @escaping (Bool) -> Void)
}
#endif
