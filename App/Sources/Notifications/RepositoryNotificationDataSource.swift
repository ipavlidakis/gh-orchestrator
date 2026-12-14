import GHOrchestratorCore
import enum GHOrchestratorCore.ReviewStatus
import GitHubCore

protocol RepositoryNotificationDataSource: Sendable {
    func load(_ subscriptions: [RepositoryNotificationSubscription]) async throws -> [RepositoryNotificationSnapshot]
}

struct LiveRepositoryNotificationDataSource: RepositoryNotificationDataSource {
    let client: GitHubClient

    func load(_ subscriptions: [RepositoryNotificationSubscription]) async throws -> [RepositoryNotificationSnapshot] {
        let requests = subscriptions.compactMap { subscription -> NotificationRepositoryRequest? in
            guard let repository = subscription.repository.gitHubRepository else { return nil }
            return NotificationRepositoryRequest(
                repository: repository,
                signals: Set(subscription.settings.enabledTriggers.map(\.gitHubSignal)),
                workflowNames: Set(subscription.settings.workflowNameFilters),
                jobNamesByWorkflow: subscription.settings.workflowJobNameFiltersByWorkflowName.mapValues(Set.init)
            )
        }
        let snapshots = try await client.notificationSnapshots(for: requests)
        let subscriptionsByID = Dictionary(
            subscriptions.map { ($0.repository.normalizedLookupKey, $0) }, uniquingKeysWith: { first, _ in first }
        )
        return snapshots.compactMap { snapshot in
            guard let subscription = subscriptionsByID[snapshot.repository.normalizedLookupKey] else { return nil }
            let completeTriggers = Set(subscription.settings.enabledTriggers.filter {
                snapshot.coverage[$0.gitHubSignal] == .complete
            })
            return RepositoryNotificationSnapshot(
                repository: subscription.repository,
                pullRequests: snapshot.pullRequests.map(mapPullRequest),
                completeTriggers: completeTriggers
            )
        }
    }

    private func mapPullRequest(_ pullRequest: NotificationPullRequest) -> RepositoryNotificationPullRequest {
        RepositoryNotificationPullRequest(
            number: pullRequest.number, title: pullRequest.title, url: pullRequest.url,
            authorLogin: pullRequest.authorLogin,
            reviewStatus: ReviewStatus(rawValue: pullRequest.reviewStatus.rawValue) ?? .none,
            comments: pullRequest.unresolvedComments.map {
                .init(url: $0.url, authorLogin: $0.authorLogin, bodyText: $0.bodyText, filePath: $0.filePath, createdAt: $0.createdAt)
            },
            workflowRuns: pullRequest.workflowRuns.map {
                .init(id: $0.id, name: $0.name, status: $0.status, conclusion: $0.conclusion, detailsURL: $0.detailsURL,
                      jobs: $0.jobs.map {
                          .init(id: $0.id, name: $0.name, status: $0.status, conclusion: $0.conclusion, detailsURL: $0.detailsURL)
                      })
            },
            workflowAttempts: pullRequest.workflowAttempts
        )
    }
}

private extension RepositoryNotificationTrigger {
    var gitHubSignal: NotificationSignal {
        switch self {
        case .pullRequestCreated: .pullRequests
        case .approval, .changesRequested: .reviews
        case .newUnresolvedReviewComment: .unresolvedComments
        case .workflowRunCompleted: .workflowRuns
        case .workflowJobCompleted: .workflowJobs
        }
    }
}
