import GHOrchestratorCore

struct RepositoryNotificationSubscription: Equatable, Sendable {
    let repository: ObservedRepository
    let settings: RepositoryNotificationSettings

    static func enabled(in settings: AppSettings) -> [Self] {
        settings.observedRepositories.compactMap { repository in
            guard let subscription = settings.notificationSettings(for: repository),
                  subscription.enabled, !subscription.enabledTriggers.isEmpty else { return nil }
            return Self(repository: repository, settings: subscription)
        }
    }
}
