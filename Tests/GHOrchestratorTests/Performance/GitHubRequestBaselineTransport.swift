import Foundation
import GitHubCore

/// Deterministic fixtures for the app workload. All response data is prepared before timing.
actor GitHubRequestBaselineTransport: GitHubHTTPTransport {
    private static let repository = "fixture/project"
    private static let prURL = "https://github.com/\(repository)/pull/1"
    private static let date = "2026-10-10T00:00:00Z"
    private static let revision = ["id": "fixture-pr", "baseRefOid": "fixture-base", "headRefOid": "fixture-head"]

    private let responses: [Route: Data]
    private var approved = false
    private var quotaUsed: [String: Int] = [:]

    init() throws {
        responses = try Self.makeResponses()
    }

    func approveFirstPullRequest() {
        approved = true
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        guard let url = request.url, url.host == "api.example.test" else { throw URLError(.unsupportedURL) }
        let route = try route(for: request, url: url)
        guard let body = responses[route] else { throw URLError(.resourceUnavailable) }

        try await Task.sleep(for: .milliseconds(4))
        let isGraphQL = url.path == "/graphql"
        let bucket = isGraphQL ? "graphql" : "core"
        let etag: String? = switch route {
        case .activeJobs: "\"fixture-active-jobs\""
        case .dashboardCheckRuns: "\"fixture-check-runs\""
        case .dashboardCommitStatus: "\"fixture-commit-status\""
        case .dashboardWorkflowRuns: "\"fixture-workflow-runs\""
        default: nil
        }
        let validated = etag.map { request.value(forHTTPHeaderField: "If-None-Match") == $0 } ?? false
        // Synthetic shared-window counters. Search costs two fixture points, so points and calls differ.
        let cost = route.isSearch ? 2 : 1
        let used = quotaUsed[bucket, default: 0] + (validated ? 0 : cost)
        quotaUsed[bucket] = used
        var headers = [
            "X-RateLimit-Resource": bucket,
            "X-RateLimit-Limit": "5000",
            "X-RateLimit-Remaining": String(5000 - used),
            "X-RateLimit-Used": String(used),
            "X-RateLimit-Reset": "1791594000",
        ]
        headers["ETag"] = etag
        guard let response = HTTPURLResponse(url: url, statusCode: validated ? 304 : 200, httpVersion: nil, headerFields: headers) else {
            throw URLError(.badServerResponse)
        }
        return (validated ? Data() : body, response)
    }

    private func route(for request: URLRequest, url: URL) throws -> Route {
        if url.path == "/graphql", request.httpMethod == "POST", let body = request.httpBody {
            let payload = try JSONDecoder().decode(GraphQLRequest.self, from: body)
            if payload.query.contains("query NotificationPullRequests(") {
                guard payload.cursor == nil, !payload.query.contains("reviewThreads"),
                      !payload.query.contains("checkSuites"), payload.query.contains("reviewDecision") else {
                    throw URLError(.unsupportedURL)
                }
                return approved ? .notificationApproved : .notificationOpen
            }
            if payload.query.contains("search(query:"), payload.query.contains("first: 50,") {
                if payload.query.contains("commits(last: 1)") {
                    return payload.cursor == "search-next" ? .dashboardNext : .dashboardFirst
                }
                if payload.cursor == "search-next" { return .searchNext }
                return approved ? .searchApproved : .searchFirst
            }
            if payload.query.contains("{ headRefOid }") { return .dashboardHead }
            if payload.query.contains("headRefOid repository { viewerPermission }") { return .dashboardRetryAccess }
            if payload.query.contains("headRefOid reviewThreads") { return .dashboardComments }
            if payload.query.contains("timelineItems(first:") { return .activity }
            if payload.query.contains("reviewThreads(first:") { return .threads }
            if payload.query.contains("contexts(first:") { return payload.after == "checks-next" ? .checksNext : .checksFirst }
            if payload.query.contains("title body bodyHTML") { return .summary }
            if payload.query.contains("files(first:") {
                return payload.after == "catalog-next" ? .catalogNext : .catalogFirst
            }
            if payload.query.contains("{ id baseRefOid headRefOid }") { return .revision }
        }

        if request.httpMethod == "GET" {
            let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems
            let page = query?.first { $0.name == "page" }?.value
            switch url.path {
            case "/repos/fixture/project/commits/\(Self.dashboardHead)/check-runs": return .dashboardCheckRuns
            case "/repos/fixture/project/commits/\(Self.dashboardHead)/status": return .dashboardCommitStatus
            case "/repos/fixture/project/actions/runs": return .dashboardWorkflowRuns
            case "/repos/fixture/project/actions/runs/10": return .dashboardRetryRun
            case "/repos/fixture/project/actions/runs/10/jobs", "/repos/fixture/project/actions/runs/10/attempts/2/jobs":
                return page == "2" ? .completedJobsNext : .completedJobsFirst
            case "/repos/fixture/project/actions/runs/20/jobs":
                return .activeJobs
            case "/repos/fixture/project/pulls/1/files":
                return page == "2" ? .patchesNext : .patchesFirst
            default:
                break
            }
        }
        throw URLError(.unsupportedURL)
    }

    private enum Route: Hashable {
        case searchFirst, searchApproved, searchNext
        case dashboardFirst, dashboardNext, dashboardHead, dashboardComments
        case dashboardCheckRuns, dashboardCommitStatus, dashboardWorkflowRuns
        case dashboardRetryAccess, dashboardRetryRun
        case notificationOpen, notificationApproved
        case completedJobsFirst, completedJobsNext, activeJobs
        case summary, checksFirst, checksNext, activity, threads, catalogFirst, catalogNext, patchesFirst, patchesNext, revision

        var isSearch: Bool {
            switch self {
            case .searchFirst, .searchApproved, .searchNext, .dashboardFirst, .dashboardNext: true
            default: false
            }
        }
    }

    private struct GraphQLRequest: Decodable {
        let query: String
        let cursor: String?
        let after: String?

        private enum CodingKeys: String, CodingKey { case query, variables }
        private enum VariableKeys: String, CodingKey { case cursor, after }

        init(from decoder: any Decoder) throws {
            let body = try decoder.container(keyedBy: CodingKeys.self)
            query = try body.decode(String.self, forKey: .query)
            let variables = try body.nestedContainer(keyedBy: VariableKeys.self, forKey: .variables)
            cursor = try variables.decodeIfPresent(String.self, forKey: .cursor)
            after = try variables.decodeIfPresent(String.self, forKey: .after)
        }
    }

    private static func makeResponses() throws -> [Route: Data] {
        let comment: [String: Any] = [
            "id": "fixture-comment", "__typename": "IssueComment", "body": "Fixture comment",
            "bodyHTML": "<p>Fixture comment</p>", "url": "\(prURL)#fixture-comment", "createdAt": date,
        ]
        let thread: [String: Any] = [
            "id": "fixture-thread", "path": "File101.swift", "line": 1, "diffSide": "RIGHT",
            "isResolved": false, "isOutdated": false, "comments": connection([comment]),
        ]
        let summary: [String: Any] = [
            "id": "fixture-pr", "title": "Fixture PR", "body": "Description", "bodyHTML": "<p>Description</p>",
            "state": "OPEN", "isDraft": false, "createdAt": date, "headRefName": "feature", "baseRefName": "main",
            "additions": 101, "deletions": 101, "mergeable": "MERGEABLE",
            "commits": ["totalCount": 1], "headRefOid": revision["headRefOid"]!,
        ]
        let payloads: [Route: Any] = [
            .searchFirst: search(1...50, next: "search-next"),
            .searchApproved: search(1...50, next: "search-next", approved: true),
            .searchNext: search(51...100),
            .dashboardHead: detail(["headRefOid": dashboardHead]),
            .dashboardRetryAccess: detail(["headRefOid": dashboardHead, "repository": ["viewerPermission": "WRITE"]]),
            .dashboardRetryRun: [
                "id": 10, "run_attempt": 2, "head_sha": dashboardHead, "status": "completed", "conclusion": "failure",
                "created_at": ISO8601DateFormatter().string(from: Date())
            ],
            .dashboardComments: detail([
                "headRefOid": dashboardHead,
                "reviewThreads": connection([[
                    "isResolved": false, "isOutdated": false, "path": "File1.swift", "comments": connection([[
                        "url": "\(prURL)#fixture-review-comment", "bodyText": "Fixture review comment",
                        "createdAt": date, "author": ["login": "fixture-reviewer"],
                    ]]),
                ]]),
            ]),
            .dashboardCheckRuns: ["check_runs": [
                ["name": "Fixture workflow 10", "head_sha": dashboardHead, "status": "completed", "conclusion": "success",
                 "details_url": "https://github.com/\(repository)/actions/runs/10/job/1", "app": ["slug": "github-actions"]],
                ["name": "Fixture workflow 20", "head_sha": dashboardHead, "status": "in_progress",
                 "details_url": "https://github.com/\(repository)/actions/runs/20/job/32", "app": ["slug": "github-actions"]],
            ]],
            .dashboardCommitStatus: ["sha": dashboardHead, "statuses": []],
            .dashboardWorkflowRuns: ["workflow_runs": [
                ["id": 10, "name": "Fixture workflow 10", "status": "completed", "conclusion": "success"],
                ["id": 20, "name": "Fixture workflow 20", "status": "in_progress"],
            ]],
            .notificationOpen: notificationPullRequests(approved: false),
            .notificationApproved: notificationPullRequests(approved: true),
            .completedJobsFirst: ["total_count": 31, "jobs": (1...30).map { job($0) }],
            .completedJobsNext: ["total_count": 31, "jobs": [job(31)]],
            .activeJobs: ["total_count": 1, "jobs": [job(32, active: true)]],
            .summary: detail(summary),
            .checksFirst: checkPage(run: 10, next: "checks-next"),
            .checksNext: checkPage(run: 20),
            .activity: detail(["timelineItems": connection([comment])]),
            .threads: detail(["reviewThreads": connection([thread])]),
            .catalogFirst: catalog(1...100, next: "catalog-next"),
            .catalogNext: catalog(101...101),
            .patchesFirst: patches(1...100),
            .patchesNext: patches(101...101),
            .revision: detail(revision),
        ]
        var responses = try payloads.mapValues { try JSONSerialization.data(withJSONObject: $0, options: [.sortedKeys]) }
        let checkout = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let sharedFile = checkout.appending(path:
            "Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/responses.json"
        )
        let shared = try JSONSerialization.jsonObject(with: Data(contentsOf: sharedFile)) as? [String: Any]
        for (route, key) in [(Route.dashboardFirst, "bulk-first"), (.dashboardNext, "bulk-last")] {
            guard let payload = shared?[key] else { throw URLError(.resourceUnavailable) }
            responses[route] = try JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys])
        }
        return responses
    }

    private static func checkPage(run: Int, next: String? = nil) -> [String: Any] {
        detail([
            "headRefOid": revision["headRefOid"]!,
            "commits": ["nodes": [["commit": ["statusCheckRollup": ["contexts": connection([check(run: run)], next: next)]]]]],
        ])
    }

    private static let dashboardHead = String(repeating: "a", count: 40)

    private static func search(
        _ numbers: ClosedRange<Int>, next: String? = nil, approved: Bool = false
    ) -> [String: Any] {
        let nodes: [[String: Any]] = numbers.map { number in
            let checks = number == 1 ? [check(run: 10), check(run: 20, active: true)] : []
            let comment: [String: Any] = [
                "url": "https://github.com/\(repository)/pull/\(number)#fixture-review-comment",
                "bodyText": "Fixture review comment", "createdAt": date, "author": ["login": "fixture-reviewer"],
            ]
            let verdict = number == 1 ? "PENDING" : "SUCCESS"
            return [
                "__typename": "PullRequest", "repository": ["nameWithOwner": repository], "number": number,
                "title": "Fixture PR \(number)", "url": "https://github.com/\(repository)/pull/\(number)",
                "isDraft": false, "createdAt": date, "updatedAt": date, "mergeable": "MERGEABLE",
                "reviewDecision": number == 1 && approved ? "APPROVED" : "REVIEW_REQUIRED",
                "reviewThreads": ["nodes": [["isResolved": false, "isOutdated": false, "path": "File1.swift", "comments": ["nodes": [comment]]]]],
                "statusCheckRollup": ["state": verdict, "contexts": ["nodes": checks]],
            ]
        }
        var result = connection(nodes, next: next)
        result["issueCount"] = 100
        return ["data": ["search": result]]
    }

    private static func notificationPullRequests(approved: Bool) -> [String: Any] {
        let nodes: [[String: Any]] = (1...100).map { number in
            [
                "number": number, "title": "Fixture PR \(number)",
                "url": "https://github.com/\(repository)/pull/\(number)",
                "reviewDecision": number == 1 && approved ? "APPROVED" : "REVIEW_REQUIRED",
            ]
        }
        var pullRequests = connection(nodes)
        pullRequests["totalCount"] = nodes.count
        return ["data": ["repository": ["isArchived": false, "pullRequests": pullRequests]]]
    }

    private static func check(run: Int, active: Bool = false) -> [String: Any] {
        var check: [String: Any] = [
            "__typename": "CheckRun", "name": "Fixture workflow \(run)", "status": active ? "IN_PROGRESS" : "COMPLETED",
            "checkSuite": [
                "app": ["slug": "github-actions"],
                "workflowRun": ["databaseId": run, "workflow": ["name": "Fixture workflow \(run)"]],
            ],
        ]
        if !active {
            check["completedAt"] = date
            check["conclusion"] = "SUCCESS"
        }
        return check
    }

    private static func job(_ number: Int, active: Bool = false) -> [String: Any] {
        var job: [String: Any] = [
            "id": number, "name": "Fixture job \(number)", "status": active ? "in_progress" : "completed",
            "html_url": "https://github.com/\(repository)/actions/jobs/\(number)",
            "steps": [["number": 1, "name": "Fixture step", "status": active ? "in_progress" : "completed"]],
        ]
        if !active { job["conclusion"] = "success" }
        return job
    }

    private static func catalog(_ numbers: ClosedRange<Int>, next: String? = nil) -> [String: Any] {
        let files: [[String: Any]] = numbers.map {
            ["path": "File\($0).swift", "additions": 1, "deletions": 1, "changeType": "MODIFIED", "viewerViewedState": "UNVIEWED"]
        }
        var pullRequest: [String: Any] = revision
        pullRequest["changedFiles"] = 101
        pullRequest["files"] = connection(files, next: next)
        return detail(pullRequest)
    }

    private static func patches(_ numbers: ClosedRange<Int>) -> [[String: String]] {
        numbers.map { ["filename": "File\($0).swift", "sha": "blob\($0)", "patch": "@@ -1 +1 @@\n-old\n+new"] }
    }

    private static func connection(_ nodes: [[String: Any]], next: String? = nil) -> [String: Any] {
        var pageInfo: [String: Any] = ["hasNextPage": next != nil]
        pageInfo["endCursor"] = next
        return ["nodes": nodes, "pageInfo": pageInfo]
    }

    private static func detail(_ pullRequest: [String: Any]) -> [String: Any] {
        ["data": ["repository": ["pullRequest": pullRequest]]]
    }
}
