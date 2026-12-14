import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import GitHubCore
import XCTest

final class GitHubNotificationReadsTests: XCTestCase {
    private let repository = GitHubRepository(rawValue: "example/project")!

    func testCreationOnlyReconcilesEveryRepositoryPageWithoutSearchOrDetails() async throws {
        let transport = PullRequestRoutingHTTPTransport { request in
            let payload = try NotificationQuery(request)
            XCTAssertTrue(payload.query.contains("pullRequests(states: OPEN"))
            XCTAssertFalse(payload.query.contains("search("))
            XCTAssertFalse(payload.query.contains("reviewDecision"))
            XCTAssertFalse(payload.query.contains("reviewThreads"))
            XCTAssertFalse(payload.query.contains("checkSuites"))
            XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer access-token")
            if payload.variables.cursor == "next" {
                return fixtureListing([fixturePR(2)], count: 2)
            }
            return fixtureListing([fixturePR(1)], count: 2, next: "next")
        }

        let snapshots = try await makePullRequestTestClient(transport: transport)
            .notificationSnapshots(for: [.init(repository: repository, signals: [.pullRequests])])
        let snapshot = try XCTUnwrap(snapshots.first)
        XCTAssertEqual(snapshot.coverage, [.pullRequests: .complete])
        XCTAssertEqual(snapshot.pullRequests.map(\.number), [1, 2])
        let requests = await transport.recordedRequests()
        XCTAssertEqual(requests.map(\.httpMethod), ["POST", "POST"])
    }

