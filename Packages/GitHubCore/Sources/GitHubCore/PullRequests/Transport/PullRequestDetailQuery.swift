import GitHubCoreModels
struct PullRequestDetailQuery {
    let address: PullRequestAddress
    let after: String?
    let fields: String

    func fetch<T: Decodable>(using client: any GitHubAPIClient, operation: String) async throws -> T? {
        let cursorDeclaration = fields.contains("$after") ? ", $after: String" : ""
        let result: Result<T> = try await client.graphQL(operation: operation, query: """
        query PRViewer($owner: String!, $name: String!, $number: Int!\(cursorDeclaration)) {
          repository(owner: $owner, name: $name) { pullRequest(number: $number) { \(fields) } }
        }
        """, variables: Variables(owner: address.repository.owner, name: address.repository.name, number: address.number, after: after))
        return result.repository?.pullRequest
    }

    private struct Variables: Encodable {
        let owner: String
        let name: String
        let number: Int
        let after: String?
    }

    private struct Result<T: Decodable>: Decodable {
        let repository: Repository<T>?
    }

    private struct Repository<T: Decodable>: Decodable {
        let pullRequest: T?
    }
}
