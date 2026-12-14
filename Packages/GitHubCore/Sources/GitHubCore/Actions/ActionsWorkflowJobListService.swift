import Foundation

public enum ActionsWorkflowJobListError: Error, Equatable, Sendable {
    case requestFailed(repository: GitHubRepository, workflowName: String, message: String, underlying: GitHubAPIClientError? = nil)
    case invalidResponse(repository: GitHubRepository, workflowName: String, message: String)
}

extension ActionsWorkflowJobListError: LocalizedError {
    public var errorDescription: String? {
        switch self {
        case .requestFailed(let repository, let workflowName, let message, _):
            return "Failed to load Actions jobs for \(workflowName) in \(repository.fullName): \(message)"
        case .invalidResponse(let repository, let workflowName, let message):
            return "Received an invalid Actions jobs response for \(workflowName) in \(repository.fullName): \(message)"
        }
    }
}

public struct ActionsWorkflowJobListService: Sendable {
    private let client: any GitHubAPIClient
    private let runSampleLimit: Int

    init(
        client: any GitHubAPIClient,
        runSampleLimit: Int
    ) {
        self.client = client
        self.runSampleLimit = max(runSampleLimit, 1)
    }

    public func listJobNames(
        repository: GitHubRepository,
        workflow: ActionsWorkflowItem
    ) async throws -> [String] {
        do {
            let runsResponse: ActionsWorkflowRunsResponseDTO = try await client.get(
                "/repos/\(repository.fullName)/actions/workflows/\(workflow.id)/runs"
            )

            let runIDs = runsResponse.workflowRuns.prefix(runSampleLimit).map(\.id)
            let jobNamesByRun = try await BoundedConcurrency.map(runIDs) { runID in
                try await client.workflowRunJobs(repository: repository, runID: runID).map(\.name)
            }

            return normalizedJobNames(jobNamesByRun.flatMap { $0 })
        } catch is CancellationError {
            throw CancellationError()
        } catch let error as GitHubAPIClientError {
            switch error {
            case .invalidResponse(let message):
                throw ActionsWorkflowJobListError.invalidResponse(
                    repository: repository,
                    workflowName: workflow.name,
                    message: message
                )
            default:
                throw ActionsWorkflowJobListError.requestFailed(
                    repository: repository,
                    workflowName: workflow.name,
                    message: error.displayMessage,
                    underlying: error
                )
            }
        } catch let error as ActionsWorkflowJobListError {
            throw error
        } catch {
            throw ActionsWorkflowJobListError.requestFailed(
                repository: repository,
                workflowName: workflow.name,
                message: error.localizedDescription
            )
        }
    }

    private func normalizedJobNames(_ jobNames: [String]) -> [String] {
        var displayNamesByNormalizedName: [String: String] = [:]

        for jobName in jobNames {
            let trimmedName = jobName.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmedName.isEmpty else {
                continue
            }

            let normalizedName = trimmedName.lowercased()
            displayNamesByNormalizedName[normalizedName] = displayNamesByNormalizedName[normalizedName] ?? trimmedName
        }

        return displayNamesByNormalizedName.values.sorted {
            $0.localizedCaseInsensitiveCompare($1) == .orderedAscending
        }
    }
}
