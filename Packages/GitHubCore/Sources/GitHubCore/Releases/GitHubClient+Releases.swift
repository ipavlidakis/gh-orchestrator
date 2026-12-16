import GitHubCoreModels
public extension GitHubClient {
    /// Reads the latest public release without consulting the configured credential source.
    func latestPublicRelease(in repository: GitHubRepository) async throws -> GitHubRelease {
        try await api.getPublic("/repos/\(repository.fullName)/releases/latest", operation: "latestPublicRelease")
    }
}
