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
    func loadDashboard(for settings: AppSettings, filter: DashboardFilter) async throws -> DashboardRefreshResult
    func loadChecks(for revision: DashboardRevisionReference, verdict: CheckRollupState, settings: AppSettings)
        async throws -> DashboardChecks
    func loadComments(for revision: DashboardRevisionReference, settings: AppSettings) async throws -> DashboardComments
    func rerunDashboardWorkflowJob(for revision: DashboardRevisionReference, runID: Int, jobID: Int) async throws
    func rerunWorkflowJob(
        repository: ObservedRepository,
        jobID: Int
    ) async throws
}

extension DashboardDataSource {
    func loadChecks(for revision: DashboardRevisionReference, verdict: CheckRollupState, settings: AppSettings)
        async throws -> DashboardChecks {
        throw GitHubCore.GitHubAPIClientError.invalidResponse(message: "Check details are unavailable.")
    }

    func loadComments(for revision: DashboardRevisionReference, settings: AppSettings) async throws -> DashboardComments {
        throw GitHubCore.GitHubAPIClientError.invalidResponse(message: "Review comments are unavailable.")
    }

    func rerunDashboardWorkflowJob(for revision: DashboardRevisionReference, runID: Int, jobID: Int) async throws {
        throw GitHubCore.GitHubAPIClientError.invalidResponse(message: "Dashboard job retries are unavailable.")
    }
}

struct LiveDashboardDataSource: DashboardDataSource, ActionsCheckProviding {
    private let client: GitHubClient
    private let backend: any DashboardBackend
    private let aggregationService: any RepositorySectionAggregating
    var actionsCheckClient: GitHubClient { client }

    init(
        client: GitHubClient,
        backend: (any DashboardBackend)? = nil,
        aggregationService: any RepositorySectionAggregating = RepositorySectionAggregationService()
    ) {
        self.client = client
        self.backend = backend ?? client
        self.aggregationService = aggregationService
    }

    func loadDashboard(for settings: AppSettings, filter: DashboardFilter) async throws -> DashboardRefreshResult {
        let observed = settings.observedRepositories.compactMap(\.gitHubRepository)
        let category: DashboardListingRequest.Category
        switch filter.pullRequestScope {
        case .mine: category = .authored
        case .reviewRequested: category = .reviewRequested
        case .all: category = .observedRepositories(observed)
        }
        let listing = try await backend.loadDashboard(.init(category: category, pageSize: settings.graphQLSearchResultLimit))
        let revisions = Dictionary(uniqueKeysWithValues: listing.rows.map { ($0.id, $0.revision) })
        let items = listing.rows.map { row in
            let discovered = row.revision.address.repository
            let repository = observed.first { $0.id == discovered.id } ?? discovered
            return PullRequestItem(row, repository: ObservedRepository(repository))
        }
        let sections = aggregationService.makeSections(
            observedRepositories: settings.observedRepositories,
            pullRequests: items,
            sortOrder: settings.pullRequestSortOrder,
            repositorySortOrder: settings.repositorySortOrder
        )
        var seenMessages = Set<String>()
        let messages = listing.accessWarnings.map(\.message).filter { seenMessages.insert($0).inserted }
        return DashboardRefreshResult(
            sections: sections, accessWarning: messages.isEmpty ? nil : messages.joined(separator: "\n"),
            revisions: revisions
        )
    }

    func actionsDetails(
        for revision: DashboardRevisionReference, target: ActionsCheckTarget
    ) async throws -> ActionsCheckDetails {
        try await client.loadActionsCheckDetails(for: revision, target: target)
    }

    func loadChecks(for revision: DashboardRevisionReference, verdict: CheckRollupState, settings: AppSettings)
        async throws -> DashboardChecks {
        DashboardChecks(try await client.loadDashboardChecks(
            for: revision, verdict: GitHubCore.CheckRollupState(verdict), queryLimits: queryLimits(for: settings)
        ))
    }

    func loadComments(for revision: DashboardRevisionReference, settings: AppSettings) async throws -> DashboardComments {
        DashboardComments(try await client.loadDashboardReviewComments(for: revision, queryLimits: queryLimits(for: settings)))
    }

    func rerunDashboardWorkflowJob(for revision: DashboardRevisionReference, runID: Int, jobID: Int) async throws {
        try await client.rerunDashboardWorkflowJob(for: revision, runID: runID, jobID: jobID)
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
