import Foundation
import GitHubCore
import XCTest

actor BackendXPCFeatureParityHTTP: ActionsLogHTTPTransport {
    private let baseline: GitHubRequestBaselineTransport
    private let jobCount: Int
    private let losesRetryReply: Bool
    private let permission: String
    private var attempt = 2
    private(set) var requests: [URLRequest] = []

    init(jobCount: Int = 31, losesRetryReply: Bool = false, permission: String = "WRITE") throws {
        baseline = try GitHubRequestBaselineTransport()
        self.jobCount = jobCount
        self.losesRetryReply = losesRetryReply
        self.permission = permission
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        requests.append(request)
        let url = try XCTUnwrap(request.url)
        switch url.path {
        case "/user/repos":
            return try response(url, [["full_name": "fixture/project"]])
        case "/repos/fixture/project/actions/runs/10":
            return try response(url, [
                "id": 10, "run_attempt": attempt, "created_at": "2026-10-10T00:00:00Z",
                "head_sha": head, "status": "completed", "conclusion": "failure"
            ])
        case "/repos/fixture/project/actions/jobs/1":
            return try response(url, [
                "id": 1, "run_id": 10, "run_attempt": 1, "head_sha": head,
                "status": "completed", "conclusion": "failure",
                "html_url": "https://github.com/fixture/project/actions/runs/10/job/1"
            ])
        case "/repos/fixture/project/actions/runs/10/rerun-failed-jobs", "/repos/fixture/project/actions/jobs/1/rerun":
            XCTAssertEqual(request.httpMethod, "POST")
            if losesRetryReply {
                attempt += 1
                throw URLError(.networkConnectionLost)
            }
            return try response(url, [:], status: 201)
        case "/repos/fixture/project/actions/runs/10/jobs":
            let page = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first(where: { $0.name == "page" })?.value
            let start = ((page.flatMap(Int.init) ?? 1) - 1) * 30 + 1
            guard (1...jobCount).contains(start) else { throw URLError(.badServerResponse) }
            let ids = start...min(start + 29, jobCount)
            return try response(url, ["total_count": jobCount, "jobs": ids.map(job)])
        case "/repos/fixture/project/actions/runs/10/attempts/\(attempt)/jobs":
            return try response(url, ["total_count": 1, "jobs": [job(1)]])
        case "/repos/fixture/project/commits/\(head)/status":
            return try response(url, [
                "sha": head,
                "statuses": [["context": "External CI", "state": "success", "target_url": "https://ci.example.test/run"]]
            ])
        case "/graphql":
            let query = try JSONDecoder().decode(GraphQL.self, from: XCTUnwrap(request.httpBody)).query
            if query.contains("viewerPermission"), !query.contains("title body bodyHTML") {
                return try response(url, detail(["headRefOid": head, "repository": ["viewerPermission": permission]]))
            }
            if query.contains("contexts(") {
                let checks: [String: Any] = [
                    "nodes": [[
                        "__typename": "CheckRun", "id": "fixture-check", "name": "Fixture job", "status": "COMPLETED",
                        "conclusion": "FAILURE", "detailsUrl": "https://github.com/fixture/project/actions/runs/10/job/1",
                        "checkSuite": ["app": ["slug": "github-actions"]]
                    ]],
                    "pageInfo": ["hasNextPage": false]
                ]
                return try response(url, detail([
                    "headRefOid": head,
                    "commits": ["nodes": [["commit": ["statusCheckRollup": ["contexts": checks]]]]]
                ]))
            }
        default: break
        }
        return try await baseline.data(for: request)
    }

    func approveFirstPullRequest() async {
        await baseline.approveFirstPullRequest()
    }

    func actionsLogResponse(for request: URLRequest, limit: Int) async throws -> ActionsLogHTTPResponse {
        requests.append(request)
        let url = try XCTUnwrap(request.url)
        if url.path.hasSuffix("/logs") {
            XCTAssertEqual(limit, 0)
            XCTAssertTrue(request.value(forHTTPHeaderField: "Authorization")?.hasPrefix("Bearer ") == true)
            return ActionsLogHTTPResponse(response: try XCTUnwrap(HTTPURLResponse(
                url: url, statusCode: 302, httpVersion: nil,
                headerFields: ["Location": "https://results-receiver.actions.githubusercontent.com/log?sig=fixture"]
            )))
        }
        XCTAssertEqual(limit, 64 * 1024)
        XCTAssertNil(request.value(forHTTPHeaderField: "Authorization"))
        let response = try XCTUnwrap(HTTPURLResponse(
            url: url, statusCode: 200, httpVersion: nil, headerFields: ["Content-Type": "text/plain"]
        ))
        let lines = (1...500).map { "fixture line \($0)" }.joined(separator: "\n")
        return ActionsLogHTTPResponse(response: response, bytes: Data(lines.utf8), isTruncated: true)
    }

    private var head: String { String(repeating: "a", count: 40) }

    private func job(_ id: Int) -> [String: Any] {
        [
            "id": id, "name": "Fixture job \(id)", "status": "completed", "conclusion": "failure",
            "html_url": "https://github.com/fixture/project/actions/runs/10/job/\(id)",
            "steps": [["number": 2, "name": "Fixture step", "status": "completed", "conclusion": "failure"]]
        ]
    }

    private func detail(_ pullRequest: [String: Any]) -> [String: Any] {
        ["data": ["repository": ["pullRequest": pullRequest]]]
    }

    private func response(_ url: URL, _ body: Any, status: Int = 200) throws -> (Data, URLResponse) {
        (try JSONSerialization.data(withJSONObject: body), try XCTUnwrap(HTTPURLResponse(
            url: url, statusCode: status, httpVersion: nil, headerFields: nil
        )))
    }

    private struct GraphQL: Decodable { let query: String }
}
