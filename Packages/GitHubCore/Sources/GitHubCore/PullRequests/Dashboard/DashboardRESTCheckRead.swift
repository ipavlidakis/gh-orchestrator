import GitHubCoreModels
import Foundation

struct DashboardRESTCheckRead {
    let client: URLSessionGitHubAPIClient
    let address: PullRequestAddress
    let head: String
    let limit: Int

    func load() async throws -> Contexts? {
        let repositoryPath = "/repos/\(address.repository.fullName)"
        let commitPath = "\(repositoryPath)/commits/\(head)"
        async let checkResponse: CheckRuns? = supportedRead(
            "\(commitPath)/check-runs?per_page=\(limit)", operation: "dashboardCheckRuns"
        )
        async let statusResponse: CommitStatuses? = supportedRead(
            "\(commitPath)/status?per_page=\(limit)", operation: "dashboardCommitStatuses"
        )
        let (checkResult, statusResult) = try await (checkResponse, statusResponse)
        guard let checkRuns = checkResult, let statuses = statusResult,
              statuses.sha == head, checkRuns.checkRuns.allSatisfy({ $0.headSHA == head }) else { return nil }

        let checks = Array(checkRuns.checkRuns.prefix(limit))
        let actions = checks.filter { $0.app?.slug == "github-actions" }
        var metadata: [Int: ActionsWorkflowRunsResponseDTO.WorkflowRunDTO] = [:]
        if !actions.isEmpty {
            let ids = Set(actions.compactMap { $0.workflowID(in: address.repository) })
            guard actions.allSatisfy({ $0.workflowID(in: address.repository) != nil }),
                  let runs: ActionsWorkflowRunsResponseDTO = try await supportedRead(
                    "\(repositoryPath)/actions/runs?head_sha=\(head)&per_page=100", operation: "dashboardWorkflowRuns"
                  ) else { return nil }
            for run in runs.workflowRuns where ids.contains(run.id) {
                metadata[run.id] = run
            }
            guard ids.allSatisfy({ metadata[$0]?.status != nil }) else { return nil }
        }

        return Contexts(
            checkRuns: checks.map { check in
                let workflow = check.workflowID(in: address.repository).flatMap { metadata[$0] }
                return CheckRunSnapshot(
                    name: check.name, status: check.status, conclusion: check.conclusion,
                    detailsURL: check.detailsURL, completedAt: check.completedAt,
                    appName: check.app?.name, appSlug: check.app?.slug,
                    workflowRun: workflow.map {
                        WorkflowRunReferenceSnapshot(id: $0.id, url: $0.htmlURL, workflowName: $0.name)
                    }
                )
            },
            statusContexts: statuses.statuses.prefix(limit).map {
                StatusContextSnapshot(context: $0.context, state: $0.state, targetURL: $0.targetURL, description: $0.description)
            },
            workflowMetadata: metadata
        )
    }

    private func supportedRead<Response: Decodable>(_ path: String, operation: String) async throws -> Response? {
        do {
            return try await client.get(path, operation: operation)
        } catch GitHubAPIClientError.requestFailed(let status, _) where [403, 404, 405, 501].contains(status) {
            // The read policy handles throttles before classifying a permission response.
            return nil
        }
    }

    struct Contexts {
        let checkRuns: [CheckRunSnapshot]
        let statusContexts: [StatusContextSnapshot]
        let workflowMetadata: [Int: ActionsWorkflowRunsResponseDTO.WorkflowRunDTO]

        var isEmpty: Bool { checkRuns.isEmpty && statusContexts.isEmpty }
    }

    private struct CheckRuns: Decodable {
        let checkRuns: [CheckRun]

        enum CodingKeys: String, CodingKey { case checkRuns = "check_runs" }
    }

    private struct CheckRun: Decodable {
        let name: String
        let status: String
        let conclusion: String?
        let detailsURL: URL?
        let completedAt: Date?
        let headSHA: String
        let app: PullRequestSearchResponseDTO.AppDTO?

        enum CodingKeys: String, CodingKey {
            case name, status, conclusion, app
            case detailsURL = "details_url"
            case completedAt = "completed_at"
            case headSHA = "head_sha"
        }

        func workflowID(in repository: GitHubRepository) -> Int? {
            guard app?.slug == "github-actions", let detailsURL else { return nil }
            let parts = detailsURL.path.split(separator: "/")
            guard parts.count >= 5, parts[2] == "actions", parts[3] == "runs",
                  "\(parts[0])/\(parts[1])".lowercased() == repository.normalizedLookupKey,
                  let id = Int(parts[4]), id > 0 else { return nil }
            return id
        }
    }

    private struct CommitStatuses: Decodable {
        let sha: String
        let statuses: [Status]

        struct Status: Decodable {
            let context: String
            let state: String
            let targetURL: URL?
            let description: String?

            enum CodingKeys: String, CodingKey {
                case context, state, description
                case targetURL = "target_url"
            }
        }
    }
}
