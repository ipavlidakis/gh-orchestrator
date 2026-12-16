import GitHubCoreModels
extension NotificationRepositoryReader {
    func workflowFields(first: Int, after: String?) -> String {
        """
        headRefOid
        commits(last: 1) { nodes { commit {
          oid
          checkSuites(first: \(first)\(after.map { ", after: \($0)" } ?? "")) {
            totalCount pageInfo { hasNextPage endCursor }
            nodes { id workflowRun { resourcePath workflow { name } } }
          }
        } } }
        """
    }

    func readWorkflowReferences(_ row: Row) async throws -> [NotificationWorkflowReader.Reference] {
        guard let address = PullRequestAddress(repository: request.repository, number: row.number),
              let head = row.headRefOid, let commit = row.commits?.head, commit.oid == head else {
            throw incompleteNotificationRead()
        }
        guard let first = commit.checkSuites else { return [] }
        let suites = try await first.readAll(identifiedBy: \.id) { cursor in
            let page: WorkflowPage = try await client.fetchPullRequest(
                address, after: cursor, operation: "notificationCheckSuites",
                fields: workflowFields(first: 15, after: "$after")
            )
            guard page.headRefOid == head, let current = page.commits.head,
                  current.oid == head, let checkSuites = current.checkSuites else {
                throw incompleteNotificationRead()
            }
            return checkSuites
        }
        var seen = Set<NotificationWorkflowReader.Reference>()
        return try suites.compactMap { suite in
            guard let workflowRun = suite.workflowRun else { return nil }
            let reference = try NotificationWorkflowReader.Reference(
                resourcePath: workflowRun.resourcePath, workflowName: workflowRun.workflow.name
            )
            return seen.insert(reference).inserted ? reference : nil
        }
    }

    struct CommitNodes: Decodable {
        let nodes: [CommitNode?]?

        var head: Commit? { nodes?.last.flatMap { $0 }?.commit }

        struct CommitNode: Decodable {
            let commit: Commit
        }
    }

    struct Commit: Decodable {
        let oid: String
        let checkSuites: NotificationConnection<Suite>?
    }

    struct Suite: Decodable {
        let id: String
        let workflowRun: WorkflowRun?

        struct WorkflowRun: Decodable {
            let resourcePath: String
            let workflow: Workflow

            struct Workflow: Decodable {
                let name: String
            }
        }
    }

    private struct WorkflowPage: Decodable {
        let headRefOid: String
        let commits: CommitNodes
    }
}
