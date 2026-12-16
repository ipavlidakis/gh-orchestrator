import GitHubCoreModels
import Foundation

public extension GitHubClient {
    /// Returns the unique job names found in the sampled workflow runs.
    ///
    /// The sample uses the first workflow run page and treats limits below one as one.
    /// Names are trimmed, deduplicated case-insensitively, and sorted for display.
    /// Throws `ActionsWorkflowJobListError` on a failed request or invalid response. Task cancellation propagates.
    func listWorkflowJobNames(
        repository: GitHubRepository,
        workflow: ActionsWorkflowItem,
        runSampleLimit: Int
    ) async throws -> [String] {
        do {
            let client = try await api.pinCredentials().client
            let runsResponse: ActionsWorkflowRunsResponseDTO = try await client.get(
                "/repos/\(repository.fullName)/actions/workflows/\(workflow.id)/runs",
                operation: "listWorkflowRuns"
            )

            let runIDs = runsResponse.workflowRuns.prefix(max(runSampleLimit, 1)).map(\.id)
            let jobs = WorkflowRunJobs(client: client)
            let jobNamesByRun = try await BoundedConcurrency().map(runIDs) { runID in
                try await jobs.load(repository: repository, runID: runID).map(\.name)
            }

            try await client.checkPinnedRead()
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
