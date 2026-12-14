import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
import GitHubCore

final class ActionsInsightsTests: XCTestCase {
    private let support = ActionsTestSupport()

    func testPreviousMonthUsesPreviousCalendarMonth() throws {
        let now = try XCTUnwrap(parseDate("2026-04-15T12:00:00Z"))

        let interval = ActionsInsightsPeriod.previousMonth.dateInterval(
            containing: now,
            calendar: calendar
        )

        XCTAssertEqual(interval.start, try XCTUnwrap(parseDate("2026-03-01T00:00:00Z")))
        XCTAssertEqual(interval.end, try XCTUnwrap(parseDate("2026-04-01T00:00:00Z")))
    }

    func testWorkflowInsightsAggregateCompletedRuns() async throws {
        let workflowRunsJSON = Data(
            """
            {
              "total_count": 3,
              "workflow_runs": [
                {
                  "id": 101,
                  "name": "CI",
                  "status": "completed",
                  "conclusion": "success",
                  "html_url": "https://github.com/cli/cli/actions/runs/101",
                  "created_at": "2026-04-01T10:00:00Z",
                  "run_started_at": "2026-04-01T10:00:00Z",
                  "updated_at": "2026-04-01T10:10:00Z"
                },
                {
                  "id": 102,
                  "name": "CI",
                  "status": "completed",
                  "conclusion": "failure",
                  "html_url": "https://github.com/cli/cli/actions/runs/102",
                  "created_at": "2026-04-02T11:00:00Z",
                  "run_started_at": "2026-04-02T11:00:00Z",
                  "updated_at": "2026-04-02T11:20:00Z"
                },
                {
                  "id": 103,
                  "name": "CI",
                  "status": "queued",
                  "conclusion": null,
                  "html_url": "https://github.com/cli/cli/actions/runs/103",
                  "created_at": "2026-04-03T12:00:00Z",
                  "run_started_at": null,
                  "updated_at": "2026-04-03T12:00:00Z"
                }
              ]
            }
            """.utf8
        )
        let transport = StubActionsHTTPTransport(
            results: [
                .success(
                    data: workflowRunsJSON,
                    response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/workflows/10/runs", statusCode: 200)
                )
            ]
        )
        let client = support.makeClient(transport: transport)
        let asOf = try XCTUnwrap(parseDate("2026-04-15T12:00:00Z"))
        var insightsCalendar = calendar
        insightsCalendar.timeZone = try XCTUnwrap(TimeZone(secondsFromGMT: 14 * 60 * 60))

        let dashboard = try await client.loadActionsInsights(
            repository: support.repository,
            workflow: ActionsWorkflowItem(id: 10, name: "CI", path: ".github/workflows/ci.yml", state: "active"),
            period: .last30Days,
            maximumWorkflowRunCount: 1_000,
            maximumJobPageCount: 10,
            calendar: insightsCalendar,
            asOf: asOf
        )
        let requests = await transport.recordedRequests()

        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(requests[0].url?.path, "/repos/cli/cli/actions/workflows/10/runs")
        XCTAssertEqual(requests[0].url?.query?.contains("per_page=100"), true)
        XCTAssertEqual(requests[0].url?.query?.contains("created="), true)
        XCTAssertEqual(dashboard.dateInterval.end, asOf)
        XCTAssertEqual(dashboard.summary.totalCount, 2)
        XCTAssertEqual(dashboard.summary.successCount, 1)
        XCTAssertEqual(dashboard.summary.failureCount, 1)
        XCTAssertEqual(dashboard.summary.averageDurationSeconds, 900)
        XCTAssertEqual(dashboard.dataPoints.map(\.date), [
            try XCTUnwrap(parseDate("2026-04-01T10:00:00Z")),
            try XCTUnwrap(parseDate("2026-04-02T10:00:00Z"))
        ])
    }

