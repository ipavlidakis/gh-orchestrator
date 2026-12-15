import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import GitHubCore
import Testing

actor BackendReadPolicyParityTransport: GitHubHTTPTransport {
    private let fixture: BackendReadPolicyParityFixture
    private let clock: GitHubReadFixture.Clock
    private var step: BackendReadPolicyParityFixture.Step?
    private var calls: [Call] = []

    init(fixture: BackendReadPolicyParityFixture, clock: GitHubReadFixture.Clock) {
        self.fixture = fixture
        self.clock = clock
    }

    func begin(_ step: BackendReadPolicyParityFixture.Step) {
        self.step = step
        calls = []
    }

    func finish() throws -> [Call] {
        let step = try #require(step)
        try #require(calls.count == step.replies.count, "Unused responses in \(step.id)")
        return calls
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        let step = try #require(step)
        let url = try #require(request.url)
        let target = url.path + (url.query.map { "?\($0)" } ?? "")
        let method = try #require(request.httpMethod)
        let scheme = try #require(url.scheme)
        let host = try #require(url.host)
        try #require(scheme == fixture.origin.scheme && host == fixture.origin.host && url.port == nil)
        try #require(method == step.method && target == step.target && calls.count < step.replies.count,
                     "Unexpected fixture request: \(method) \(target) during \(step.id)")

        let reply = try #require(fixture.responses[step.replies[calls.count].response])
        let data = Data(reply.body.utf8)
        let response = try #require(HTTPURLResponse(
            url: url, statusCode: reply.status, httpVersion: nil, headerFields: reply.headers
        ))
        let publicAccess = request.value(forHTTPHeaderField: "Authorization") == nil
        let validators = ["if-none-match", "if-modified-since"].reduce(into: [String: String]()) { fields, name in
            fields[name] = request.value(forHTTPHeaderField: name)
        }
        let graphQL = try request.httpBody.map {
            try JSONDecoder().decode(BackendReadPolicyParityFixture.GraphQL.self, from: $0)
        }

        calls.append(Call(
            atMs: Int((clock.now().timeIntervalSince1970 * 1_000).rounded()), origin: "\(scheme)://\(host)",
            scope: publicAccess ? "publicAccess" : "authenticated", method: method, target: target,
            validators: validators, graphQL: graphQL, status: response.statusCode,
            decodedResponseBytes: data.count, responseBodyBase64: data.base64EncodedString(),
            quota: try Quota(response: response)
        ))
        return (data, response)
    }

    struct Call: Encodable, Sendable {
        let atMs: Int
        let origin: String
        let scope: String
        let method: String
        let target: String
        let validators: [String: String]
        let graphQL: BackendReadPolicyParityFixture.GraphQL?
        let status: Int
        let decodedResponseBytes: Int
        let responseBodyBase64: String
        let quota: Quota
    }

    struct Quota: Encodable, Sendable {
        let resource: String?
        let used: Int?
        let remaining: Int?
        let limit: Int?
        let reset: Int?

        init(response: HTTPURLResponse) throws {
            func number(_ name: String) throws -> Int? {
                guard let value = response.value(forHTTPHeaderField: "X-RateLimit-\(name)") else { return nil }
                let parsed: Int = try #require(Int(value))
                return parsed
            }
            resource = response.value(forHTTPHeaderField: "X-RateLimit-Resource")
            used = try number("Used")
            remaining = try number("Remaining")
            limit = try number("Limit")
            reset = try number("Reset")
        }
    }
}
