import GHOrchestratorCore

@MainActor
protocol RepositoryNotificationDriving: AnyObject, Sendable {
    nonisolated func settingsDidChange(from old: AppSettings, to new: AppSettings)
    nonisolated func authenticationWillChange()
    func setAuthenticationState(_ authenticationState: GitHubAuthenticationState)
}
