import GitHubCoreModels
public extension GitHubClient {
    /// Lists the repositories available to the authenticated user across all response pages.
    func listRepositories() async throws -> [GitHubRepository] {
        let client = try await api.pinCredentials().client
        var repositories: [GitHubRepository] = []
        var seenIDs = Set<String>()
        var page = 1
        while true {
            try Task.checkCancellation()
            let response: [RepositoryPayload] = try await client.get(
                "/user/repos?affiliation=owner,collaborator,organization_member&sort=full_name&per_page=100&page=\(page)",
                operation: "listRepositories"
            )
            let previousCount = repositories.count
            for item in response {
                guard let repository = GitHubRepository(rawValue: item.fullName) else {
                    throw GitHubAPIClientError.invalidResponse(message: "GitHub returned an invalid repository name.")
                }
                if seenIDs.insert(repository.normalizedLookupKey).inserted {
                    repositories.append(repository)
                }
            }
            guard response.count == 100 else { break }
            guard repositories.count > previousCount else {
                throw GitHubAPIClientError.invalidResponse(message: "GitHub repeated a repository page.")
            }
            page += 1
        }
        try await client.checkPinnedRead()
        return repositories.sorted { $0.fullName.localizedStandardCompare($1.fullName) == .orderedAscending }
    }

    private struct RepositoryPayload: Decodable {
        let fullName: String

        enum CodingKeys: String, CodingKey {
            case fullName = "full_name"
        }
    }
}