    func testJobInsightsUseSelectedJobTimestamps() async throws {
        let workflowRunsJSON = Data(
            """
            {
              "total_count": 2,
              "workflow_runs": [
                {
                  "id": 101,
                  "name": "CI",
                  "status": "completed",
                  "conclusion": "success",
                  "html_url": "https://github.com/cli/cli/actions/runs/101",
                  "created_at": "2026-04-01T10:00:00Z",
                  "run_started_at": "2026-04-01T10:00:00Z",
                  "updated_at": "2026-04-01T10:10:00Z"
                },
                {
                  "id": 102,
                  "name": "CI",
                  "status": "completed",
                  "conclusion": "failure",
                  "html_url": "https://github.com/cli/cli/actions/runs/102",
                  "created_at": "2026-04-02T11:00:00Z",
                  "run_started_at": "2026-04-02T11:00:00Z",
                  "updated_at": "2026-04-02T11:20:00Z"
                }
              ]
            }
            """.utf8
        )
        let firstJobsJSON = Data(
            """
            {
              "total_count": 2,
              "jobs": [
                {
                  "id": 201,
                  "name": "Build",
                  "html_url": "https://github.com/cli/cli/actions/runs/101/job/201",
                  "status": "completed",
                  "conclusion": "success",
                  "created_at": "2026-04-01T10:01:00Z",
                  "started_at": "2026-04-01T10:02:00Z",
                  "completed_at": "2026-04-01T10:07:00Z",
                  "steps": []
                },
                {
                  "id": 202,
                  "name": "Test",
                  "html_url": "https://github.com/cli/cli/actions/runs/101/job/202",
                  "status": "completed",
                  "conclusion": "success",
                  "created_at": "2026-04-01T10:01:00Z",
                  "started_at": "2026-04-01T10:02:00Z",
                  "completed_at": "2026-04-01T10:08:00Z",
                  "steps": []
                }
              ]
            }
            """.utf8
        )
        let secondJobsJSON = Data(
            """
            {
              "total_count": 1,
              "jobs": [
                {
                  "id": 203,
                  "name": "Build",
                  "html_url": "https://github.com/cli/cli/actions/runs/102/job/203",
                  "status": "completed",
                  "conclusion": "failure",
                  "created_at": "2026-04-02T11:01:00Z",
                  "started_at": "2026-04-02T11:03:00Z",
                  "completed_at": "2026-04-02T11:23:00Z",
                  "steps": []
                }
              ]
            }
            """.utf8
        )
        let transport = RoutingActionsHTTPTransport { request in
            switch request.url?.path {
            case "/repos/cli/cli/actions/runs/101/jobs": return firstJobsJSON
            case "/repos/cli/cli/actions/runs/102/jobs": return secondJobsJSON
            default: return workflowRunsJSON
            }
        }
        let client = support.makeClient(transport: transport)

        let dashboard = try await client.loadActionsInsights(
            repository: support.repository,
            workflow: ActionsWorkflowItem(id: 10, name: "CI", path: ".github/workflows/ci.yml", state: "active"),
            jobName: "Build",
            period: .last30Days,
            maximumWorkflowRunCount: 1_000,
            maximumJobPageCount: 10,
            calendar: calendar,
            asOf: try XCTUnwrap(parseDate("2026-04-15T12:00:00Z"))
        )
        let requests = await transport.recordedRequests()

        XCTAssertEqual(requests.first?.url?.path, "/repos/cli/cli/actions/workflows/10/runs")
        XCTAssertEqual(
            Set(requests.compactMap(\.url?.path)),
            [
                "/repos/cli/cli/actions/workflows/10/runs",
                "/repos/cli/cli/actions/runs/101/jobs",
                "/repos/cli/cli/actions/runs/102/jobs"
            ]
        )
        XCTAssertEqual(dashboard.summary.totalCount, 2)
        XCTAssertEqual(dashboard.summary.successCount, 1)
        XCTAssertEqual(dashboard.summary.failureCount, 1)
        XCTAssertEqual(dashboard.summary.averageDurationSeconds, 750)
    }

