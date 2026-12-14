import Foundation

/// A physical connection whose peer is subject to #46's signing requirement. An injected test
/// channel must provide the same one-connection lifetime and deliver loss via the factory callback.
protocol BackendXPCChannel: Sendable {
    func hello(_ bytes: Data) async throws -> Data
    func exchange(_ bytes: Data) async throws -> Data
    func invalidate()
}
