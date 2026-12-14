protocol GitHubAPIClient: Sendable {
    func get<Response: Decodable>(_ path: String) async throws -> Response
    func graphQL<Response: Decodable, Variables: Encodable>(
        query: String,
        variables: Variables?
    ) async throws -> Response
    func rerunWorkflowJob(repository: GitHubRepository, jobID: Int) async throws
}
