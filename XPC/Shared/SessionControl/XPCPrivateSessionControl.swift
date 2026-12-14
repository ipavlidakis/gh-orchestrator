import Foundation

/// Compose this interface with the generic interface on the same verified connection.
/// The two selectors have no place in feature request or diagnostic envelopes.
@objc(GHOrchestratorXPCPrivateSessionControl)
protocol XPCPrivateSessionControl {
    func prepareSession(reply: @escaping (String?, Data?) -> Void)
    func installSession(
        _ offer: String, accountGeneration: String, encapsulatedKey: Data, ciphertext: Data,
        reply: @escaping (Bool) -> Void
    )
}
