import Foundation

public enum ActionsJobRetryError: Error, Equatable, Sendable {
    case rerunFailed(repository: GitHubRepository, jobID: Int, message: String, underlying: GitHubAPIClientError? = nil)
}

extension ActionsJobRetryError: LocalizedError {
    public var errorDescription: String? {
        switch self {
        case .rerunFailed(let repository, _, let message, _):
            return "Failed to retry Actions job for \(repository.fullName): \(message)"
        }
    }
}

public struct ActionsJobRetryService: Sendable {
    private let client: any GitHubAPIClient

    init(client: any GitHubAPIClient) {
        self.client = client
    }

    public func rerunJob(
        repository: GitHubRepository,
        jobID: Int
    ) async throws {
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
    default:
        return error.displayMessage
    }
}
