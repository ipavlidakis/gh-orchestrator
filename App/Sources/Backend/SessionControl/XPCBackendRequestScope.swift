import Foundation

/// Binds a viewer on its first authenticated request, independently of helper reconnects.
actor XPCBackendRequestScope: XPCBackendRequesting {
    private let connection: XPCBackendConnection
    private var account: UUID?

    init(connection: XPCBackendConnection) {
        self.connection = connection
    }

    func read(_ operation: BackendXPCRead) async throws -> BackendXPCReadResult {
        try await connection.read(operation, in: context())
    }

    func write(_ operation: BackendXPCWrite, id: UUID) async throws -> BackendXPCWriteResult {
        try await connection.write(operation, id: id, in: context())
    }

    private func context() async throws -> XPCBackendConnection.Context {
        let context = try await connection.requestContext()
        if let account, account != context.generation.account { throw BackendXPCFailure.staleGeneration }
        account = context.generation.account
        return context
    }
}
