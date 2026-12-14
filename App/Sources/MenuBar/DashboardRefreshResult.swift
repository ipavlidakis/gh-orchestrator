import GHOrchestratorCore
import struct GitHubCore.DashboardPullRequestRevision

struct DashboardRefreshResult: Sendable {
    let sections: [RepositorySection]
    let accessWarning: String?
    let revisions: [String: DashboardPullRequestRevision]

    init(
        sections: [RepositorySection],
        accessWarning: String? = nil,
        revisions: [String: DashboardPullRequestRevision] = [:]
    ) {
        self.sections = sections
        self.accessWarning = accessWarning
        self.revisions = revisions
    }
}
