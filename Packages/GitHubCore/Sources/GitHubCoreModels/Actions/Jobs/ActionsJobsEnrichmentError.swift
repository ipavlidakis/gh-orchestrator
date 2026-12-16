import Foundation

/// A workflow job request failure encountered while enriching pull requests.
public enum ActionsJobsEnrichmentError: LocalizedError, Equatable, Sendable {
    /// The run's jobs could not be fetched. A client error is included when available.
    case workflowJobsRequestFailed(repository: GitHubRepository, runID: Int, message: String, underlying: GitHubAPIClientError? = nil)
    /// GitHub returned invalid or incomplete job data for the run.
    case invalidWorkflowJobsResponse(repository: GitHubRepository, runID: Int, message: String)
    /// A user-facing description of the workflow job failure.
    public var errorDescription: String? {
        switch self {
        case .workflowJobsRequestFailed(let repository, _, let message, _):
            return "Failed to load Actions jobs for \(repository.fullName): \(message)"
        case .invalidWorkflowJobsResponse(let repository, _, let message):
            return "Received an invalid Actions jobs response for \(repository.fullName): \(message)"
        }
    }
}
