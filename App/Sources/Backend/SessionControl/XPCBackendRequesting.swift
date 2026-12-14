import Foundation

/// Requests from one frontend consumer. A viewer binds this facade to its original account.
protocol XPCBackendRequesting: Sendable {
    func read(_ operation: BackendXPCRead) async throws -> BackendXPCReadResult
    func write(_ operation: BackendXPCWrite, id: UUID) async throws -> BackendXPCWriteResult
}

extension XPCBackendRequesting {
    func write(_ operation: BackendXPCWrite) async throws -> BackendXPCWriteResult {
        try await write(operation, id: UUID())
    }
}
