import GHOrchestratorCore

enum DashboardServiceConnection: Equatable {
    case connecting
    case reconnecting
    case incompatibleVersion

    var isWaiting: Bool { self != .incompatibleVersion }

    var title: String {
        switch self {
        case .connecting: "Connecting to the GitHub service"
        case .reconnecting: "Reconnecting to the GitHub service"
        case .incompatibleVersion: "Incompatible GitHub service"
        }
    }

    var guidance: String? {
        switch self {
        case .connecting: nil
        case .reconnecting: "Use Refresh to try again. If the service stays unavailable, quit and reopen GHOrchestrator."
        case .incompatibleVersion: "Quit and reopen GHOrchestrator."
        }
    }
}

enum DashboardRefreshUpdate {
    case serviceConnection(DashboardServiceConnection?)
    case loading
    case loaded(DashboardRefreshResult, scope: PullRequestScope)
    case failed(String)
    case cancelled
}
