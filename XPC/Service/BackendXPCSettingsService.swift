import GitHubCore

struct BackendXPCSettingsService: Sendable {
    private let service: GitHubCoreSettingsService

    init(client: GitHubClient) {
        service = GitHubCoreSettingsService(client: client)
    }

    func read(_ operation: BackendXPCSettingsRead) async throws -> BackendXPCSettingsReadResult {
        do {
            switch operation {
            case .repositories:
                return .repositories(try await service.listRepositories())
            case .repository:
                // Only the Rust runtime checks one repository.
                throw BackendXPCFailure.unavailable
            case .workflows(let repository):
                return .workflows(try await service.listWorkflows(repository: repository))
            case .jobNames(let repository, let workflow):
                return .jobNames(try await service.listJobNames(repository: repository, workflow: workflow))
            case .insights(let repository, let workflow, let jobName, let period, let now):
                return .insights(try await service.loadInsights(
                    repository: repository, workflow: workflow, jobName: jobName, period: period, now: now
                ))
            }
        } catch {
            throw failure(for: error, feature: operation.feature)
        }
    }

    private func failure(for error: any Error, feature: BackendXPCSettingsFailure.Feature) -> any Error {
        let underlying: GitHubAPIClientError?
        switch error {
        case is CancellationError:
            return BackendXPCFailure.cancelled
        case is GitHubCoreSettingsService.InvalidRepositoryError:
            return BackendXPCSettingsFailure(feature: feature, reason: .invalidRepository)
        case ActionsWorkflowListError.invalidResponse, ActionsWorkflowJobListError.invalidResponse, ActionsInsightsError.invalidResponse:
            return BackendXPCSettingsFailure(feature: feature, reason: .invalidResponse)
        case ActionsWorkflowListError.requestFailed(_, _, let cause),
             ActionsWorkflowJobListError.requestFailed(_, _, _, let cause),
             ActionsInsightsError.requestFailed(_, _, _, let cause):
            underlying = cause
        default:
            underlying = error as? GitHubAPIClientError
        }
        if let underlying {
            if let wire = BackendXPCGitHubFailure.shared(underlying) { return wire }
            switch underlying {
            case .requestFailed(let status, _):
                return BackendXPCSettingsFailure(feature: feature, reason: .requestStatus(status))
            case .invalidResponse:
                return BackendXPCSettingsFailure(feature: feature, reason: .invalidResponse)
            default: break
            }
        }
        return BackendXPCSettingsFailure(feature: feature, reason: .unavailable)
    }
}