    func testWorkflowRunLimitAppliesPerLoadUsingTheClientClock() async throws {
        let transport = RoutingActionsHTTPTransport { request in
            let page = request.url?.query?.contains("page=2") == true ? 2 : 1
            let ids = page == 1 ? Array(1...100) : Array(101...150)
            return Payloads().workflowRunsPayload(total: 150, ids: ids)
        }
        let now = try XCTUnwrap(parseDate("2026-04-15T12:00:00Z"))
        let client = support.makeClient(transport: transport, now: { now })
        let workflow = ActionsWorkflowItem(id: 10, name: "CI", path: ".github/workflows/ci.yml", state: "active")

        let capped = try await client.loadActionsInsights(
            repository: support.repository,
            workflow: workflow,
            period: .last30Days,
            maximumWorkflowRunCount: 10,
            maximumJobPageCount: 10,
            calendar: calendar
        )
        let dashboard = try await client.loadActionsInsights(
            repository: support.repository,
            workflow: workflow,
            period: .last30Days,
            maximumWorkflowRunCount: 1_000,
            maximumJobPageCount: 10,
            calendar: calendar
        )
        let requests = await transport.recordedRequests()

        XCTAssertEqual(requests.count, 3)
        XCTAssertEqual(capped.dateInterval.end, now)
        XCTAssertEqual(capped.summary.totalCount, 10)
        XCTAssertTrue(capped.isWorkflowRunResultCapped)
        XCTAssertEqual(dashboard.summary.totalCount, 150)
        XCTAssertFalse(dashboard.isWorkflowRunResultCapped)
    }

    func testJobsForCompletedRunsAreCachedOnlyForCurrentCredentials() async throws {
        let transport = RoutingActionsHTTPTransport { request in
            if request.url?.path.hasSuffix("/jobs") == true {
                return Payloads().jobsPayload(runID: 1)
            }
            return Payloads().workflowRunsPayload(total: 1, ids: [1])
        }
        let credentials = SwitchingActionsCredentials()
        let repository = support.repository
        let workflow = ActionsWorkflowItem(id: 10, name: "CI", path: ".github/workflows/ci.yml", state: "active")
        let now = try XCTUnwrap(parseDate("2026-04-15T12:00:00Z"))
        let client = support.makeClient(transport: transport, credentials: credentials, now: { now })

        for token in ["first", "first", "second"] {
            credentials.setToken(token)
            let dashboard = try await client.loadActionsInsights(
                repository: repository,
                workflow: workflow,
                jobName: "Build",
                period: .last30Days,
                maximumWorkflowRunCount: 1_000,
                maximumJobPageCount: 10,
                calendar: calendar
            )
            XCTAssertEqual(dashboard.summary.totalCount, 1)
        }
        let jobRequests = await transport.recordedRequests().filter { $0.url?.path.hasSuffix("/jobs") == true }

        XCTAssertEqual(jobRequests.map { $0.value(forHTTPHeaderField: "Authorization") }, ["Bearer first", "Bearer second"])
    }

    func testCachedRESTJobsRespectEachCallPageLimit() async throws {
        let transport = RoutingActionsHTTPTransport { request in
            guard request.url?.path.hasSuffix("/jobs") == true else {
                return Payloads().workflowRunsPayload(total: 1, ids: [1])
            }
            let ids = request.url?.query == "per_page=100&page=2" ? [101] : Array(1...100)
            return Payloads().jobsPayload(runID: 1, total: 101, ids: ids)
        }
        let now = try XCTUnwrap(parseDate("2026-04-15T12:00:00Z"))
        let client = support.makeClient(transport: transport, now: { now })
        let workflow = ActionsWorkflowItem(id: 10, name: "CI", path: ".github/workflows/ci.yml", state: "active")

        for pageLimit in [1, 2, 1, 2] {
            let dashboard = try await client.loadActionsInsights(
                repository: support.repository,
                workflow: workflow,
                jobName: "Build",
                period: .last30Days,
                maximumWorkflowRunCount: 1,
                maximumJobPageCount: pageLimit,
                calendar: calendar
            )
            XCTAssertEqual(dashboard.summary.totalCount, pageLimit == 1 ? 100 : 101)
            XCTAssertEqual(dashboard.isJobResultCapped, pageLimit == 1)
        }
        let jobRequests = await transport.recordedRequests().filter { $0.url?.path.hasSuffix("/jobs") == true }

        XCTAssertEqual(jobRequests.compactMap(\.url?.query), [
            "per_page=100&page=1",
            "per_page=100&page=1",
            "per_page=100&page=2"
        ])
    }

