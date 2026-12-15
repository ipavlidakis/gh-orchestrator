import Foundation
@testable import GitHubCore

struct BackendReadPolicyParityFixture: Decodable, Sendable {
    let version: Int
    let origin: URL
    let clockEpoch: Int
    let graphQL: GraphQL
    let policies: [String: Policy]
    let responses: [String: Response]
    let scenarios: [Scenario]

    struct Scenario: Decodable, Sendable {
        let id: String
        let policy: String
        let steps: [Step]
    }

    struct Policy: Decodable, Sendable {
        let maximumCachedResponses: Int
        let maximumCachedBytes: Int
        let cacheLifetime: TimeInterval
        let maximumRetryDelay: TimeInterval?

        var domain: GitHubReadPolicy {
            GitHubReadPolicy(
                maximumCachedResponses: maximumCachedResponses, maximumCachedBytes: maximumCachedBytes,
                cacheLifetime: cacheLifetime, maximumRetryDelay: maximumRetryDelay
            )
        }
    }

    struct Step: Decodable, Sendable {
        enum Scope: String, Decodable, Sendable { case authenticated, publicAccess }
        enum Kind: String, Decodable, Sendable { case rest, graphQL }

        let id: String
        let kind: Kind
        let scope: Scope
        let target: String
        let advanceSeconds: Int?
        let invalidateAuthenticated: Bool?
        let replies: [Reply]
        let result: Result

        var method: String { kind == .rest ? "GET" : "POST" }
    }

    struct Reply: Decodable, Sendable {
        let response: String
    }

    struct Response: Decodable, Sendable {
        let status: Int
        let body: String
        let headers: [String: String]?
    }

    struct GraphQL: Codable, Sendable {
        let query: String
        let variables: [String: String]
    }

    struct Result: Codable, Equatable, Sendable {
        let code: String
        var login: String? = nil
        var status: Int? = nil
        var message: String? = nil
        var rateKind: String? = nil
        var resource: String? = nil
        var retryAt: Int? = nil
    }
}
