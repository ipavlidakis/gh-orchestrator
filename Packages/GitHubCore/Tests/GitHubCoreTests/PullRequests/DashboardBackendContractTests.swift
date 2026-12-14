import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import GitHubCore
import Testing

struct DashboardBackendContractTests {
    @Test
    func independentBackendReturnsEmptyAndPopulatedListings() async throws {
        let adapter = IndependentDashboard()
        let backend: any DashboardBackend = adapter

        let empty = try await backend.loadDashboard(.init(category: .observedRepositories([]), pageSize: 10))
        #expect(empty == DashboardListing(rows: [], accessWarnings: []))

        let result = try await backend.loadDashboard(.init(category: .authored, pageSize: 10))
        let row = try #require(result.rows.first)
        #expect(row.id == "fixture/project#42")
        #expect(row.checkRollupState == .unavailable)
        #expect(row.revision.headOID == String(repeating: "a", count: 40))
        #expect(result.accessWarnings == [
            DashboardAccessWarning(
                scope: .field(page: 0, index: 0, address: row.revision.address, field: .checkVerdict),
                message: "Checks restricted"
            ),
            DashboardAccessWarning(scope: .searchRow(page: 0, index: 1), message: "Row restricted"),
        ])
        #expect(adapter.issuer.owns(row.revision))
        let otherIssuer = DashboardRevisionReference.Issuer()
        let sameMetadata = otherIssuer.issue(address: row.revision.address, headOID: row.revision.headOID)
        #expect(!otherIssuer.owns(row.revision))
        #expect(sameMetadata != row.revision)
    }

    @Test
    func gitHubClientRejectsIndependentReferenceBeforeReadingCredentialsOrSendingARequest() async throws {
        let result = try await IndependentDashboard().loadDashboard(.init(category: .authored, pageSize: 10))
        let reference = try #require(result.rows.first?.revision)
        let noGitHubAccess = NoGitHubAccess()
        let client = GitHubClient(
            transport: noGitHubAccess, credentialSource: noGitHubAccess,
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { .now }
        )

        await #expect(throws: DashboardDetailError.changedSession) {
            try await client.rerunDashboardWorkflowJob(for: reference, runID: 99, jobID: 1)
        }
        await #expect(throws: DashboardDetailError.changedSession) {
            _ = try await client.loadActionsCheckDetails(for: reference, target: .run(id: 99))
        }
    }

    private struct IndependentDashboard: DashboardBackend {
        let issuer = DashboardRevisionReference.Issuer()

        func loadDashboard(_ request: DashboardListingRequest) async throws -> DashboardListing {
            try Task.checkCancellation()
            let repository = GitHubRepository(owner: "fixture", name: "project")!
            if case .observedRepositories(let observed) = request.category, !observed.contains(repository) {
                return DashboardListing(rows: [], accessWarnings: [])
            }

            let address = PullRequestAddress(repository: repository, number: 42)!
            let reference = issuer.issue(address: address, headOID: String(repeating: "A", count: 40))
            let row = DashboardListing.Row(
                revision: reference, title: "Independent row", url: URL(string: "https://github.com/fixture/project/pull/42")!,
                isDraft: false, updatedAt: Date(timeIntervalSince1970: 0),
                reviewStatus: .approved, mergeable: .mergeable, checkRollupState: .unavailable
            )
            return DashboardListing(rows: [row], accessWarnings: [
                DashboardAccessWarning(
                    scope: .field(page: 0, index: 0, address: address, field: .checkVerdict), message: "Checks restricted"
                ),
                DashboardAccessWarning(scope: .searchRow(page: 0, index: 1), message: "Row restricted"),
            ])
        }
    }

    private struct NoGitHubAccess: GitHubHTTPTransport, GitHubCredentialSource {
        func loadSession() throws -> GitHubSession? {
            Issue.record("Independent revision resolution consulted GitHub credentials")
            return nil
        }

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            Issue.record("Independent revision resolution sent a GitHub request")
            throw URLError(.unsupportedURL)
        }
    }
}
