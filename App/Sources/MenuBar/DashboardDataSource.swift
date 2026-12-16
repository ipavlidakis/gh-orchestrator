import Foundation
import GHOrchestratorCore
import enum GHOrchestratorCore.CheckRollupState
import enum GHOrchestratorCore.PullRequestScope
import struct GHOrchestratorCore.PullRequestItem
import GitHubCoreModels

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
    var actionsCheckProvider: (any ActionsCheckProviding<DashboardRevisionReference>)? { get }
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
    var actionsCheckProvider: (any ActionsCheckProviding<DashboardRevisionReference>)? { nil }

    func loadChecks(for revision: DashboardRevisionReference, verdict: CheckRollupState, settings: AppSettings)
        async throws -> DashboardChecks {
        throw GitHubCoreModels.GitHubAPIClientError.invalidResponse(message: "Check details are unavailable.")
    }

    func loadComments(for revision: DashboardRevisionReference, settings: AppSettings) async throws -> DashboardComments {
        throw GitHubCoreModels.GitHubAPIClientError.invalidResponse(message: "Review comments are unavailable.")
    }

    func rerunDashboardWorkflowJob(for revision: DashboardRevisionReference, runID: Int, jobID: Int) async throws {
        throw GitHubCoreModels.GitHubAPIClientError.invalidResponse(message: "Dashboard job retries are unavailable.")
    }

    func rerunWorkflowJob(repository: ObservedRepository, jobID: Int) async throws {
        throw DashboardDetailError.missingHead
    }
}

struct LiveDashboardDataSource: DashboardDataSource {
    private let listing: any DashboardBackend
    private let details: any DashboardDetailLoading
    private let aggregationService: any RepositorySectionAggregating

    let actionsCheckProvider: (any ActionsCheckProviding<DashboardRevisionReference>)?

    init<Details: DashboardDetailLoading & ActionsCheckProviding>(
        listing: any DashboardBackend,
        details: Details,
        aggregationService: any RepositorySectionAggregating = RepositorySectionAggregationService()
    ) where Details.Revision == DashboardRevisionReference {
        self.listing = listing
        self.details = details
        self.actionsCheckProvider = details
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
        let listing = try await listing.loadDashboard(.init(category: category, pageSize: settings.graphQLSearchResultLimit))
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

    func loadChecks(for revision: DashboardRevisionReference, verdict: CheckRollupState, settings: AppSettings)
        async throws -> DashboardChecks {
        DashboardChecks(try await details.loadDashboardChecks(
            for: revision, verdict: GitHubCoreModels.CheckRollupState(verdict), queryLimits: queryLimits(for: settings)
        ))
    }

    func loadComments(for revision: DashboardRevisionReference, settings: AppSettings) async throws -> DashboardComments {
        DashboardComments(try await details.loadDashboardReviewComments(for: revision, queryLimits: queryLimits(for: settings)))
    }

    func rerunDashboardWorkflowJob(for revision: DashboardRevisionReference, runID: Int, jobID: Int) async throws {
        try await details.rerunDashboardWorkflowJob(for: revision, runID: runID, jobID: jobID)
    }

    private func queryLimits(for settings: AppSettings) -> GitHubCoreModels.PullRequestSnapshotQueryLimits {
        GitHubCoreModels.PullRequestSnapshotQueryLimits(
            searchResultLimit: settings.graphQLSearchResultLimit,
            reviewThreadLimit: settings.graphQLReviewThreadLimit,
            reviewThreadCommentLimit: settings.graphQLReviewThreadCommentLimit,
            checkContextLimit: settings.graphQLCheckContextLimit
        )
    }
}
