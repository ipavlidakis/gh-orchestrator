import Foundation

struct ActionsInsightsJobBatchLoader {
    let client: URLSessionGitHubAPIClient

    /// Returns check runs for a batch of GitHub workflow run node IDs.
    func load(nodeIDs: [String]) async throws -> [ActionsInsightsJobResult] {
        let response: Response = try await client.graphQL(
            query: query,
            variables: Variables(ids: nodeIDs)
        )

        guard response.nodes.count == nodeIDs.count else {
            throw GitHubAPIClientError.invalidResponse(
                message: "GitHub returned \(response.nodes.count) workflow runs for \(nodeIDs.count) requested."
            )
        }

        return response.nodes.map { node in
            let checkRuns = node?.checkSuite?.checkRuns
            let nodes = checkRuns?.nodes?.compactMap { $0 } ?? []
            let jobs = nodes.map { checkRun in
                ActionsInsightsJobResult.Job(
                    name: checkRun.name,
                    record: ActionsInsightsRecord(
                        status: checkRun.status,
                        conclusion: checkRun.conclusion,
                        startedAt: checkRun.startedAt,
                        completedAt: checkRun.completedAt
                    )
                )
            }

            return ActionsInsightsJobResult(jobs: jobs, isCapped: (checkRuns?.totalCount ?? nodes.count) > nodes.count)
        }
    }

    private let query = """
    query($ids: [ID!]!) {
      nodes(ids: $ids) {
        ... on WorkflowRun {
          checkSuite {
            checkRuns(first: 100) {
              totalCount
              nodes {
                name
                status
                conclusion
                startedAt
                completedAt
              }
            }
          }
        }
      }
    }
    """

    private struct Variables: Encodable, Sendable {
        let ids: [String]
    }

    private struct Response: Decodable, Sendable {
        let nodes: [Node?]

        struct Node: Decodable, Sendable {
            let checkSuite: CheckSuite?
        }

        struct CheckSuite: Decodable, Sendable {
            let checkRuns: CheckRuns?
        }

        struct CheckRuns: Decodable, Sendable {
            let totalCount: Int?
            let nodes: [CheckRun?]?
        }

        struct CheckRun: Decodable, Sendable {
            let name: String
            let status: String
            let conclusion: String?
            let startedAt: Date?
            let completedAt: Date?
        }
    }
}
