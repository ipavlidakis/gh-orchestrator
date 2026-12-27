import Foundation
import XCTest
@testable import GHOrchestratorCore

final class GitHubSessionTests: XCTestCase {
    func testSessionRoundTripsThroughJSONCoding() throws {
        let session = GitHubSession(
            accessToken: "access-token",
            tokenType: "bearer",
            scopes: ["repo"],
            refreshToken: "refresh-token",
            accessTokenExpirationDate: Date(timeIntervalSince1970: 100),
            refreshTokenExpirationDate: Date(timeIntervalSince1970: 200),
            username: "octocat"
        )

        let encoder = JSONEncoder()
        let decoder = JSONDecoder()
        let data = try encoder.encode(session)
        let decoded = try decoder.decode(GitHubSession.self, from: data)

        XCTAssertEqual(decoded, session)
    }
}
