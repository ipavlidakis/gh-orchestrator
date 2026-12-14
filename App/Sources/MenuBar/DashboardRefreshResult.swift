import GHOrchestratorCore
import struct GitHubCore.DashboardRevisionReference

struct DashboardRefreshResult: Sendable {
    let sections: [RepositorySection]
    let accessWarning: String?
    let revisions: [String: DashboardRevisionReference]

    init(
        sections: [RepositorySection],
        accessWarning: String? = nil,
        revisions: [String: DashboardRevisionReference] = [:]
    ) {
        self.sections = sections
        self.accessWarning = accessWarning
        self.revisions = revisions
    }
}