    func testDeniedEmptyAndIncompleteRepositoryResultsStayDistinctAndRecover() async throws {
        let healthy = GitHubRepository(rawValue: "example/healthy")!
        let denied = GitHubRepository(rawValue: "example/denied")!
        let badPages = GitHubRepository(rawValue: "example/paginated")!
        let transport = PullRequestRoutingHTTPTransport { request in
            let payload = try NotificationQuery(request)
            switch payload.variables.name {
            case "healthy":
                return fixtureListing([], count: 0)
            case "denied":
                return Data(#"{"data":{"repository":null},"errors":[{"type":"FORBIDDEN","path":["repository"],"message":"Access denied"}]}"#.utf8)
            case "paginated":
                return fixtureListing([fixturePR(1)], count: 2, next: "repeated")
            default:
                return fixtureListing(
                    [fixturePR(1)], count: 1,
                    error: #"{"type":"FORBIDDEN","path":["repository","pullRequests","nodes",0,"reviewDecision"],"message":"Review decision unavailable"}"#
                )
            }
        }
        let requests = [healthy, denied, badPages, repository].map {
            NotificationRepositoryRequest(repository: $0, signals: [.pullRequests, .reviews])
        }
        let snapshots = try await makePullRequestTestClient(transport: transport).notificationSnapshots(for: requests)
        XCTAssertEqual(snapshots.map(\.repository), [healthy, denied, badPages, repository])
        XCTAssertEqual(snapshots.map { $0.coverage[.pullRequests] }, [.complete, .denied, .partial, .complete])
        XCTAssertEqual(snapshots.map { $0.coverage[.reviews] }, [.complete, .denied, .partial, .partial])
        XCTAssertTrue(snapshots[0].pullRequests.isEmpty)
        XCTAssertEqual(snapshots[3].pullRequests.map(\.number), [1])

        let recovered = PullRequestRoutingHTTPTransport { _ in
            fixtureListing([fixturePR(1, fields: #","reviewDecision":"CHANGES_REQUESTED""#)], count: 1)
        }
        let next = try await makePullRequestTestClient(transport: recovered)
            .notificationSnapshots(for: [.init(repository: repository, signals: [.reviews])])
        XCTAssertEqual(next.first?.coverage[.reviews], .complete)
        XCTAssertEqual(next.first?.pullRequests.map(\.reviewStatus), [.changesRequested])
    }

    func testCompactListingRecoversRosterAndReviewsWhenNestedFailureNullsRow() async throws {
        let transport = PullRequestRoutingHTTPTransport { request in
            let payload = try NotificationQuery(request)
            if payload.query.contains("reviewThreads") {
                return fixtureListing(
                    ["null"], count: 1,
                    error: #"{"type":"FORBIDDEN","path":["repository","pullRequests","nodes",0,"reviewThreads"],"message":"Threads unavailable"}"#
                )
            }
            XCTAssertTrue(payload.query.contains("reviewDecision"))
            return fixtureListing([fixturePR(1, fields: #","reviewDecision":"APPROVED""#)], count: 1)
        }
        let snapshots = try await makePullRequestTestClient(transport: transport)
            .notificationSnapshots(for: [.init(repository: repository, signals: [.pullRequests, .reviews, .unresolvedComments])])
        let snapshot = try XCTUnwrap(snapshots.first)
        XCTAssertEqual(snapshot.coverage, [.pullRequests: .complete, .reviews: .complete, .unresolvedComments: .partial])
        XCTAssertEqual(snapshot.pullRequests.map(\.reviewStatus), [.approved])
        let requests = await transport.recordedRequests()
        XCTAssertEqual(requests.count, 2)
    }

    func testReviewThreadsAndRepliesPageIndependentlyAndIgnoreResolvedOrOutdatedThreads() async throws {
        let transport = PullRequestRoutingHTTPTransport { request in
            let payload = try NotificationQuery(request)
            if payload.query.contains("query NotificationReviewComments") {
                XCTAssertEqual(payload.variables.cursor, "reply-next")
                let node = fixtureThread("t1", comments: fixtureConnection([fixtureComment(2)], count: 2))
                return Data("{\"data\":{\"node\":\(node)}}".utf8)
            }
            if payload.query.contains("query PRViewer") {
                XCTAssertEqual(payload.variables.after, "thread-next")
                let thread = fixtureThread("t4", comments: fixtureConnection([fixtureComment(3)], count: 1))
                let threads = fixtureConnection([thread], count: 4)
                return Data("{\"data\":{\"repository\":{\"pullRequest\":{\"reviewThreads\":\(threads)}}}}".utf8)
            }
            let threads = fixtureConnection([
                fixtureThread("t1", comments: fixtureConnection([fixtureComment(1)], count: 2, next: "reply-next")),
                fixtureThread("t2", resolved: true, comments: "null"),
                fixtureThread("t3", outdated: true, comments: "null"),
            ], count: 4, next: "thread-next")
            return fixtureListing([fixturePR(1, fields: ",\"reviewThreads\":\(threads)")], count: 1)
        }
        let snapshots = try await makePullRequestTestClient(transport: transport)
            .notificationSnapshots(for: [.init(repository: repository, signals: [.unresolvedComments])])
        let snapshot = try XCTUnwrap(snapshots.first)
        XCTAssertEqual(snapshot.coverage[.unresolvedComments], .complete)
        XCTAssertEqual(snapshot.pullRequests.first?.unresolvedComments.map { $0.url.fragment }, ["comment-1", "comment-2", "comment-3"])
        XCTAssertEqual(snapshot.pullRequests.first?.unresolvedComments.map(\.filePath), ["File.swift", "File.swift", "File.swift"])
    }

    func testRunOnlyUsesRunStatusAndNoJobsEvenWithCompletedCheckSuite() async throws {
        let transport = PullRequestRoutingHTTPTransport { request in
            switch request.url?.path {
            case "/graphql":
                return fixtureActionsListing(suites: [fixtureSuite(10, "Build")])
            case "/repos/example/project/actions/runs/10":
                return fixtureRun(id: 10, attempt: 2, status: "in_progress")
            default:
                XCTFail("Unexpected request \(String(describing: request.url))")
                throw URLError(.unsupportedURL)
            }
        }
        let snapshots = try await makePullRequestTestClient(transport: transport)
            .notificationSnapshots(for: [.init(repository: repository, signals: [.workflowRuns])])
        let snapshot = try XCTUnwrap(snapshots.first)
        XCTAssertEqual(snapshot.coverage, [.pullRequests: .complete, .workflowRuns: .complete])
        XCTAssertEqual(snapshot.pullRequests.first?.workflowRuns.map(\.status), ["in_progress"])
        XCTAssertEqual(snapshot.pullRequests.first?.workflowAttempts, [10: 2])
        XCTAssertEqual(snapshot.pullRequests.first?.workflowRuns.first?.jobs, [])
        let requests = await transport.recordedRequests()
        XCTAssertEqual(requests.count, 2)
    }

    func testFailedRunDiscoveryLeavesUnrequestedJobsAbsent() async throws {
        let transport = PullRequestRoutingHTTPTransport { _ in
            fixtureListing(
                [fixturePR(1)], count: 1,
                error: #"{"type":"FORBIDDEN","path":["repository","pullRequests","nodes",0,"commits"],"message":"Checks unavailable"}"#
            )
        }
        let snapshots = try await makePullRequestTestClient(transport: transport)
            .notificationSnapshots(for: [.init(repository: repository, signals: [.workflowRuns])])
        XCTAssertEqual(snapshots.first?.coverage, [.pullRequests: .complete, .workflowRuns: .partial])
        let requests = await transport.recordedRequests()
        XCTAssertEqual(requests.count, 1)
    }

    func testSelectedWorkflowsReadOnlyJobsForAuthoritativeAttemptAcrossPages() async throws {
        let transport = PullRequestRoutingHTTPTransport { request in
            switch request.url?.path {
            case "/graphql":
                let payload = try NotificationQuery(request)
                if payload.variables.after == "suites-next" {
                    let head = fixtureHead(suites: [fixtureSuite(11, "Release")], count: 2)
                    return Data("{\"data\":{\"repository\":{\"pullRequest\":{\(head)}}}}".utf8)
                }
                let head = fixtureHead(suites: [fixtureSuite(10, "Build")], count: 2, next: "suites-next")
                return fixtureListing([fixturePR(1, fields: ",\(head)")], count: 1)
            case "/repos/example/project/actions/runs/10":
                return fixtureRun(id: 10, attempt: 3, status: "completed")
            case "/repos/example/project/actions/runs/10/attempts/3/jobs":
                if request.url?.query == "page=2" {
                    return Data(#"{"total_count":2,"jobs":[{"id":2,"name":"Tests","status":"completed","conclusion":"success"}]}"#.utf8)
                }
                return Data(#"{"total_count":2,"jobs":[{"id":1,"name":"Lint","status":"completed","conclusion":"success"}]}"#.utf8)
            default:
                XCTFail("Unexpected unfiltered or attempt-independent Actions request")
                throw URLError(.unsupportedURL)
            }
        }
        let snapshots = try await makePullRequestTestClient(transport: transport)
            .notificationSnapshots(for: [
                .init(repository: repository, signals: [.workflowRuns, .workflowJobs],
                      workflowNames: [" build "], jobNamesByWorkflow: ["BUILD": [" tests "]])
            ])
        let snapshot = try XCTUnwrap(snapshots.first)
        XCTAssertEqual(snapshot.coverage[.workflowRuns], .complete)
        XCTAssertEqual(snapshot.coverage[.workflowJobs], .complete)
        let run = try XCTUnwrap(snapshot.pullRequests.first?.workflowRuns.first)
        XCTAssertEqual(run.status, "completed")
        XCTAssertEqual(run.jobs.map(\.name), ["Tests"])
        let requests = await transport.recordedRequests()
        XCTAssertEqual(requests.count, 5)
    }

    func testIncompleteJobsDoNotGateRunAndRecoverOnSameHead() async throws {
        let fixture = SameHeadWorkflowTransport()
        let client = makePullRequestTestClient(transport: fixture)
        let filters = [NotificationRepositoryRequest(repository: repository, signals: [.workflowRuns, .workflowJobs])]
        let first = try await client.notificationSnapshots(for: filters)
        XCTAssertEqual(first.first?.coverage[.workflowRuns], .complete)
        XCTAssertEqual(first.first?.coverage[.workflowJobs], .partial)
        XCTAssertEqual(first.first?.pullRequests.first?.workflowRuns.first?.status, "in_progress")

        await fixture.complete()
        let recovered = try await client.notificationSnapshots(for: filters)
        XCTAssertEqual(recovered.first?.coverage[.workflowRuns], .complete)
        XCTAssertEqual(recovered.first?.coverage[.workflowJobs], .complete)
        XCTAssertEqual(recovered.first?.pullRequests.first?.workflowRuns.first?.status, "completed")
        XCTAssertEqual(recovered.first?.pullRequests.first?.workflowRuns.first?.jobs.first?.status, "completed")
    }
}

private struct NotificationQuery: Decodable {
    let query: String
    let variables: Variables

    init(_ request: URLRequest) throws {
        self = try JSONDecoder().decode(Self.self, from: XCTUnwrap(request.httpBody))
    }

    struct Variables: Decodable {
        let name: String?
        let cursor: String?
        let after: String?
    }
}

private actor SameHeadWorkflowTransport: GitHubHTTPTransport {
    private var completed = false

    func complete() { completed = true }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        let url = try XCTUnwrap(request.url)
        let body: Data
        switch url.path {
        case "/graphql":
            body = fixtureActionsListing(suites: [fixtureSuite(10, "Build")])
        case "/repos/example/project/actions/runs/10":
            body = fixtureRun(id: 10, attempt: 1, status: completed ? "completed" : "in_progress")
        case "/repos/example/project/actions/runs/10/attempts/1/jobs":
            // A missing second page must leave the entire job baseline eligible for retry.
            if !completed {
                body = url.query == "page=2"
                    ? Data(#"{"total_count":2,"jobs":[]}"#.utf8)
                    : Data(#"{"total_count":2,"jobs":[{"id":1,"name":"Tests","status":"in_progress"}]}"#.utf8)
            } else {
                body = Data(#"{"total_count":1,"jobs":[{"id":1,"name":"Tests","status":"completed","conclusion":"success"}]}"#.utf8)
            }
        default:
            throw URLError(.unsupportedURL)
        }
        return (body, try XCTUnwrap(HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil)))
    }
}

private func fixtureListing(
    _ nodes: [String], count: Int, next: String? = nil, error: String? = nil
) -> Data {
    let connection = fixtureConnection(nodes, count: count, next: next)
    let errors = error.map { ",\"errors\":[\($0)]" } ?? ""
    return Data("{\"data\":{\"repository\":{\"isArchived\":false,\"pullRequests\":\(connection)}}\(errors)}".utf8)
}

private func fixtureConnection(_ nodes: [String], count: Int, next: String? = nil) -> String {
    let cursor = next.map { "\"\($0)\"" } ?? "null"
    return """
    {"totalCount":\(count),"pageInfo":{"hasNextPage":\(next != nil),"endCursor":\(cursor)},"nodes":[\(nodes.joined(separator: ","))]}
    """
}

private func fixturePR(_ number: Int, fields: String = "") -> String {
    """
    {"number":\(number),"title":"Test PR","url":"https://github.com/example/project/pull/\(number)"\(fields)}
    """
}

private func fixtureThread(_ id: String, resolved: Bool = false, outdated: Bool = false, comments: String) -> String {
    """
    {"id":"\(id)","path":"File.swift","isResolved":\(resolved),"isOutdated":\(outdated),"comments":\(comments)}
    """
}

private func fixtureComment(_ id: Int) -> String {
    """
    {"url":"https://github.com/example/project/pull/1#comment-\(id)","bodyText":"Review comment",
     "createdAt":"2026-12-01T10:00:00Z","author":{"login":"reviewer"}}
    """
}

private func fixtureActionsListing(suites: [String]) -> Data {
    fixtureListing([fixturePR(1, fields: ",\(fixtureHead(suites: suites, count: suites.count))")], count: 1)
}

private func fixtureHead(suites: [String], count: Int, next: String? = nil) -> String {
    let connection = fixtureConnection(suites, count: count, next: next)
    return """
    "headRefOid":"same-head","commits":{"nodes":[{"commit":{"oid":"same-head","checkSuites":\(connection)}}]}
    """
}

private func fixtureSuite(_ id: Int, _ name: String) -> String {
    """
    {"id":"suite-\(id)","status":"COMPLETED","workflowRun":{
      "resourcePath":"/example/project/actions/runs/\(id)","workflow":{"name":"\(name)"}
    }}
    """
}

private func fixtureRun(id: Int, attempt: Int, status: String) -> Data {
    let conclusion = status == "completed" ? ",\"conclusion\":\"success\"" : ""
    return Data("{\"id\":\(id),\"run_attempt\":\(attempt),\"status\":\"\(status)\"\(conclusion)}".utf8)
}
