import Foundation

/// Notification data for one watched repository and the triggers whose inputs are complete.
public struct RepositoryNotificationSnapshot: Sendable {
    public let repository: ObservedRepository
    public let pullRequests: [RepositoryNotificationPullRequest]
    public let completeTriggers: Set<RepositoryNotificationTrigger>

    public init(
        repository: ObservedRepository,
        pullRequests: [RepositoryNotificationPullRequest],
        completeTriggers: Set<RepositoryNotificationTrigger>
    ) {
        self.repository = repository
        self.pullRequests = pullRequests
        self.completeTriggers = completeTriggers
    }
}
