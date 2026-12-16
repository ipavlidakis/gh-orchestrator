import GitHubCoreModels
import Foundation
import GHOrchestratorCore
import struct GHOrchestratorCore.ActionsInsightsDashboard
import struct GHOrchestratorCore.ActionsInsightsDataPoint
import enum GHOrchestratorCore.ActionsInsightsPeriod
import struct GHOrchestratorCore.ActionsInsightsSummary
import struct GHOrchestratorCore.ActionsWorkflowItem
import GitHubCore

/// Maps authenticated GitHub catalog and Insights results to the existing Settings models.
struct GitHubCoreSettingsService: RepositoryListing, ActionsWorkflowListing, ActionsWorkflowJobListing, ActionsInsightsLoading {
    private let client: GitHubClient

    init(client: GitHubClient) {
        self.client = client
    }

    func listRepositories() async throws -> [ObservedRepository] {
        try await client.listRepositories().map(ObservedRepository.init)
    }

    func listWorkflows(repository: ObservedRepository) async throws -> [ActionsWorkflowItem] {
        try await client.listWorkflows(repository: gitHubRepository(for: repository)).map { workflow in
            ActionsWorkflowItem(
                id: workflow.id,
                name: workflow.name,
                path: workflow.path,
                state: workflow.state,
                htmlURL: workflow.htmlURL,
                badgeURL: workflow.badgeURL
            )
        }
    }

    func listJobNames(
        repository: ObservedRepository,
        workflow: ActionsWorkflowItem
    ) async throws -> [String] {
        try await client.listWorkflowJobNames(
            repository: gitHubRepository(for: repository),
            workflow: gitHubWorkflow(from: workflow),
            runSampleLimit: 5
        )
    }

    func loadInsights(
        repository: ObservedRepository,
        workflow: ActionsWorkflowItem,
        jobName: String?,
        period: ActionsInsightsPeriod,
        now: Date
    ) async throws -> ActionsInsightsDashboard {
        let dashboard = try await client.loadActionsInsights(
            repository: gitHubRepository(for: repository),
            workflow: gitHubWorkflow(from: workflow),
            jobName: jobName,
            period: period.gitHubPeriod,
            maximumWorkflowRunCount: 1_000,
            maximumJobPageCount: 10,
            calendar: .current,
            asOf: now
        )
        return ActionsInsightsDashboard(
            dateInterval: dashboard.dateInterval,
            summary: ActionsInsightsSummary(
                totalCount: dashboard.summary.totalCount,
                successCount: dashboard.summary.successCount,
                failureCount: dashboard.summary.failureCount,
                averageDurationSeconds: dashboard.summary.averageDurationSeconds
            ),
            dataPoints: dashboard.dataPoints.map { point in
                ActionsInsightsDataPoint(
                    date: point.date,
                    successCount: point.successCount,
                    failureCount: point.failureCount,
                    averageDurationSeconds: point.averageDurationSeconds
                )
            },
            isWorkflowRunResultCapped: dashboard.isWorkflowRunResultCapped,
            isJobResultCapped: dashboard.isJobResultCapped
        )
    }

    private func gitHubRepository(for repository: ObservedRepository) throws -> GitHubRepository {
        guard let address = repository.gitHubRepository else {
            throw InvalidRepositoryError(name: repository.fullName)
        }
        return address
    }

    private func gitHubWorkflow(from workflow: ActionsWorkflowItem) -> GitHubCoreModels.ActionsWorkflowItem {
        GitHubCoreModels.ActionsWorkflowItem(
            id: workflow.id,
            name: workflow.name,
            path: workflow.path,
            state: workflow.state,
            htmlURL: workflow.htmlURL,
            badgeURL: workflow.badgeURL
        )
    }

    struct InvalidRepositoryError: LocalizedError {
        let name: String

        var errorDescription: String? { "Invalid GitHub repository: \(name)." }
    }
}

private extension ActionsInsightsPeriod {
    var gitHubPeriod: GitHubCoreModels.ActionsInsightsPeriod {
        switch self {
        case .previousMonth: .previousMonth
        case .last7Days: .last7Days
        case .last30Days: .last30Days
        case .last90Days: .last90Days
        }
    }
}
