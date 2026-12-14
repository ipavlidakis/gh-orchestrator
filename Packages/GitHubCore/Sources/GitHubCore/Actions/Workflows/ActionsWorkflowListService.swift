import Foundation

/// Lists the GitHub Actions workflow definitions visible to the current session.
public struct ActionsWorkflowListService: Sendable {
    private let client: any GitHubAPIClient

    init(client: any GitHubAPIClient) {
        self.client = client
    }

    /// Fetches workflows for a repository and sorts them by display name.
    ///
    /// Blank names are omitted and names are deduplicated case-insensitively. Task cancellation propagates.
    public func listWorkflows(repository: GitHubRepository) async throws -> [ActionsWorkflowItem] {
        do {
            let response: WorkflowsResponse = try await client.get(
                "/repos/\(repository.fullName)/actions/workflows"
            )

            return deduplicatedWorkflowItems(
                response.workflows.compactMap { workflow in
                    let name = workflow.name.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !name.isEmpty else {
                        return nil
                    }

                    return ActionsWorkflowItem(
                        id: workflow.id,
                        name: name,
                        path: workflow.path,
                        state: workflow.state,
                        htmlURL: workflow.htmlURL,
                        badgeURL: workflow.badgeURL
                    )
                }
            )
        } catch is CancellationError {
            throw CancellationError()
        } catch let error as GitHubAPIClientError {
            switch error {
            case .invalidResponse(let message):
                throw ActionsWorkflowListError.invalidResponse(
                    repository: repository,
                    message: message
                )
            default:
                throw ActionsWorkflowListError.requestFailed(
                    repository: repository,
                    message: error.displayMessage,
                    underlying: error
                )
            }
        } catch {
            throw ActionsWorkflowListError.requestFailed(
                repository: repository,
                message: error.localizedDescription
            )
        }
    }

    private func deduplicatedWorkflowItems(_ workflows: [ActionsWorkflowItem]) -> [ActionsWorkflowItem] {
        var seenNames = Set<String>()
        var deduplicatedWorkflows: [ActionsWorkflowItem] = []

        for workflow in workflows.sorted(by: { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }) {
            let normalizedName = workflow.name.lowercased()
            if seenNames.insert(normalizedName).inserted {
                deduplicatedWorkflows.append(workflow)
            }
        }

        return deduplicatedWorkflows
    }

    private struct WorkflowsResponse: Decodable {
        let workflows: [WorkflowDTO]

        struct WorkflowDTO: Decodable {
            let id: Int
            let name: String
            let path: String
            let state: String
            let htmlURL: URL?
            let badgeURL: URL?

            enum CodingKeys: String, CodingKey {
                case id
                case name
                case path
                case state
                case htmlURL = "html_url"
                case badgeURL = "badge_url"
            }
        }
    }
}