    func testJobInsightsBatchRunsIntoFewGraphQLRequests() async throws {
        let runCount = 120
        let transport = RoutingActionsHTTPTransport { request in
            if request.url?.path == "/graphql" {
                let body = try XCTUnwrap(request.httpBody)
                let payload = try JSONDecoder().decode(JobsBatchRequest.self, from: body)
                let nodes = payload.variables.ids.map { _ in
                    """
                    {"checkSuite": {"checkRuns": {"totalCount": 2, "nodes": [
                      {"name": "Build", "status": "COMPLETED", "conclusion": "SUCCESS",
                       "startedAt": "2026-04-01T10:00:00Z", "completedAt": "2026-04-01T10:10:00Z"},
                      {"name": "Lint", "status": "COMPLETED", "conclusion": "FAILURE",
                       "startedAt": "2026-04-01T10:00:00Z", "completedAt": "2026-04-01T10:01:00Z"}]}}}
                    """
                }.joined(separator: ",")
                return Data("{\"data\": {\"nodes\": [\(nodes)]}}".utf8)
            }
            let page = request.url?.query?.contains("page=2") == true ? 2 : 1
            let ids = page == 1 ? Array(1...100) : Array(101...runCount)
            return Payloads().workflowRunsPayload(total: runCount, ids: ids, includeNodeIDs: true)
        }
        let client = support.makeClient(transport: transport)
        let repository = support.repository
        let workflow = ActionsWorkflowItem(id: 10, name: "CI", path: ".github/workflows/ci.yml", state: "active")
        let now = try XCTUnwrap(parseDate("2026-04-15T12:00:00Z"))

        let dashboard = try await client.loadActionsInsights(
            repository: repository,
            workflow: workflow,
            jobName: "build",
            period: .last30Days,
            maximumWorkflowRunCount: 1_000,
            maximumJobPageCount: 10,
            calendar: calendar,
            asOf: now
        )
        let again = try await client.loadActionsInsights(
            repository: repository,
            workflow: workflow,
            jobName: "Build",
            period: .last30Days,
            maximumWorkflowRunCount: 1_000,
            maximumJobPageCount: 1,
            calendar: calendar,
            asOf: now
        )
        let requests = await transport.recordedRequests()
        let graphQLRequests = requests.filter { $0.url?.path == "/graphql" }
        let jobRESTRequests = requests.filter { $0.url?.path.hasSuffix("/jobs") == true }

        XCTAssertEqual(graphQLRequests.count, 3) // 120 runs / 50 per batch, then fully cached
        XCTAssertEqual(jobRESTRequests.count, 0)
        XCTAssertEqual(dashboard.summary.totalCount, runCount)
        XCTAssertEqual(dashboard.summary.successCount, runCount)
        XCTAssertEqual(dashboard.summary.averageDurationSeconds, 600)
        XCTAssertEqual(dashboard, again)
    }

