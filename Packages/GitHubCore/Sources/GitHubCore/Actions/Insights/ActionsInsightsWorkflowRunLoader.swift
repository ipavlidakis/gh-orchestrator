import GitHubCoreModels
import Foundation

struct ActionsInsightsWorkflowRunLoader {
    let client: URLSessionGitHubAPIClient
    let maximumWorkflowRunCount: Int

    private let perPage = 100

    func load(
        repository: GitHubRepository,
        workflow: ActionsWorkflowItem,
        dateInterval: DateInterval
    ) async throws -> (runs: [Run], isCapped: Bool) {
        let maximumPages = max(Int(ceil(Double(maximumWorkflowRunCount) / Double(perPage))), 1)
        let first = try await fetchWorkflowRunPage(
            repository: repository,
            workflow: workflow,
            dateInterval: dateInterval,
            page: 1
        )
        var runs = first.workflowRuns
        var totalCount = first.totalCount

        if first.workflowRuns.count == perPage, maximumPages > 1 {
            if let total = first.totalCount {
                // total_count is known after page 1, so the remaining pages can load concurrently.
                let lastPage = min(maximumPages, Int(ceil(Double(total) / Double(perPage))))
                if lastPage >= 2 {
                    let pages = try await BoundedConcurrency().map(Array(2...lastPage)) { page in
                        try await self.fetchWorkflowRunPage(
                            repository: repository,
                            workflow: workflow,
                            dateInterval: dateInterval,
                            page: page
                        )
                    }
                    runs.append(contentsOf: pages.flatMap(\.workflowRuns))
                }
            } else {
                var page = 2
                while page <= maximumPages {
                    let response = try await fetchWorkflowRunPage(
                        repository: repository,
                        workflow: workflow,
                        dateInterval: dateInterval,
                        page: page
                    )
                    totalCount = response.totalCount ?? totalCount
                    runs.append(contentsOf: response.workflowRuns)

                    guard response.workflowRuns.count == perPage else {
                        break
                    }

                    page += 1
                }
            }
        }

        if runs.count > maximumWorkflowRunCount {
            runs = Array(runs.prefix(maximumWorkflowRunCount))
        }

        return (runs.compactMap(Run.init(dto:)), (totalCount ?? runs.count) > runs.count)
    }

    private func fetchWorkflowRunPage(
        repository: GitHubRepository,
        workflow: ActionsWorkflowItem,
        dateInterval: DateInterval,
        page: Int
    ) async throws -> ActionsWorkflowRunsResponseDTO {
        try await client.get(
            pathWithQuery(
                path: "/repos/\(repository.fullName)/actions/workflows/\(workflow.id)/runs",
                queryItems: [
                    URLQueryItem(name: "per_page", value: "\(perPage)"),
                    URLQueryItem(name: "page", value: "\(page)"),
                    URLQueryItem(name: "created", value: createdFilter(for: dateInterval))
                ]
            ),
            operation: "listWorkflowRuns"
        )
    }

    private func pathWithQuery(
        path: String,
        queryItems: [URLQueryItem]
    ) -> String {
        var components = URLComponents()
        components.queryItems = queryItems
        guard let query = components.percentEncodedQuery, !query.isEmpty else {
            return path
        }

        return "\(path)?\(query)"
    }

    private func createdFilter(for dateInterval: DateInterval) -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime]
        return "\(formatter.string(from: dateInterval.start))..\(formatter.string(from: dateInterval.end))"
    }

    struct Run: Sendable {
        let id: Int
        let nodeID: String?
        let record: ActionsInsightsRecord

        init?(dto: ActionsWorkflowRunsResponseDTO.WorkflowRunDTO) {
            guard
                dto.status == "completed",
                let conclusion = dto.conclusion?.trimmingCharacters(in: .whitespacesAndNewlines),
                !conclusion.isEmpty,
                let completedAt = dto.updatedAt
            else {
                return nil
            }

            self.id = dto.id
            self.nodeID = dto.nodeID
            self.record = ActionsInsightsRecord(
                conclusion: conclusion,
                completedAt: completedAt,
                startedAt: dto.runStartedAt ?? dto.createdAt
            )
        }
    }
}
