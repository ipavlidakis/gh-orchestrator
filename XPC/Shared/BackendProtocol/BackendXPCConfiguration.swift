import Foundation
import GHOrchestratorCore
import enum GHOrchestratorCore.PullRequestScope
import GitHubCore

/// Only settings that affect helper scheduling and GitHub requests cross the connection.
struct BackendXPCConfiguration: Codable, Equatable, Sendable {
    let category: BackendXPCDashboardCategory
    let repositories: [ObservedRepository]
    let notifications: [RepositoryNotificationSettings]
    let pageSize: Int
    let interval: Int

    init(_ settings: AppSettings) {
        category = switch settings.dashboardPullRequestScope {
        case .mine: .authored
        case .reviewRequested: .reviewRequested
        case .all: .observed
        }
        repositories = settings.observedRepositories
        notifications = settings.repositoryNotificationSettings
        pageSize = AppSettings.clampGraphQLConnectionLimit(settings.graphQLSearchResultLimit)
        interval = AppSettings.clampPollingInterval(settings.pollingIntervalSeconds)
    }

    var dashboardRequest: DashboardListingRequest {
        let scope: DashboardListingRequest.Category = switch category {
        case .authored: .authored
        case .reviewRequested: .reviewRequested
        case .observed: .observedRepositories(repositories.compactMap(\.gitHubRepository))
        }
        return DashboardListingRequest(category: scope, pageSize: pageSize)
    }

    var notificationSubscriptions: [RepositoryNotificationSubscription] {
        RepositoryNotificationSubscription.enabled(in: AppSettings(
            observedRepositories: repositories, repositoryNotificationSettings: notifications
        ))
    }

    var pollInterval: Int { AppSettings.clampPollingInterval(interval) }

    func changesDashboard(from previous: Self) -> Bool {
        category != previous.category || repositories != previous.repositories
            || pageSize != previous.pageSize || pollInterval != previous.pollInterval
    }

    func changesNotifications(from previous: Self) -> Bool {
        notificationSubscriptions != previous.notificationSubscriptions || pollInterval != previous.pollInterval
    }
}

/// One coalesced settings change, keyed so a lost reply can be recovered without resetting baselines again.
struct BackendXPCConfigurationChange: Codable, Equatable, Sendable {
    let id: UUID
    let dashboardScope: UUID
    let notificationScope: UUID
    let configuration: BackendXPCConfiguration
    let retiredNotificationScopes: Set<RepositoryNotificationBaseline.Scope>
}
