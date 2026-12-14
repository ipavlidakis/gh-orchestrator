import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
import GitHubCore

final class GitHubClientPullRequestReviewTests: XCTestCase {
    private let address = PullRequestAddress(url: URL(string: "https://github.com/orbit/nova/pull/42")!, host: "github.com")!

    func testCommentApproveAndRequestChangesEncodeTheReviewedCommitAndLineCoordinates() async throws {
        for (event, state) in [(PRReviewEvent.comment, "COMMENTED"), (.approve, "APPROVED"), (.requestChanges, "CHANGES_REQUESTED")] {
            let single = try annotation(from: 2, to: 2, side: .left)
            let range = try annotation(from: 3, to: 5, side: .right)
            let annotations = event == .comment ? [single, range] : []
            let body = event == .requestChanges ? "Please revise the API." : ""
            let transport = PullRequestRoutingHTTPTransport { request in
                let envelope = try Self.query(request)
                if envelope.query.contains("reviews(last: 20) { nodes { id } }") { return try Self.preflight(["isDraft": event == .approve]) }
                let input = try XCTUnwrap(envelope.variables["input"] as? [String: Any])
                XCTAssertEqual(input["event"] as? String, event.rawValue)
                XCTAssertEqual(input["pullRequestId"] as? String, "PR42")
                XCTAssertEqual(input["commitOID"] as? String, "head")
                XCTAssertEqual(input["body"] as? String, body.isEmpty ? nil : body)
                let threads = input["threads"] as? [[String: Any]]
                if event == .comment {
                    let threads = try XCTUnwrap(threads)
                    XCTAssertEqual(threads.count, 2)
                    XCTAssertEqual(threads[0]["path"] as? String, "File.swift")
                    XCTAssertEqual(threads[0]["side"] as? String, "LEFT")
                    XCTAssertEqual(threads[0]["line"] as? Int, 2)
                    XCTAssertNil(threads[0]["startLine"])
                    XCTAssertNil(threads[0]["startSide"])
                    XCTAssertEqual(threads[1]["side"] as? String, "RIGHT")
                    XCTAssertEqual(threads[1]["line"] as? Int, 5)
                    XCTAssertEqual(threads[1]["startSide"] as? String, "RIGHT")
                    XCTAssertEqual(threads[1]["startLine"] as? Int, 3)
                    XCTAssertEqual(threads[1]["body"] as? String, range.body)
                } else {
                    XCTAssertNil(threads)
                }
                return try Self.data(["addPullRequestReview": [
                    "clientMutationId": try XCTUnwrap(input["clientMutationId"]),
                    "pullRequestReview": Self.review(state: state, body: body, count: annotations.count)
                ]])
            }
            let client = makePullRequestTestClient(transport: transport)
            let review = try await client.submitPullRequestReview(address, request: submission(event, body: body, annotations: annotations))
            XCTAssertEqual(review.id, "review")
            XCTAssertEqual(review.state, state)
            XCTAssertEqual(review.reviewCommentCount, annotations.count)
            let writes = await transport.recordedRequests()
            XCTAssertEqual(writes.count, 2)
        }
    }

    func testFreshBaseAndHeadAuthorshipLockAndClosedChecksStopBeforeWriting() async throws {
        let cases: [([String: Any], PRReviewEvent, PRReviewRejection)] = [
            (["baseRefOid": "moved-base"], .comment, .staleRevision),
            (["headRefOid": "forced-head"], .approve, .staleRevision),
            (["id": "different-pr"], .approve, .staleRevision),
            (["viewerDidAuthor": true], .approve, .ownPullRequest),
            (["viewerDidAuthor": true], .requestChanges, .ownPullRequest),
            (["locked": true, "repository": ["viewerPermission": "READ"]], .comment, .locked),
            (["isArchived": true], .comment, .archived),
            (["state": "MERGED"], .comment, .closed)
        ]
        for (fields, event, expected) in cases {
            let transport = queued([try Self.preflight(fields)])
            let client = makePullRequestTestClient(transport: transport)
            do {
                _ = try await client.submitPullRequestReview(address, request: submission(event, body: "Review text"))
                XCTFail("Expected \(expected)")
            } catch let error as PRReviewRejection { XCTAssertEqual(error, expected) }
            let requests = await transport.recordedRequests()
            XCTAssertEqual(requests.count, 1)
        }
    }

