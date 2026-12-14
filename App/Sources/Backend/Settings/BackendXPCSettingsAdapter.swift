import Foundation
import GHOrchestratorCore

struct BackendXPCSettingsAdapter: RepositoryListing, ActionsWorkflowListing, ActionsWorkflowJobListing, ActionsInsightsLoading {
    let read: @Sendable (BackendXPCSettingsRead) async throws -> BackendXPCSettingsReadResult

    func listRepositories() async throws -> [ObservedRepository] {
        guard case .repositories(let repositories) = try await read(.repositories) else {
            throw BackendXPCFailure.invalidMessage
        }
        return repositories
    }

    func listWorkflows(repository: ObservedRepository) async throws -> [ActionsWorkflowItem] {
        guard case .workflows(let workflows) = try await read(.workflows(repository)) else {
            throw BackendXPCFailure.invalidMessage
        }
        return workflows
    }

    func listJobNames(repository: ObservedRepository, workflow: ActionsWorkflowItem) async throws -> [String] {
        guard case .jobNames(let names) = try await read(.jobNames(repository, workflow: workflow)) else {
            throw BackendXPCFailure.invalidMessage
        }
        return names
    }

    func loadInsights(
        repository: ObservedRepository, workflow: ActionsWorkflowItem, jobName: String?,
        period: ActionsInsightsPeriod, now: Date
    ) async throws -> ActionsInsightsDashboard {
        guard case .insights(let dashboard) = try await read(.insights(
            repository, workflow: workflow, jobName: jobName, period: period, now: now
        )) else {
            throw BackendXPCFailure.invalidMessage
        }
        return dashboard
    }
}
