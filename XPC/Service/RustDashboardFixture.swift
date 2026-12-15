#if RUST_DASHBOARD_FIXTURE
import GitHubCore

/// Projects the synthetic Rust row onto a revision issued by the Swift read policy.
enum RustDashboardFixture {
    private struct Row {
        let number: Int
        let isDraft: Bool
        let title: String
        let head: String
    }

    static func load(_ client: GitHubClient, _ request: DashboardListingRequest) async throws -> DashboardListing {
        try Task.checkCancellation()
        let fixture = try read(request.category)

        // The fixture exercises the host's real credential stamp and lazy detail path.
        // The Rust values and their owned bytes survive this Swift suspension.
        let listing = try await client.loadDashboard(request)
        try Task.checkCancellation()
        guard let host = listing.rows.first(where: { row in
            row.revision.address.repository.normalizedLookupKey == "fixture/project"
                && row.revision.address.number == fixture.number && row.revision.headOID == fixture.head
        }) else { throw BackendXPCFailure.staleReference }
        return DashboardListing(rows: [
            .init(
                revision: host.revision, title: fixture.title, url: host.url, authorLogin: host.authorLogin,
                isDraft: fixture.isDraft, createdAt: host.createdAt, updatedAt: host.updatedAt,
                reviewStatus: host.reviewStatus, mergeable: host.mergeable, checkRollupState: host.checkRollupState
            )
        ], accessWarnings: [])
    }

    private static func read(_ category: DashboardListingRequest.Category) throws -> Row {
        let operation: GHRustDashboardCategory = switch category {
        case .authored: GH_RUST_DASHBOARD_AUTHORED
        case .reviewRequested: GH_RUST_DASHBOARD_REVIEW_REQUESTED
        case .observedRepositories: GH_RUST_DASHBOARD_OBSERVED
        }
        var row = GHRustDashboardRow()
        switch gh_rust_dashboard_fixture_read(operation, &row) {
        case GH_RUST_DASHBOARD_OK:
            guard row.number > 0, row.draft <= 1,
                  let title = copy(row.title, maximum: 256),
                  let head = copy(row.head, maximum: 64) else { throw BackendXPCFailure.invalidMessage }
            return Row(number: Int(row.number), isDraft: row.draft == 1, title: title, head: head)
        case GH_RUST_DASHBOARD_REJECTED: throw BackendXPCFailure.invalidMessage
        case GH_RUST_DASHBOARD_PANICKED: throw BackendXPCFailure.unavailable
        default: throw BackendXPCFailure.invalidMessage
        }
    }

    private static func copy(_ text: GHRustDashboardText, maximum: Int) -> String? {
        guard let bytes = text.bytes, (1...maximum).contains(text.count) else { return nil }
        return String(validating: UnsafeBufferPointer(start: bytes, count: text.count), as: UTF8.self)
    }
}
#endif
