import Foundation

struct BackendXPCRustDashboardListing: Codable, Equatable, Sendable {
    let category: BackendXPCDashboardCategory
    let pageSize: Int
    let repositories: [String]
}

enum BackendXPCRustDashboardOperation: Codable, Sendable {
    case list(account: UUID, BackendXPCRustDashboardListing)
    case resolve(BackendXPCReference)
    case audit(account: UUID)

    func accepts(_ value: BackendXPCRustDashboardResult) -> Bool {
        switch (self, value) {
        case (.list, .listing), (.resolve, .resolved), (.audit, .audit): true
        default: false
        }
    }
}

enum BackendXPCRustDashboardResult: Codable, Equatable, Sendable {
    case listing(BackendXPCDashboardSnapshot)
    case resolved
    case audit(BackendXPCRustFixtureAudit)
}
