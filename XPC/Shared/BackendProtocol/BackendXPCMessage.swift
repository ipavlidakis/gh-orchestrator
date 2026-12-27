import Foundation

enum BackendXPCCapability: String, Codable, Hashable, Sendable, CaseIterable {
    case scopedState, dashboard, pullRequests, actions, repositories, readTransfers, lifecycle
    case rustFixture, accountCheckFixture, rustDashboardFixture, rustSettingsFixture, rustViewerFilesFixture, rustDashboardActionsFixture
    case rustViewerActionsFixture, rustActionsLogPreviewFixture, rustViewerConversationFixture
    case rustDashboardDetailsFixture, rustSchedulerFixture, rustViewerFreshReadsFixture, rustActionsWritesFixture

    case rustViewerWritesFixture, rustIntegratedFixture, rustGitHub, accountCheck

    static let rustFixtures: Set<Self> = [
        .rustFixture, .accountCheckFixture, .rustDashboardFixture, .rustSettingsFixture, .rustViewerFilesFixture,
        .rustDashboardActionsFixture, .rustViewerActionsFixture, .rustViewerConversationFixture, .rustSchedulerFixture, .rustIntegratedFixture
    ]
    static let ordinary = Set(allCases).subtracting(rustFixtures).subtracting([
        .rustActionsLogPreviewFixture, .rustDashboardDetailsFixture, .rustViewerFreshReadsFixture, .rustActionsWritesFixture,
        .rustViewerWritesFixture, .rustGitHub, .accountCheck
    ])
}

enum BackendXPCRustViewerFilesOperation: Codable, Sendable {
    case bind(reference: BackendXPCReference, subscription: UUID)
    case unbind
    case audit(account: UUID)
    case bindAddress(address: BackendXPCAddress, viewer: UUID, generation: BackendXPCGeneration)
    case closeAddress(address: BackendXPCAddress, viewer: UUID, generation: BackendXPCGeneration)
}

struct BackendXPCVersionRange: Codable, Equatable, Sendable {
    let minimum: UInt16
    let maximum: UInt16

    static let current = Self(minimum: 2, maximum: 2)

    func contains(_ version: UInt16) -> Bool {
        minimum <= version && version <= maximum
    }
}

/// The first message on a physical connection has no session, scope, or feature data.
struct BackendXPCHello: Codable, Sendable {
    let nonce: UUID
    let versions: BackendXPCVersionRange
    let capabilities: [String]
    let publicKey: Data
}

struct BackendXPCHelloReply: Codable, Sendable {
    let nonce: UUID
    let version: UInt16?
    let capabilities: [String]
    let incarnation: UUID
    let publicKey: Data?
}

struct BackendXPCPeer: Equatable, Sendable {
    let connectionID: UUID
    let incarnation: UUID
    let version: UInt16
    let capabilities: Set<BackendXPCCapability>
}

struct BackendXPCRequest: Codable, Sendable {
    let id: UUID
    let version: UInt16
    let operation: BackendXPCOperation
}

enum BackendXPCOperation: Codable, Sendable {
    case subscribe(scope: BackendXPCScope, after: BackendXPCCursor?)
    case next(subscription: UUID, after: BackendXPCCursor?, wait: Bool)
    case unsubscribe(UUID)
    case cancel(UUID)
    case retireAccount(UUID)
    case rustFixtureRead(account: UUID)
    case rustFixtureAudit(account: UUID)
    case accountCheck(BackendXPCAccountCheck)
    case rustDashboard(BackendXPCRustDashboardOperation)
    case rustSettingsAudit(account: UUID)
    case rustSchedulerClock(account: UUID, milliseconds: UInt64?)
    case rustViewerFiles(BackendXPCRustViewerFilesOperation)
    case readTransferChunk(UUID, offset: Int)
    case refresh(BackendXPCDashboardCategory, generation: BackendXPCGeneration, afterMutation: Bool = false)
    case configure(BackendXPCConfigurationChange, generation: BackendXPCGeneration)
    case read(BackendXPCRead, generation: BackendXPCGeneration)
    case write(BackendXPCWrite, generation: BackendXPCGeneration)

    var capability: BackendXPCCapability? {
        switch self {
        case .subscribe, .next, .unsubscribe, .retireAccount: .scopedState
        case .refresh, .read(.dashboard, _), .write(.dashboard, _): .dashboard
        case .read(.actions, _), .read(.jobLog, _), .write(.rerunFailedJob, _),
             .read(.actionsFeature, _), .write(.actionsFeature, _): .actions
        case .read(.repositories, _), .read(.settings, _): .repositories
        case .readTransferChunk: .readTransfers
        case .configure: .lifecycle
        case .read, .write: .pullRequests
        case .rustFixtureRead, .rustFixtureAudit: .rustFixture
        case .accountCheck: .accountCheckFixture
        case .rustDashboard: .rustDashboardFixture
        case .rustSettingsAudit: .rustSettingsFixture
        case .rustSchedulerClock: .rustSchedulerFixture
        case .rustViewerFiles: .rustViewerFilesFixture
        case .cancel: nil
        }
    }

