import GitHubCoreModels
import Foundation

public extension GitHubClient {
    /// Fetches workflows for a repository and sorts them by display name.
    ///
    /// Blank names are omitted and names are deduplicated case-insensitively.
    /// Throws `ActionsWorkflowListError` on a failed request or invalid response. Task cancellation propagates.
    func listWorkflows(repository: GitHubRepository) async throws -> [ActionsWorkflowItem] {
        do {
            let response: WorkflowsResponse = try await api.get(
                "/repos/\(repository.fullName)/actions/workflows",
                operation: "listWorkflows"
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
