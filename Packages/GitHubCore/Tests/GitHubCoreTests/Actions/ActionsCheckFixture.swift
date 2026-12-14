import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import GitHubCore

actor ActionsCheckFixture: ActionsLogHTTPTransport {
    static let head = String(repeating: "a", count: 40)
    static let storage = "https://productionresultssa18.blob.core.windows.net/synthetic/log.txt?sig=fixture%2Bquery"

    struct LogRequest: Sendable {
        let api: Bool
        let bound: Int
        let bearer: Bool
        let cookiesDisabled: Bool
        let hasCookie: Bool
        let signedQueryIntact: Bool
    }

    private(set) var logRequests: [LogRequest] = []
    private(set) var writes: [String] = []
    private var redirectStatus = 302
    private var redirect = ActionsCheckFixture.storage
    private var downloadStatus = 200
    private var syntheticBytes = Data(repeating: 65, count: 40)
    private var permission = "WRITE"
    private var workflowAttempt = 3
    private var createdAt = Date.now
    private var workflowStatus = "completed"
    private var workflowConclusion: String? = "failure"
    private var postStatus = 201
    private var head = ActionsCheckFixture.head
    private var holdPost = false
    private var postGate: CheckedContinuation<Void, Never>?
    private var holdStorage = false
    private var storageGate: CheckedContinuation<Void, Never>?
    private var holdChecks = false
    private var checkGates: [CheckedContinuation<Void, Never>] = []

    var isPostHeld: Bool { postGate != nil }
    var isStorageHeld: Bool { storageGate != nil }
    var heldChecks: Int { checkGates.count }

    func setRedirect(_ url: String, status: Int = 302) {
        redirect = url
        redirectStatus = status
    }

    func setDownload(_ status: Int, bytes: Data = Data(repeating: 65, count: 40)) {
        downloadStatus = status
        syntheticBytes = bytes
    }

    func setPermission(_ value: String) { permission = value }
    func setPostStatus(_ status: Int) { postStatus = status }
    func setCreationDate(_ date: Date) { createdAt = date }
    func setHead(_ value: String) { head = value }
    func setRun(attempt: Int, status: String, conclusion: String?) {
        workflowAttempt = attempt
        workflowStatus = status
        workflowConclusion = conclusion
    }

    func gatePost() { holdPost = true }
    func gateLogDownload() { holdStorage = true }
    func gateCheckReads() { holdChecks = true }

    func releasePost() {
        holdPost = false
        postGate?.resume()
        postGate = nil
    }

    func releaseStorage() {
        holdStorage = false
        storageGate?.resume()
        storageGate = nil
    }

    func releaseChecks() {
        holdChecks = false
        checkGates.forEach { $0.resume() }
        checkGates.removeAll()
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        let url = request.url!
        let path = url.path
        var status = 200
        let body: [String: Any]
        if path == "/graphql" {
            let payload = try JSONSerialization.jsonObject(with: request.httpBody!) as? [String: Any]
            let query = payload?["query"] as? String ?? ""
            if query.contains("headRefOid statusCheckRollup") {
                let url = "https://github.com/fixture/project/runs/50"
                let nodes: [[String: Any]] = [[
                    "__typename": "CheckRun", "name": "GitHub Actions", "status": "COMPLETED", "conclusion": "FAILURE",
                    "detailsUrl": url, "checkSuite": ["app": ["slug": "github-actions"]]
                ], [
                    "__typename": "StatusContext", "context": "External", "state": "SUCCESS", "targetUrl": url
                ]]
                body = envelope(["headRefOid": head, "statusCheckRollup": ["contexts": ["nodes": nodes]]])
            } else if query.contains("contexts(") {
                if holdChecks { await withCheckedContinuation { checkGates.append($0) } }
                let check: [String: Any] = [
                    "name": "CI", "id": "check-node", "status": "COMPLETED", "conclusion": "FAILURE",
                    "detailsUrl": "https://github.com/fixture/project/actions/runs/99/job/50",
                    "checkSuite": ["app": ["slug": "github-actions"]]
                ]
                let contexts: [String: Any] = ["nodes": [check], "pageInfo": ["hasNextPage": false]]
                let commit = ["statusCheckRollup": ["contexts": contexts]]
                body = envelope(["headRefOid": head, "commits": ["nodes": [["commit": commit]]]])
            } else {
                body = envelope(["headRefOid": head, "repository": ["viewerPermission": permission]])
            }
        } else if request.httpMethod == "POST", path.hasSuffix("/rerun-failed-jobs") || path.hasSuffix("/rerun") {
            writes.append(path)
            if path.hasSuffix("/rerun-failed-jobs"), holdPost { await withCheckedContinuation { postGate = $0 } }
            status = postStatus
            if postStatus == 201 {
                workflowAttempt += 1
                workflowStatus = "queued"
                workflowConclusion = nil
            }
            body = [:]
        } else if path.hasSuffix("/check-runs") || path.hasSuffix("/status") {
            status = 404
            body = [:]
        } else if path.hasSuffix("/actions/runs/99") {
            body = [
                "id": 99, "run_attempt": workflowAttempt, "created_at": createdAt.ISO8601Format(),
                "head_sha": Self.head, "status": workflowStatus,
                "conclusion": workflowConclusion as Any? ?? NSNull(),
                "html_url": "https://github.com/fixture/project/actions/runs/99"
            ]
        } else if path.hasSuffix("/actions/jobs/50") {
            body = [
                "id": 50, "run_id": 99, "run_attempt": 2, "head_sha": Self.head,
                "status": "completed", "conclusion": "failure"
            ]
        } else {
            throw URLError(.unsupportedURL)
        }
        return (
            try JSONSerialization.data(withJSONObject: body),
            HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: nil)!
        )
    }

    func actionsLogResponse(for request: URLRequest, limit: Int) async throws -> ActionsLogHTTPResponse {
        let url = request.url!
        let api = url.host == "api.example.test"
        logRequests.append(LogRequest(
            api: api, bound: limit, bearer: request.value(forHTTPHeaderField: "Authorization") != nil,
            cookiesDisabled: !request.httpShouldHandleCookies,
            hasCookie: request.value(forHTTPHeaderField: "Cookie") != nil,
            signedQueryIntact: url.absoluteString == Self.storage
        ))
        if api {
            return ActionsLogHTTPResponse(response: HTTPURLResponse(
                url: url, statusCode: redirectStatus, httpVersion: nil,
                headerFields: ["Location": redirect, "Set-Cookie": "synthetic=ignored"]
            )!)
        }
        if holdStorage { await withCheckedContinuation { storageGate = $0 } }
        return ActionsLogHTTPResponse(response: HTTPURLResponse(
            url: url, statusCode: downloadStatus, httpVersion: nil, headerFields: ["Content-Type": "text/plain"]
        )!, bytes: syntheticBytes.prefix(limit), isTruncated: syntheticBytes.count > limit)
    }

    private func envelope(_ pullRequest: [String: Any]) -> [String: Any] {
        ["data": ["repository": ["pullRequest": pullRequest]]]
    }
}
