import GHOrchestratorCore

struct DashboardRefreshResult: Sendable {
    let sections: [RepositorySection]
    let accessWarning: String?

    init(sections: [RepositorySection], accessWarning: String? = nil) {
        self.sections = sections
        self.accessWarning = accessWarning
    }
}
