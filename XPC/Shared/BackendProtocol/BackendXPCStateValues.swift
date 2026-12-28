import Foundation
import struct GHOrchestratorCore.RepositoryNotificationEvent

struct BackendXPCGeneration: Codable, Equatable, Sendable {
    var account = UUID()
    var configuration = UUID()
    var epoch: UInt64 = 0
}

struct BackendXPCAddress: Codable, Hashable, Sendable {
    let owner: String
    let repository: String
    let number: Int
}

enum BackendXPCDashboardCategory: String, Codable, Hashable, Sendable, CaseIterable {
    case authored, reviewRequested, observed
}

enum BackendXPCScope: Codable, Hashable, Sendable {
    case dashboard(BackendXPCDashboardCategory)
    case notifications
    case diagnostics
    case status
    case pullRequest(BackendXPCAddress)
    case actions(BackendXPCAddress)
    case repositories
}

struct BackendXPCCursor: Codable, Equatable, Sendable {
    let incarnation: UUID
    let generation: BackendXPCGeneration
    let scope: BackendXPCScope
    let revision: UInt64
}

/// The service resolves the entire value against its current catalog before handing a request to a feature.
struct BackendXPCReference: Codable, Equatable, Sendable {
    let incarnation: UUID
    let generation: BackendXPCGeneration
    let scope: BackendXPCScope
    let id: UUID
    let address: BackendXPCAddress
    let head: String
    let base: String?
}

struct BackendXPCDashboardRow: Codable, Equatable, Sendable {
    enum Checks: String, Codable, Sendable { case pending, successful, failed, missing, withheld }

    enum Review: String, Codable, Sendable { case none, required, approved, changesRequested }
    enum Mergeability: String, Codable, Sendable { case conflicting, mergeable, unknown }

    /// Passed and total checks on the head commit. Skipped and neutral checks pass.
    struct CheckTally: Codable, Equatable, Sendable {
        let passed: Int
        let total: Int
    }

    struct Label: Codable, Equatable, Sendable {
        let name: String
        /// 24-bit RGB.
        let color: UInt32
    }

    let address: BackendXPCAddress
    let title: String
    let author: String?
    let url: URL
    let isDraft: Bool
    var createdAt: Date? = nil
    var updatedAt: Date? = nil
    var review: Review = .none
    var mergeability: Mergeability = .unknown
    let checks: Checks
    var tally: CheckTally? = nil
    var comments = 0
    var labels: [Label] = []
    let reference: BackendXPCReference?
}

struct BackendXPCDashboardWarning: Codable, Equatable, Sendable {
    enum Field: String, Codable, Sendable { case head, checks }
    let page: Int
    let index: Int
    let address: BackendXPCAddress?
    let field: Field?
    var message: String? = nil
}

struct BackendXPCThrottle: Codable, Equatable, Sendable {
    enum Bucket: String, Codable, Sendable { case rest, graphQL, secondary }

    let bucket: Bucket
    let retryAt: Date?
}

enum BackendXPCDashboardSnapshot: Codable, Equatable, Sendable {
    case signedOut
    case loading(lastGood: [BackendXPCDashboardRow])
    case empty
    case ready([BackendXPCDashboardRow])
    case partial([BackendXPCDashboardRow], warnings: [BackendXPCDashboardWarning])
    case stale(lastGood: [BackendXPCDashboardRow], reason: BackendXPCFailure)
    case throttled(lastGood: [BackendXPCDashboardRow], throttle: BackendXPCThrottle)

    var rows: [BackendXPCDashboardRow] {
        switch self {
        case .signedOut, .empty: []
        case .ready(let rows), .partial(let rows, _), .loading(let rows), .stale(let rows, _), .throttled(let rows, _): rows
        }
    }
}

enum BackendXPCProgress: Codable, Equatable, Sendable {
    case signedOut
    case idle
    case refreshing
    case throttled(BackendXPCThrottle)
}

struct BackendXPCNotification: Codable, Equatable, Sendable {
    enum Kind: String, Codable, Sendable {
        case pullRequestCreated, approved, changesRequested, unresolvedReviewComment, workflowRunCompleted, workflowJobCompleted
    }

    let id: UUID
    let address: BackendXPCAddress
    let kind: Kind
    let occurredAt: Date
    var event: RepositoryNotificationEvent? = nil
}

enum BackendXPCSnapshot: Codable, Equatable, Sendable {
    case dashboard(BackendXPCDashboardSnapshot)
    case notifications
    case diagnostics([BackendXPCDiagnostic])
    case status(BackendXPCProgress)
    case invalidation
}

enum BackendXPCUpdate: Codable, Equatable, Sendable {
    case snapshot(BackendXPCSnapshot)
    case notification(BackendXPCNotification)
    case diagnostic(BackendXPCDiagnostic)
}

struct BackendXPCEvent: Codable, Equatable, Sendable {
    let cursor: BackendXPCCursor
    let update: BackendXPCUpdate
    var dashboardRefreshedAt: Date? = nil
}

enum BackendXPCDelivery: Codable, Equatable, Sendable {
    /// A snapshot or a resync baseline. Native notifications are delivered only as live occurrences.
    case snapshot(BackendXPCEvent)
    case events([BackendXPCEvent])
}

struct BackendXPCSubscription: Codable, Equatable, Sendable {
    let id: UUID
    let checkpoint: BackendXPCCursor
    let delivery: BackendXPCDelivery
}
