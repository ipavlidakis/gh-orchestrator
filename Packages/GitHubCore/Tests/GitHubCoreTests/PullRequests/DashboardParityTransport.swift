import Foundation
#if canImport(CryptoKit)
import CryptoKit
#endif
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import GitHubCore
import Testing

actor DashboardParityTransport: GitHubHTTPTransport {
    private let bodies: [String: Data]
    private var replies: [DashboardParityFixture.Reply] = []
    private var calls: [Call] = []
    private var holdResponse = false
    private var heldResponse: CheckedContinuation<Void, Never>?

    init(bodies: [String: Data]) {
        self.bodies = bodies
    }

    func begin(_ step: DashboardParityFixture.Step) {
        replies = step.replies
        calls = []
        holdResponse = step.during != nil
    }

    var isHoldingResponse: Bool { heldResponse != nil }

    func releaseResponse() {
        holdResponse = false
        heldResponse?.resume()
        heldResponse = nil
    }

    func finish() -> [Call] {
        #expect(replies.isEmpty, "Unused responses: \(replies.map(\.body))")
        return calls
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        let url = try #require(request.url)
        try #require(url.scheme == "https" && url.host == "api.example.test" && url.port == nil)
        let method = try #require(request.httpMethod)
        let target = url.path + (url.query.map { "?\($0)" } ?? "")
        let index = try #require(
            replies.firstIndex { $0.matches(method: method, target: target) },
            "Unexpected fixture request: \(method) \(target)"
        )
        let reply = replies.remove(at: index)
        let data = try #require(bodies[reply.body], "Missing fixture response \(reply.body)")
        var headers = reply.quota.headers
        headers["Retry-After"] = reply.retryAfterSeconds.map(String.init)
        let response = try #require(HTTPURLResponse(url: url, statusCode: reply.status, httpVersion: nil, headerFields: headers))
        let payload = try request.httpBody.map { try JSONDecoder().decode(GraphQLRequest.self, from: $0) }
        calls.append(try Call(
            method: method, target: target, status: response.statusCode, decodedResponseBytes: data.count,
            quota: DashboardParityFixture.Quota(response: response), query: payload?.query, variables: payload?.variables,
            wire: wireDigests(request: request.httpBody, response: data)
        ))

        // The adapter explicitly releases this reply even if the caller cancelled.
        if holdResponse {
            try #require(heldResponse == nil, "More than one request reached the response gate")
            await withCheckedContinuation { heldResponse = $0 }
        }
        return (data, response)
    }

    struct Call: Encodable, Sendable {
        let method: String
        let target: String
        let status: Int
        let decodedResponseBytes: Int
        let quota: DashboardParityFixture.Quota
        let query: String?
        let variables: [String: Variable]?
        let wire: WireDigests?

        private enum CodingKeys: String, CodingKey {
            case method, target, status, decodedResponseBytes, quota, query, variables
        }
    }

    struct WireDigests: Encodable, Sendable {
        let requestSHA256: String
        let responseSHA256: String
    }

    private func wireDigests(request: Data?, response: Data) -> WireDigests? {
        #if canImport(CryptoKit)
        guard let request else { return nil }
        func digest(_ data: Data) -> String {
            SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
        }
        return WireDigests(requestSHA256: digest(request), responseSHA256: digest(response))
        #else
        return nil
        #endif
    }

    private struct GraphQLRequest: Decodable {
        let query: String
        let variables: [String: Variable]
    }

    enum Variable: Codable, Sendable {
        case string(String)
        case integer(Int)
        case null

        init(from decoder: any Decoder) throws {
            let value = try decoder.singleValueContainer()
            if value.decodeNil() {
                self = .null
            } else if let integer = try? value.decode(Int.self) {
                self = .integer(integer)
            } else {
                self = .string(try value.decode(String.self))
            }
        }

        func encode(to encoder: any Encoder) throws {
            var value = encoder.singleValueContainer()
            switch self {
            case .string(let string): try value.encode(string)
            case .integer(let integer): try value.encode(integer)
            case .null: try value.encodeNil()
            }
        }
    }
}