    var isWrite: Bool {
        if case .write = self { return true }
        return false
    }

    func isAvailable(to capabilities: Set<BackendXPCCapability>) -> Bool {
        switch self {
        case .rustViewerFiles(.bindAddress), .rustViewerFiles(.closeAddress): return capabilities.contains(.rustGitHub)
        case .accountCheck where capabilities.contains(.accountCheck): return true
        default: break
        }
        if capabilities.contains(.rustIntegratedFixture) {
            switch self {
            case .rustDashboard, .rustSettingsAudit, .rustSchedulerClock, .rustViewerFiles, .rustFixtureRead, .rustFixtureAudit:
                return true
            default: break
            }
        }
        if case .rustDashboard = self, capabilities.contains(.rustDashboardActionsFixture) { return true }
        if case .rustViewerFiles = self,
           !capabilities.isDisjoint(with: [.rustViewerActionsFixture, .rustViewerConversationFixture]) { return true }
        return capability.map(capabilities.contains) ?? true
    }

    var retiresAccount: Bool {
        if case .retireAccount = self { return true }
        return false
    }

#if BACKEND_NATIVE_PROBE
    var probeLabel: String {
        switch self {
        case .subscribe(let scope, _): "subscribe.\(scope.probeLabel)"
        case .next: "next"
        case .unsubscribe: "unsubscribe"
        case .cancel: "cancel"
        case .retireAccount: "retireAccount"
        case .readTransferChunk: "readTransferChunk"
        case .rustFixtureRead: "rustFixtureRead"
        case .rustFixtureAudit: "rustFixtureAudit"
        case .accountCheck: "accountCheckFixture"
        case .rustDashboard: "rustDashboardFixture"
        case .rustSettingsAudit: "rustSettingsAudit"
        case .rustSchedulerClock: "rustSchedulerClock"
        case .rustViewerFiles: "rustViewerFilesFixture"
        case .refresh: "refresh"
        case .configure: "configure"
        case .read: "read"
        case .write: "write"
        }
    }
#endif
}

#if BACKEND_NATIVE_PROBE
private extension BackendXPCScope {
    var probeLabel: String {
        switch self {
        case .dashboard: "dashboard"
        case .notifications: "notifications"
        case .diagnostics: "diagnostics"
        case .status: "status"
        case .pullRequest: "pullRequest"
        case .actions: "actions"
        case .repositories: "repositories"
        }
    }
}
#endif

struct BackendXPCResponse: Codable, Sendable {
    let id: UUID
    let version: UInt16
    let incarnation: UUID
    let result: BackendXPCResult
}

enum BackendXPCResult: Codable, Equatable, Sendable {
    case subscribed(BackendXPCSubscription)
    case delivery(BackendXPCDelivery)
    case read(BackendXPCReadResult, generation: BackendXPCGeneration)
    case written(BackendXPCWriteResult, generation: BackendXPCGeneration)
    case acknowledged
    case rustFixtureRead(Data)
    case rustFixtureAudit(BackendXPCRustFixtureAudit)
    case rustSchedulerAudit(BackendXPCRustSchedulerAudit)
    case accountCheck(BackendXPCAccountCheckResult)
    case rustDashboard(BackendXPCRustDashboardResult)
    case failed(BackendXPCFailure)
    case readTransfer(BackendXPCReadTransfer)
    case readTransferChunk(Data)
    case configured(BackendXPCCursor)
}

struct BackendXPCRustFixtureAudit: Codable, Equatable, Sendable {
    let entered: UInt64
    let attempts: UInt64
    let terminal: UInt64
    let swiftEntries: UInt64
}

struct BackendXPCRustSchedulerAudit: Codable, Equatable, Sendable {
    let attempts: UInt64
    let swiftEntries: UInt64
    let swiftTimers: UInt64
    let pendingHTTP: Int
    let notificationWaiting: Bool
}

enum BackendXPCCodec {
    static let maximumMessageBytes = 2 * 1024 * 1024
    static let maximumHelloBytes = 4 * 1024

    static func encode<Value: Encodable>(_ value: Value, limit: Int = maximumMessageBytes) throws -> Data {
        let data = try JSONEncoder().encode(value)
        guard data.count <= limit else { throw BackendXPCFailure.responseTooLarge }
        return data
    }

    static func decode<Value: Decodable>(
        _ type: Value.Type, from data: Data, limit: Int = maximumMessageBytes
    ) throws -> Value {
        guard data.count <= limit else { throw BackendXPCFailure.responseTooLarge }
        do { return try JSONDecoder().decode(type, from: data) }
        catch { throw BackendXPCFailure.invalidMessage }
    }
}
