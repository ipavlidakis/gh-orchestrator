import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import GitHubCore
import Testing

struct DashboardParityFixture: Decodable, Sendable {
    let version: Int
    let clockEpoch: Int
    let detailLimits: DetailLimits
    let scenarios: [Scenario]

    static func load() throws -> (Self, [String: Data]) {
#if RUST_DASHBOARD_FIXTURE
        let path = try #require(ProcessInfo.processInfo.environment["DASHBOARD_PARITY_FIXTURE_PATH"])
        let directory = URL(fileURLWithPath: path, isDirectory: true)
#else
        let directory = try #require(Bundle.module.resourceURL).appendingPathComponent("Fixtures/DashboardParity")
#endif
        let scenarios = try Data(contentsOf: directory.appendingPathComponent("scenarios.json"))
        let fixture = try JSONDecoder().decode(Self.self, from: scenarios)
        try #require(fixture.version == 1)

        let data = try Data(contentsOf: directory.appendingPathComponent("responses.json"))
        let objects = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let responses = try objects.mapValues { try JSONSerialization.data(withJSONObject: $0, options: [.sortedKeys]) }
        return (fixture, responses)
    }

    struct DetailLimits: Decodable, Sendable {
        let threads: Int
        let comments: Int
        let checkContexts: Int
    }

    struct Scenario: Decodable, Sendable {
        enum Category: String, Decodable, Sendable { case authored, reviewRequested, observed }

        let id: String
        let category: Category
        let pageSize: Int
        let repositories: [String]
        let startsSignedOut: Bool?
        let steps: [Step]

        func request() throws -> DashboardListingRequest {
            let category: DashboardListingRequest.Category
            switch self.category {
            case .authored: category = .authored
            case .reviewRequested: category = .reviewRequested
            case .observed:
                category = .observedRepositories(try repositories.map { try #require(GitHubRepository(rawValue: $0)) })
            }
            return DashboardListingRequest(category: category, pageSize: pageSize)
        }
    }

    struct Step: Decodable, Sendable {
        enum Action: String, Decodable, Sendable { case list, comments, checks }
        enum Before: String, Decodable, Sendable { case switchAccount }
        enum During: String, Decodable, Sendable { case cancel, switchAccount }

        let id: String
        let action: Action
        let address: String?
        let before: Before?
        let during: During?
        let replies: [Reply]
    }

    struct Reply: Decodable, Sendable {
        let body: String
        let status: Int
        let quota: Quota
        let retryAfterSeconds: Int?
        let method: String?
        let target: String?

        func matches(method: String, target: String) -> Bool {
            method == (self.method ?? "POST") && target == (self.target ?? "/graphql")
        }
    }

    struct Quota: Codable, Sendable {
        let resource: String
        let used: Int
        let remaining: Int
        let limit: Int
        let reset: Int

        var headers: [String: String] {
            [
                "X-RateLimit-Resource": resource, "X-RateLimit-Used": String(used),
                "X-RateLimit-Remaining": String(remaining), "X-RateLimit-Limit": String(limit),
                "X-RateLimit-Reset": String(reset),
            ]
        }

        init(response: HTTPURLResponse) throws {
            func number(_ name: String) throws -> Int {
                let value = try #require(response.value(forHTTPHeaderField: "X-RateLimit-\(name)"))
                return try #require(Int(value))
            }
            resource = try #require(response.value(forHTTPHeaderField: "X-RateLimit-Resource"))
            used = try number("Used")
            remaining = try number("Remaining")
            limit = try number("Limit")
            reset = try number("Reset")
        }
    }
}
