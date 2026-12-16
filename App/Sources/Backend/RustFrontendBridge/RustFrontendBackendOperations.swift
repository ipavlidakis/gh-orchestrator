import Foundation

/// One main-actor owner controls admission, retirement, and publication to the foreign caller.
@MainActor
final class RustFrontendBackendOperations {
    enum Event {
        case prompt(RustFrontendDevicePrompt)
        case success(RustFrontendBackendSuccess)
        case failure(RustFrontendBackendFailure)
    }

    typealias Callback = @MainActor (Event) -> Void

    @MainActor
    final class Operation {
        let id: UInt64
        let scope: UInt64
        let command: UUID?
        let changesSession: Bool
        let callback: Callback
        var task: Task<Void, Never>?
        var writeStarted = false

        init(id: UInt64, scope: UInt64, request: RustFrontendBackendRequest, callback: @escaping Callback) {
            self.id = id
            self.scope = scope
            command = request.command
            changesSession = request.changesSession
            self.callback = callback
        }
    }

    private var operations: [UInt64: Operation] = [:]
    private var lastID: UInt64 = 0

    func admit(
        id: UInt64, scope: UInt64, request: RustFrontendBackendRequest, callback: @escaping Callback,
        work: @escaping @MainActor (Operation) async throws -> RustFrontendBackendSuccess
    ) -> Bool {
        let capacity = request.changesSession ? 66 : 64
        guard id > lastID, operations.count < capacity else { return false }
        let operation = Operation(id: id, scope: scope, request: request, callback: callback)
        lastID = id
        operations[id] = operation
        operation.task = Task {
            do {
                try Task.checkCancellation()
                let result = try await work(operation)
                self.finish(operation, with: .success(result))
            } catch {
                self.finish(operation, with: .failure(RustFrontendBackendFailure(error)))
            }
        }
        return true
    }

    func prompt(_ prompt: RustFrontendDevicePrompt, for operation: Operation) {
        guard operations[operation.id] === operation, operation.task?.isCancelled == false else { return }
        operation.callback(.prompt(prompt))
    }

    func beginWrite(_ operation: Operation) throws {
        try Task.checkCancellation()
        guard operations[operation.id] === operation else { throw CancellationError() }
        operation.writeStarted = true
    }

    func cancel(_ id: UInt64) {
        guard let operation = operations[id] else { return }
        operation.task?.cancel()
        // Once the write or credential publication may be admitted, let its owner report
        // the actual terminal outcome. A detached UI scope can retire it independently.
        if !operation.writeStarted && !operation.changesSession {
            retire(operation, reason: .cancelled)
        }
    }

    func retire(scope: UInt64? = nil, except id: UInt64? = nil, reason: BackendXPCFailure) {
        let retiring = operations.values.filter { $0.id != id && (scope == nil || $0.scope == scope) }
        for operation in retiring { retire(operation, reason: reason) }
    }

    private func retire(_ operation: Operation, reason: BackendXPCFailure) {
        operations.removeValue(forKey: operation.id)
        operation.task?.cancel()
        operation.task = nil
        let failure = if operation.writeStarted, let command = operation.command {
            BackendXPCFailure.uncertain(command: command)
        } else {
            reason
        }
        // Retirement never calls across the ABI inline. Remove the operation before
        // publishing the terminal event so a late reply cannot reach the callback.
        Task { operation.callback(.failure(.backend(failure))) }
    }

    private func finish(_ operation: Operation, with event: Event) {
        guard operations.removeValue(forKey: operation.id) != nil else { return }
        operation.task = nil
        operation.callback(event)
    }
}
