import Foundation

/// A failure to request a rerun of an Actions job.
public enum ActionsJobRetryError: LocalizedError, Equatable, Sendable {
    /// GitHub could not accept the retry request. A client error is included when available.
    case rerunFailed(repository: GitHubRepository, jobID: Int, message: String, underlying: GitHubAPIClientError? = nil)
    /// A user-facing description of the failed retry.
    public var errorDescription: String? {
        switch self {
        case .rerunFailed(let repository, _, let message, _):
            return "Failed to retry Actions job for \(repository.fullName): \(message)"
        }
    }
}
