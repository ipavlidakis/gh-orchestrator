import Foundation

@objc(GHOrchestratorXPCTransportProbe)
protocol XPCTransportProbe {
    func echo(_ nonce: String, reply: @escaping (String, Int32, String) -> Void)
}