    func testContentChecksAndGitHubDenialNeverReplayAReview() async throws {
        let forbidden = Data(#"{"errors":[{"type":"FORBIDDEN","path":["addPullRequestReview"],"message":"Reviews are restricted"}],"data":{"addPullRequestReview":null}}"#.utf8)
        let transport = queued([try Self.preflight(), forbidden])
        let client = makePullRequestTestClient(transport: transport)
        for event in [PRReviewEvent.comment, .requestChanges] {
            do {
                _ = try await client.submitPullRequestReview(address, request: submission(event, body: "  \n"))
                XCTFail("Blank review must fail")
            } catch let error as PRReviewRejection { XCTAssertEqual(error, .invalidContent) }
        }
        let noRequests = await transport.recordedRequests()
        XCTAssertTrue(noRequests.isEmpty)
        do {
            _ = try await client.submitPullRequestReview(address, request: submission(.approve))
            XCTFail("Expected GitHub permission rejection")
        } catch let error as GitHubAPIClientError {
            XCTAssertTrue(error.localizedDescription.contains("Reviews are restricted"))
        }
        let requests = await transport.recordedRequests()
        XCTAssertEqual(requests.count, 2)
    }

    func testLostAndPartialResponsesRequireReadOnlyConfirmationOfTheNewReviewAndExactCoordinates() async throws {
        let previous = Self.review(id: "old", state: "COMMENTED", body: "Summary", count: 1)
        let posted = Self.review(state: "COMMENTED", body: "Summary", count: 1)
        let newer = Self.review(id: "newer", state: "APPROVED")
        let duplicate = Self.review(id: "duplicate", state: "COMMENTED", body: "Summary", count: 1)
        let comment = try annotation(from: 3, to: 5, side: .right)
        for loss in [Data(), Data(#"{"data":{"addPullRequestReview":{"clientMutationId":null}}}"#.utf8)] {
            let transport = queued([
                try Self.preflight(["reviews": ["nodes": [["id": "old"]]]]), loss,
                try Self.reviewLookup([previous]), try Self.reviewLookup([posted, duplicate]),
                try Self.reviewLookup([posted]), try Self.threads(side: "LEFT"),
                try Self.reviewLookup([previous, posted, newer]), try Self.threads(side: "RIGHT")
            ])
            let client = makePullRequestTestClient(transport: transport)
            let request = try submission(.comment, body: "Summary", annotations: [comment])
            do {
                _ = try await client.submitPullRequestReview(address, request: request)
                XCTFail("Expected an unconfirmed write")
            } catch let attempt as PRReviewUnconfirmed {
                let old = try await client.confirmPullRequestReview(attempt)
                XCTAssertNil(old, "An already existing review must not consume the draft")
                let multiple = try await client.confirmPullRequestReview(attempt)
                XCTAssertNil(multiple, "Indistinguishable reviews cannot confirm this write")
                let wrongSide = try await client.confirmPullRequestReview(attempt)
                XCTAssertNil(wrongSide, "A different diff selection must not consume the draft")
                let confirmed = try await client.confirmPullRequestReview(attempt)
                XCTAssertEqual(confirmed?.id, "review")
            }
            let requests = try await transport.recordedRequests().map(Self.query)
            XCTAssertEqual(requests.filter { $0.query.hasPrefix("mutation") }.count, 1)
            XCTAssertEqual(requests.count, 8)
        }
    }

    func testCredentialInvalidationPreventsConfirmingUnderAnotherSession() async throws {
        let transport = queued([try Self.preflight(), Data()])
        let client = makePullRequestTestClient(transport: transport)
        do {
            _ = try await client.submitPullRequestReview(address, request: submission(.approve))
            XCTFail("Expected an unconfirmed write")
        } catch let attempt as PRReviewUnconfirmed {
            await client.invalidateReads()
            let review = try await client.confirmPullRequestReview(attempt)
            XCTAssertNil(review)
        }
        let requests = await transport.recordedRequests()
        XCTAssertEqual(requests.count, 2)
    }

    func testGitHubMayConfirmTheReviewedCommitAfterTheHeadMoves() async throws {
        let transport = PullRequestRoutingHTTPTransport { request in
            let envelope = try Self.query(request)
            if envelope.query.contains("reviews(last: 20) { nodes { id } }") { return try Self.preflight() }
            if envelope.query.hasPrefix("mutation SubmitPullRequestReview") {
                let input = try XCTUnwrap(envelope.variables["input"] as? [String: Any])
                XCTAssertEqual(input["commitOID"] as? String, "head")
                return try Self.data(["addPullRequestReview": [
                    "clientMutationId": try XCTUnwrap(input["clientMutationId"]),
                    "pullRequestReview": Self.review(state: "APPROVED")
                ]])
            }
            return try Self.preflight(["headRefOid": "moved-after-preflight"])
        }
        let client = makePullRequestTestClient(transport: transport)
        let review = try await client.submitPullRequestReview(address, request: submission(.approve))
        XCTAssertEqual(review.state, "APPROVED")
        let current = try await client.pullRequestDiffRevision(address)
        XCTAssertEqual(current.headRefOid, "moved-after-preflight")
    }

    private func submission(_ event: PRReviewEvent, body: String = "", annotations: [PRReviewAnnotation] = []) throws -> PRReviewSubmission {
        let revision = try JSONDecoder().decode(PRDiffRevision.self, from: Data(#"{"id":"PR42","baseRefOid":"base","headRefOid":"head"}"#.utf8))
        return PRReviewSubmission(revision: revision, event: event, body: body, annotations: annotations)
    }

    private func annotation(from start: Int, to end: Int, side: PRDiffLineSelection.Side) throws -> PRReviewAnnotation {
        let selection = try XCTUnwrap(PRDiffLineSelection(path: "File.swift", start: start, end: end, startSide: side, endSide: side))
        return PRReviewAnnotation(selection: selection, body: "Please clarify.")
    }

    private func queued(_ responses: [Data]) -> PullRequestQueuedHTTPTransport {
        let response = makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
        return PullRequestQueuedHTTPTransport(results: responses.map { .success(data: $0, response: response) })
    }

    private static func query(_ request: URLRequest) throws -> (query: String, variables: [String: Any]) {
        let envelope = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(request.httpBody)) as? [String: Any])
        return (try XCTUnwrap(envelope["query"] as? String), try XCTUnwrap(envelope["variables"] as? [String: Any]))
    }

    private static func data(_ json: [String: Any]) throws -> Data {
        try JSONSerialization.data(withJSONObject: ["data": json])
    }

    private static func preflight(_ overrides: [String: Any] = [:]) throws -> Data {
        let fields: [String: Any] = ["id": "PR42", "baseRefOid": "base", "headRefOid": "head", "state": "OPEN",
                                     "isDraft": false, "locked": false, "viewerDidAuthor": false, "repository": ["viewerPermission": "READ"]]
        return try data(["repository": ["pullRequest": fields.merging(overrides) { _, override in override }]])
    }

    private static func review(id: String = "review", state: String, body: String = "", count: Int = 0) -> [String: Any] {
        ["id": id, "__typename": "PullRequestReview", "body": body, "state": state,
         "submittedAt": "2026-12-14T12:00:00Z", "viewerDidAuthor": true, "reviewedCommit": ["oid": "head"],
         "comments": ["totalCount": count], "url": "https://github.com/orbit/nova/pull/42#\(id)"]
    }

    private static func reviewLookup(_ nodes: [[String: Any]]) throws -> Data {
        try data(["repository": ["pullRequest": ["id": "PR42", "reviews": ["nodes": nodes]]]])
    }

    private static func threads(side: String) throws -> Data {
        let thread: [String: Any] = ["path": "File.swift", "diffSide": side, "startDiffSide": side, "originalLine": 5, "originalStartLine": 3,
                                     "comments": ["nodes": [["body": "Please clarify.", "pullRequestReview": ["id": "review"]]]]]
        return try data(["repository": ["pullRequest": ["reviewThreads": ["nodes": [thread]]]]])
    }
}
