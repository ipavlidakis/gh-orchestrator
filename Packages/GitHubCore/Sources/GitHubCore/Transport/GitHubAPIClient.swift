import GitHubCoreModels
protocol GitHubAPIClient: Sendable {
    func get<Response: Decodable>(_ path: String, operation: String) async throws -> Response
    func graphQL<Response: Decodable, Variables: Encodable>(
        operation: String,
        query: String,
        variables: Variables?
    ) async throws -> Response
    func rerunWorkflowJob(repository: GitHubRepository, jobID: Int) async throws
}
