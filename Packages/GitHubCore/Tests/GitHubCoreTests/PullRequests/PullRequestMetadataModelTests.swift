import Foundation
import GitHubCore
import XCTest

final class PullRequestMetadataModelTests: XCTestCase {
    func testTeamRequestsDecodeGitHubAliasesAndEncodePlainNames() throws {
        let request = try decode(PRReviewRequest.self, """
        {"id":"R2","asCodeOwner":true,"requestedReviewer":{"__typename":"Team","id":"T1","teamName":"Core","slug":"core",
         "teamAvatarUrl":"https://example.test/team","url":"https://example.test/core"}}
        """)
        XCTAssertTrue(request.isTeam)
        XCTAssertEqual(request.asCodeOwner, true)
        XCTAssertEqual(request.team?.name, "Core")
        let data = try JSONEncoder().encode(request)
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let team = try XCTUnwrap(object["requestedReviewer"] as? [String: String])
        XCTAssertEqual(team, ["__typename": "Team", "id": "T1", "name": "Core", "slug": "core",
                              "avatarUrl": "https://example.test/team", "url": "https://example.test/core"])
        XCTAssertEqual(try JSONDecoder().decode(PRReviewRequest.self, from: data), request)
        XCTAssertNil(try decode(PRReviewRequest.self, #"{"id":"R1","requestedReviewer":{"__typename":"Team"}}"#).team)
    }

    func testAConnectionSkipsWithheldNodesAndStillRefusesABrokenOne() throws {
        let page = { (node: String) in
            #"{"nodes":[\#(node),{"id":"U1","login":"octo"}],"pageInfo":{"hasNextPage":false}}"#
        }
        for hidden in ["null", "{}"] {
            XCTAssertEqual(try decode(PRConnection<PRReviewer>.self, page(hidden)).nodes.map(\.id), ["U1"])
        }
        XCTAssertThrowsError(try decode(PRConnection<PRReviewer>.self, page(#"{"id":"U2"}"#)))
    }

    func testRefChangesKeepBothEndsThroughARoundTrip() throws {
        for (ends, before, after) in [
            (#""before":"main","after":"develop""#, "main", "develop"),
            (#""beforeCommit":null,"afterCommit":{"oid":"bbb"}"#, nil, "bbb")
        ] as [(String, String?, String)] {
            let event = try decode(PRActivity.self, """
            {"__typename":"HeadRefForcePushedEvent","id":"E1","createdAt":1200,"actor":{"login":"octo"},\(ends)}
            """)
            XCTAssertEqual(event.before, before)
            XCTAssertEqual(event.after, after)
            XCTAssertEqual(event.author?.login, "octo")
            XCTAssertEqual(try JSONDecoder().decode(PRActivity.self, from: JSONEncoder().encode(event)), event)
        }
    }

    func testAProjectWithoutASingleSelectStatusHasNoField() throws {
        let project = { (field: String) in
            try self.decode(PRProject.self, """
            {"id":"P1","title":"Roadmap","url":"https://example.test/p","closed":false,"viewerCanUpdate":true\(field)}
            """)
        }
        XCTAssertNil(try project("").field)
        XCTAssertNil(try project(#","field":{}"#).field)
        let status = try project(#","field":{"id":"F1","options":[{"id":"done","name":"Done","color":"GREEN","description":""}]}"#)
        XCTAssertEqual(status.field?.options.map(\.name), ["Done"])
        XCTAssertEqual(try JSONDecoder().decode(PRProject.self, from: JSONEncoder().encode(status)), status)
    }

    private func decode<Value: Decodable>(_ type: Value.Type, _ json: String) throws -> Value {
        try JSONDecoder().decode(type, from: Data(json.utf8))
    }
}
