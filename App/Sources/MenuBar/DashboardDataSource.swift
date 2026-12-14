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
    func loadDashboard(for settings: AppSettings, filter: DashboardFilter) async throws -> DashboardRefreshResult
    func rerunWorkflowJob(
        repository: ObservedRepository,
        jobID: Int
    ) async throws
}

extension DashboardDataSource {
    func loadDashboard(for settings: AppSettings, filter: DashboardFilter) async throws -> DashboardRefreshResult {
        let sections = try await loadSections(for: settings, filter: filter)
        return DashboardRefreshResult(sections: sections)
    }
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
        let snapshots = try await client.listPullRequestSnapshots(
            for: settings.observedRepositories.compactMap(\.gitHubRepository),
            scope: gitHubScope(filter.pullRequestScope),
            queryLimits: queryLimits(for: settings)
        )
        return try await sections(from: snapshots, settings: settings)
    }

    func loadDashboard(for settings: AppSettings, filter: DashboardFilter) async throws -> DashboardRefreshResult {
        let result = try await client.listAccessiblePullRequestSnapshots(
            for: settings.observedRepositories.compactMap(\.gitHubRepository),
            scope: gitHubScope(filter.pullRequestScope),
            queryLimits: queryLimits(for: settings)
        )
        let sections = try await sections(from: result.snapshots, settings: settings)
        let warning = result.accessMessages.isEmpty ? nil : result.accessMessages.joined(separator: "\n")
        return DashboardRefreshResult(sections: sections, accessWarning: warning)
    }

    private func sections(from snapshots: [GitHubCore.RepositoryPullRequestSnapshot], settings: AppSettings) async throws -> [RepositorySection] {
        let items = try await client.enrichPullRequests(from: snapshots)
        return aggregationService.makeSections(
            observedRepositories: settings.observedRepositories,
            pullRequests: items.map(PullRequestItem.init),
            sortOrder: settings.pullRequestSortOrder,
            repositorySortOrder: settings.repositorySortOrder
        )
    }

    private func gitHubScope(_ scope: PullRequestScope) -> GitHubCore.PullRequestScope {
        switch scope {
        case .mine: .mine
        case .reviewRequested: .reviewRequested
        case .all: .all
        }
    }

    private func queryLimits(for settings: AppSettings) -> GitHubCore.PullRequestSnapshotQueryLimits {
        GitHubCore.PullRequestSnapshotQueryLimits(
            searchResultLimit: settings.graphQLSearchResultLimit,
            reviewThreadLimit: settings.graphQLReviewThreadLimit,
            reviewThreadCommentLimit: settings.graphQLReviewThreadCommentLimit,
            checkContextLimit: settings.graphQLCheckContextLimit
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
