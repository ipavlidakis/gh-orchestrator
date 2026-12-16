import GitHubCoreModels
import Foundation

extension GitHubClient {
    /// Requests a rerun of a job identified by its GitHub Actions job ID.
    ///
    /// Returns when GitHub accepts the request. Throws `ActionsJobRetryError` if the request fails.
    /// Task cancellation propagates.
    public func rerunWorkflowJob(
        repository: GitHubRepository,
        jobID: Int
    ) async throws {
        try await rerunWorkflowJob(using: api, repository: repository, jobID: jobID)
    }

    func rerunWorkflowJob(using client: URLSessionGitHubAPIClient, repository: GitHubRepository, jobID: Int) async throws {
        do {
            try await client.rerunWorkflowJob(
                repository: repository,
                jobID: jobID
            )
        } catch is CancellationError {
            throw CancellationError()
        } catch let error as GitHubAPIClientError {
            throw ActionsJobRetryError.rerunFailed(
                repository: repository,
                jobID: jobID,
                message: retryFailureMessage(for: error),
                underlying: error
            )
        } catch {
            throw ActionsJobRetryError.rerunFailed(
                repository: repository,
                jobID: jobID,
                message: error.localizedDescription
            )
        }
    }

    private func retryFailureMessage(for error: GitHubAPIClientError) -> String {
        switch error {
        case .missingSession:
            return "No GitHub session is available. Sign in again and retry."
        case .requestFailed(statusCode: 401, _):
            return "GitHub rejected the retry request. Sign in again and retry."
        case .requestFailed(statusCode: 403, let message):
            let detail = message.trimmingCharacters(in: .whitespacesAndNewlines)
            let reason = detail.isEmpty ? "" : " GitHub said: \(detail)"
            return "GitHub denied the retry request.\(reason) Jobs can only be re-run after the whole workflow run finishes, and the signed-in account needs write access (and organization approval for this app)."
        case .transportFailed, .invalidResponse:
            return ActionsCheckError.retryUnconfirmed.localizedDescription
        case .requestFailed(let statusCode, _) where (500...599).contains(statusCode):
            return ActionsCheckError.retryUnconfirmed.localizedDescription
        default:
            return error.displayMessage
        }
    }
}
