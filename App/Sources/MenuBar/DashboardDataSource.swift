import Foundation
import GHOrchestratorCore
import enum GHOrchestratorCore.ActionsJobRetryError
import enum GHOrchestratorCore.CheckRollupState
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
    func loadChecks(for revision: DashboardPullRequestRevision, verdict: CheckRollupState, settings: AppSettings)
        async throws -> DashboardChecks
    func loadComments(for revision: DashboardPullRequestRevision, settings: AppSettings) async throws -> DashboardComments
    func rerunDashboardWorkflowJob(for revision: DashboardPullRequestRevision, runID: Int, jobID: Int) async throws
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

    func loadChecks(for revision: DashboardPullRequestRevision, verdict: CheckRollupState, settings: AppSettings)
        async throws -> DashboardChecks {
        throw GitHubCore.GitHubAPIClientError.invalidResponse(message: "Check details are unavailable.")
    }

    func loadComments(for revision: DashboardPullRequestRevision, settings: AppSettings) async throws -> DashboardComments {
        throw GitHubCore.GitHubAPIClientError.invalidResponse(message: "Review comments are unavailable.")
    }

    func rerunDashboardWorkflowJob(for revision: DashboardPullRequestRevision, runID: Int, jobID: Int) async throws {
        try await rerunWorkflowJob(repository: ObservedRepository(revision.address.repository), jobID: jobID)
    }
}

struct LiveDashboardDataSource: DashboardDataSource, ActionsCheckProviding {
    private let client: GitHubClient
    var actionsCheckClient: GitHubClient { client }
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
        let result = try await client.listDashboardPullRequests(
            for: settings.observedRepositories.compactMap(\.gitHubRepository),
            scope: gitHubScope(filter.pullRequestScope),
            queryLimits: queryLimits(for: settings)
        )
        let rows = result.snapshots.flatMap(\.pullRequests)
        let revisions = Dictionary(uniqueKeysWithValues: rows.compactMap { row in
            row.dashboardRevision.map { (row.id, $0) }
        })
        let sections = sections(from: rows.map(PullRequestItem.init), settings: settings)
        let warning = result.accessMessages.isEmpty ? nil : result.accessMessages.joined(separator: "\n")
        return DashboardRefreshResult(sections: sections, accessWarning: warning, revisions: revisions)
    }

    func loadChecks(for revision: DashboardPullRequestRevision, verdict: CheckRollupState, settings: AppSettings)
        async throws -> DashboardChecks {
        DashboardChecks(try await client.loadDashboardChecks(
            for: revision, verdict: GitHubCore.CheckRollupState(verdict), queryLimits: queryLimits(for: settings)
        ))
    }

    func loadComments(for revision: DashboardPullRequestRevision, settings: AppSettings) async throws -> DashboardComments {
        DashboardComments(try await client.loadDashboardReviewComments(for: revision, queryLimits: queryLimits(for: settings)))
    }

    func rerunDashboardWorkflowJob(for revision: DashboardPullRequestRevision, runID: Int, jobID: Int) async throws {
        try await client.rerunDashboardWorkflowJob(for: revision, runID: runID, jobID: jobID)
    }

    private func sections(from snapshots: [GitHubCore.RepositoryPullRequestSnapshot], settings: AppSettings) async throws -> [RepositorySection] {
        let items = try await client.enrichPullRequests(from: snapshots)
        return sections(from: items.map(PullRequestItem.init), settings: settings)
    }

    private func sections(from items: [PullRequestItem], settings: AppSettings) -> [RepositorySection] {
        aggregationService.makeSections(
            observedRepositories: settings.observedRepositories,
            pullRequests: items,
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
