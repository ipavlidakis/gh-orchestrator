import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import GitHubCore

struct ActionsTestSupport: Sendable {
    let repository = GitHubRepository(owner: "cli", name: "cli")!

    func makeClient(
        transport: any GitHubHTTPTransport,
        credentials: any GitHubCredentialSource = ActionsTestCredentialSource(),
        now: @escaping @Sendable () -> Date = { Date(timeIntervalSince1970: 0) }
    ) -> GitHubClient {
        GitHubClient(
            transport: transport,
            credentialSource: credentials,
            apiBaseURL: URL(string: "https://actions-api.example.test")!,
            graphQLURL: URL(string: "https://actions-api.example.test/graphql")!,
            now: now
        )
    }

    struct ActionsTestCredentialSource: GitHubCredentialSource {
        func loadSession() throws -> GitHubSession? {
            GitHubSession(accessToken: "test-token", tokenType: "bearer")
        }
    }

    func httpResponse(url: String, statusCode: Int) -> HTTPURLResponse {
        HTTPURLResponse(
            url: URL(string: url)!,
            statusCode: statusCode,
            httpVersion: nil,
            headerFields: nil
        )!
    }

    func fixture(named name: String) -> Data {
        let bundle = Bundle.module
        let url = bundle.url(forResource: name, withExtension: "json", subdirectory: "Fixtures/Actions")
            ?? bundle.url(forResource: name, withExtension: "json")
        guard let url, let data = try? Data(contentsOf: url) else {
            fatalError("Missing Actions fixture \(name).json")
        }
        return data
    }
}
