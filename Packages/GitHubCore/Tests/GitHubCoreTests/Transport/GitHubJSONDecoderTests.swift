import Foundation
@testable import GitHubCore
import Testing

struct GitHubJSONDecoderTests {
    private let decoder = GitHubJSONDecoder()
    private let timestamps = Data("""
        ["2026-01-02T03:04:05Z", "2026-01-02T08:34:05.125+05:30", null,
         "2026-01-01T23:04:05-04:00", "2026-01-02T03:04:05.125Z",
         "2026-01-02T08:34:05+0530", "2026-01-01T23:04:05.125-0400"]
        """.utf8)

    private var expected: [Date?] {
        let whole = Date(timeIntervalSince1970: 1_767_323_045)
        let fractional = whole.addingTimeInterval(0.125)
        return [whole, fractional, nil, whole, fractional, whole, fractional]
    }

    @Test func decodesMixedTimestampFormatsAndOffsets() throws {
        #expect(try decoder.decode([Date?].self, from: timestamps) == expected)
    }

    @Test(arguments: ["[\"2026-01-02T03:04:05Z\",\"invalid\"]", "[7]", "["])
    func mapsMalformedResponsesToInvalidResponse(_ json: String) throws {
        do {
            _ = try decoder.decode([Date].self, from: Data(json.utf8))
            Issue.record("Expected invalidResponse for \(json)")
        } catch GitHubAPIClientError.invalidResponse(let message) {
            #expect(!message.isEmpty)
        }
    }

    @Test func decodesConcurrentResponsesUsingTheSameDecoder() async throws {
        try await withThrowingTaskGroup(of: [Date?].self) { group in
            for _ in 0..<32 {
                group.addTask { try decoder.decode([Date?].self, from: timestamps) }
            }
            for try await dates in group {
                #expect(dates == expected)
            }
        }
    }
}
