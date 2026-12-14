import Foundation
import GHOrchestratorCore
import enum GHOrchestratorCore.ActionsJobRetryError
import enum GHOrchestratorCore.PullRequestScope
import struct GHOrchestratorCore.PullRequestItem
import GitHubCore

struct DashboardFilter: Equatable, Sendable {
    static let `default` = DashboardFilter()

    let pullRequestScope: PullRequestScope
    let focusedRepositoryID: String?

    init(
        pullRequestScope: PullRequestScope = .mine,
        focusedRepositoryID: String? = nil
    ) {
        self.pullRequestScope = pullRequestScope
        self.focusedRepositoryID = focusedRepositoryID?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
    }
}

protocol DashboardDataSource: Sendable {
    func loadSections(
        for settings: AppSettings,
        filter: DashboardFilter
    ) async throws -> [RepositorySection]
    func rerunWorkflowJob(
        repository: ObservedRepository,
        jobID: Int
    ) async throws
}

struct LiveDashboardDataSource: DashboardDataSource {
    private let client: GitHubClient
    private let aggregationService: any RepositorySectionAggregating

    init(
        client: GitHubClient,
        aggregationService: any RepositorySectionAggregating = RepositorySectionAggregationService()
    ) {
        self.client = client
        self.aggregationService = aggregationService
    }

    func loadSections(
        for settings: AppSettings,
        filter: DashboardFilter
    ) async throws -> [RepositorySection] {
        let scope: GitHubCore.PullRequestScope = switch filter.pullRequestScope {
        case .mine: .mine
        case .reviewRequested: .reviewRequested
        case .all: .all
        }
        let snapshots = try await client.listPullRequestSnapshots(
            for: settings.observedRepositories.compactMap(\.gitHubRepository),
            scope: scope,
            queryLimits: GitHubCore.PullRequestSnapshotQueryLimits(
                searchResultLimit: settings.graphQLSearchResultLimit,
                reviewThreadLimit: settings.graphQLReviewThreadLimit,
                reviewThreadCommentLimit: settings.graphQLReviewThreadCommentLimit,
                checkContextLimit: settings.graphQLCheckContextLimit
            )
        )
        let items = try await client.enrichPullRequests(from: snapshots)
        return aggregationService.makeSections(
            observedRepositories: settings.observedRepositories,
            pullRequests: items.map(PullRequestItem.init),
            sortOrder: settings.pullRequestSortOrder,
            repositorySortOrder: settings.repositorySortOrder
        )
    }

    func rerunWorkflowJob(
        repository: ObservedRepository,
        jobID: Int
    ) async throws {
        guard let address = repository.gitHubRepository else {
            throw ActionsJobRetryError.rerunFailed(
                repository: repository,
                jobID: jobID,
                message: "Expected a valid GitHub repository owner and name."
            )
        }
        try await client.rerunWorkflowJob(
            repository: address,
            jobID: jobID
        )
    }
}
