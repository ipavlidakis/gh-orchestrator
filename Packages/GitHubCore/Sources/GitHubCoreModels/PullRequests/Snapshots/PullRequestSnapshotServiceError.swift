import Foundation

/// An error loading or interpreting GitHub pull request search results.
public enum PullRequestSnapshotServiceError: LocalizedError, Equatable, Sendable {
    /// A request failed or the category exceeded GitHub's search limit.
    case requestFailed(message: String, underlying: GitHubAPIClientError? = nil)
    /// GitHub omitted required pull request data or returned invalid pagination metadata.
    case invalidResponse(message: String)

    /// A description for display to the caller.
    public var errorDescription: String? {
        switch self {
        case .requestFailed(let message, _):
            return "Failed to load pull requests: \(message)"
        case .invalidResponse(let message):
            return "Received an invalid pull request response: \(message)"
        }
    }
}
