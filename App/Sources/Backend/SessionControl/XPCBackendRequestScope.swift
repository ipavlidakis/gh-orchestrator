import Foundation

/// Binds a viewer on its first authenticated request, independently of helper reconnects.
actor XPCBackendRequestScope: XPCBackendRequesting {
    private let connection: XPCBackendConnection
    private let address: BackendXPCAddress?
    private let viewer = UUID()
    private var account: UUID?
    private var bound: XPCBackendConnection.Context?
    private var binding: (context: XPCBackendConnection.Context, work: Task<Void, Error>)?

    init(connection: XPCBackendConnection, address: BackendXPCAddress? = nil) {
        self.connection = connection
        self.address = address
    }

    deinit {
        binding?.work.cancel()
        let lastBound = bound
        if let address, let context = binding?.context ?? lastBound {
            Task { [connection, viewer] in await connection.closeViewer(address: address, viewer: viewer, in: context) }
        }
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
        if let address, context.peer.capabilities.contains(.rustGitHub), !matches(bound, context) {
            if !matches(binding?.context, context) {
                binding?.work.cancel()
                binding = (context, Task { [connection, viewer] in
                    try await connection.bindViewer(address: address, viewer: viewer, in: context)
                })
            }
            guard let work = binding?.work else { throw BackendXPCFailure.unavailable }
            let result = await work.result
            if matches(binding?.context, context) {
                binding = nil
                if case .success = result { bound = context }
            }
            try result.get()
            guard matches(bound, context) else { throw BackendXPCFailure.staleGeneration }
        }
        try Task.checkCancellation()
        return context
    }

    private func matches(_ existing: XPCBackendConnection.Context?, _ current: XPCBackendConnection.Context) -> Bool {
        existing?.peer == current.peer && existing?.generation == current.generation
    }
}
