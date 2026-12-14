import Foundation

/// Captures a single runtime. Implementations pin the authenticated client at dispatch and validate
/// GitHub resource revisions and permissions at the operation boundary before a remote write.
/// A typed failure from a write must establish that GitHub rejected it or it was never issued.
/// Throw an underlying transport error when the write may have reached GitHub.
protocol BackendXPCFeatureRuntime: Sendable {
    func read(_ operation: BackendXPCRead, generation: BackendXPCGeneration) async throws -> BackendXPCReadResult
    func write(_ operation: BackendXPCWrite, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult
    func write(_ operation: BackendXPCWrite, id: UUID, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult
    func refresh(_ category: BackendXPCDashboardCategory, generation: BackendXPCGeneration) async throws -> BackendXPCDashboardSnapshot
    func refresh(
        _ configuration: BackendXPCConfiguration, generation: BackendXPCGeneration
    ) async throws -> BackendXPCDashboardSnapshot
    func pollNotifications(
        _ configuration: BackendXPCConfiguration, generation: BackendXPCGeneration
    ) async throws -> [BackendXPCNotification]
    func configureNotifications(_ configuration: BackendXPCConfiguration, generation: BackendXPCGeneration) async
    func retireAccount(_ account: UUID) async
    func retireConfiguration(_ generation: BackendXPCGeneration) async
}

extension BackendXPCFeatureRuntime {
    func write(_ operation: BackendXPCWrite, id: UUID, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult {
        try await write(operation, generation: generation)
    }

    func retireAccount(_ account: UUID) async {}
    func retireConfiguration(_ generation: BackendXPCGeneration) async {}
    func configureNotifications(_ configuration: BackendXPCConfiguration, generation: BackendXPCGeneration) async {}

    func refresh(
        _ configuration: BackendXPCConfiguration, generation: BackendXPCGeneration
    ) async throws -> BackendXPCDashboardSnapshot {
        try await refresh(configuration.category, generation: generation)
    }

    func pollNotifications(
        _ configuration: BackendXPCConfiguration, generation: BackendXPCGeneration
    ) async throws -> [BackendXPCNotification] { [] }
}
