import GHOrchestratorCore

@MainActor
protocol DashboardRefreshDriving: AnyObject, Sendable {
    var dataSource: any DashboardDataSource { get }
    var onUpdate: (@MainActor (DashboardRefreshScheduler.Update) -> Void)? { get set }
    nonisolated func authenticationWillChange()
    nonisolated func settingsDidChange(from old: AppSettings, to new: AppSettings)
    func applySettings(_ settings: AppSettings)
    func setAuthenticationState(_ state: GitHubAuthenticationState, settings: AppSettings, onChange: () -> Void)
    func refresh(settings: AppSettings, afterMutation: Bool)
}

extension DashboardRefreshDriving {
    func refresh(settings: AppSettings) {
        refresh(settings: settings, afterMutation: false)
    }
}