    func testGraphQLJobCacheRefetchesIncompleteSlicesAndRetainsCompleteCappedSlices() async throws {
        let runIDs = Array(1...7)
        let completedJob = """
        {"name":"Build","status":"COMPLETED","conclusion":"SUCCESS",
         "startedAt":"2026-04-01T10:00:00Z","completedAt":"2026-04-01T10:10:00Z"}
        """
        let unfinishedJob = #"{"name":"Build","status":"IN_PROGRESS"}"#

        func checkRuns(total: Int, nodes: [String]) -> String {
            """
            {"checkSuite":{"checkRuns":{"totalCount":\(total),"nodes":[\(nodes.joined(separator: ","))]}}}
            """
        }

        func batchResponse(_ nodes: [String]) -> StubActionsHTTPTransport.Result {
            .success(
                data: Data("{\"data\":{\"nodes\":[\(nodes.joined(separator: ","))]}}".utf8),
                response: support.httpResponse(url: "https://actions-api.example.test/graphql", statusCode: 200)
            )
        }

        let completeRun = checkRuns(total: 1, nodes: [completedJob])
        let runResponse = StubActionsHTTPTransport.Result.success(
            data: Payloads().workflowRunsPayload(total: runIDs.count, ids: runIDs, includeNodeIDs: true),
            response: support.httpResponse(
                url: "https://actions-api.example.test/repos/cli/cli/actions/workflows/10/runs",
                statusCode: 200
            )
        )
        let transport = StubActionsHTTPTransport(results: [
            runResponse,
            batchResponse([
                "null",
                #"{"checkSuite":{"checkRuns":{"totalCount":1,"nodes":null}}}"#,
                checkRuns(total: 2, nodes: [completedJob]),
                checkRuns(total: 1, nodes: ["null"]),
                checkRuns(total: 1, nodes: [unfinishedJob]),
                completeRun,
                checkRuns(total: 101, nodes: Array(repeating: completedJob, count: 100))
            ]),
            runResponse,
            batchResponse([
                completeRun,
                completeRun,
                checkRuns(total: 2, nodes: [completedJob, completedJob]),
                completeRun,
                completeRun
            ]),
            runResponse
        ])
        let now = try XCTUnwrap(parseDate("2026-04-15T12:00:00Z"))
        let client = support.makeClient(transport: transport, now: { now })
        let workflow = ActionsWorkflowItem(id: 10, name: "CI", path: ".github/workflows/ci.yml", state: "active")

        for expectedJobCount in [102, 107, 107] {
            let dashboard = try await client.loadActionsInsights(
                repository: support.repository,
                workflow: workflow,
                jobName: "Build",
                period: .last30Days,
                maximumWorkflowRunCount: runIDs.count,
                maximumJobPageCount: 1,
                calendar: calendar
            )
            XCTAssertEqual(dashboard.summary.totalCount, expectedJobCount)
            XCTAssertTrue(dashboard.isJobResultCapped)
        }

        let requests = await transport.recordedRequests().filter { $0.url?.path == "/graphql" }
        let batches = try requests.map { request in
            try JSONDecoder().decode(JobsBatchRequest.self, from: XCTUnwrap(request.httpBody)).variables.ids
        }
        XCTAssertEqual(batches, [runIDs.map { "WFR_\($0)" }, (1...5).map { "WFR_\($0)" }])
    }

    private struct JobsBatchRequest: Decodable {
        let variables: Variables

        struct Variables: Decodable {
            let ids: [String]
        }
    }

    private struct Payloads: Sendable {
        func workflowRunsPayload(total: Int, ids: [Int], includeNodeIDs: Bool = false) -> Data {
            let runs = ids.map { id in
                """
                {"id": \(id), \(includeNodeIDs ? "\"node_id\": \"WFR_\(id)\"," : "") "name": "CI", "status": "completed", "conclusion": "success",
                 "html_url": "https://github.com/cli/cli/actions/runs/\(id)",
                 "created_at": "2026-04-01T10:00:00Z", "run_started_at": "2026-04-01T10:00:00Z",
                 "updated_at": "2026-04-01T10:10:00Z"}
                """
            }.joined(separator: ",")
            return Data("{\"total_count\": \(total), \"workflow_runs\": [\(runs)]}".utf8)
        }

        func jobsPayload(runID: Int, total: Int = 1, ids: [Int] = [9]) -> Data {
            let jobs = ids.map { id in
                """
                {"id": \(id), "name": "Build",
                 "html_url": "https://github.com/cli/cli/actions/runs/\(runID)/job/\(id)",
                 "status": "completed", "conclusion": "success",
                 "created_at": "2026-04-01T10:01:00Z", "started_at": "2026-04-01T10:02:00Z",
                 "completed_at": "2026-04-01T10:07:00Z", "steps": []}
                """
            }.joined(separator: ",")
            return Data("{\"total_count\": \(total), \"jobs\": [\(jobs)]}".utf8)
        }
    }

    private func parseDate(_ value: String) -> Date? {
        ISO8601DateFormatter().date(from: value)
    }

    private var calendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0)!
        return calendar
    }
}
