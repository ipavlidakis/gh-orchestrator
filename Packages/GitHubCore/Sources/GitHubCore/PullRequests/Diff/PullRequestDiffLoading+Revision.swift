public extension PullRequestDiffLoading {
    /// Loads the current revision from the first page of the file snapshot.
    func diffRevision(_ address: PullRequestAddress) async throws -> PRDiffRevision {
        try await diffSnapshot(address, after: nil).revision
    }
}
