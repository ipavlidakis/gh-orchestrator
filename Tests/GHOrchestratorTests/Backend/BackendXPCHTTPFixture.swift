import Foundation
import GitHubCore

actor BackendXPCHTTPFixture: GitHubHTTPTransport {
    enum Route: Equatable { case listing, repositories, conversation, revision, files, patch(Int), actions, rerun, comment, confirmation }

    static let path = "File2100.swift"
    static let knownCommentID = "known-comment"
    static let postedCommentID = "new-comment"
    static let patch = "@@ -1,6000 +1,6000 @@\n" + (1...6000).map { " line \($0) of the selected fixture file\n" }.joined()
    private static let head = String(repeating: "a", count: 40)
    private static let base = String(repeating: "b", count: 40)
    private static let reference = ["id": "fixture-pr", "headRefOid": head, "baseRefOid": base]
    private static let date = "2026-10-10T00:00:00Z"

    private let baseline: GitHubRequestBaselineTransport
    private(set) var routes: [Route] = []
    private(set) var listingBytes = 0
    private var postedComment: String?
    private var knownComment: String?
    private var showPostedComment = true
    private var holdDiscovery = false
    private var rejectsDiscovery = false
    private var pendingDiscovery: CheckedContinuation<Void, Never>?

    init() throws { baseline = try GitHubRequestBaselineTransport() }

    func seedKnownComment(_ body: String, showPostedComment: Bool) {
        knownComment = body
        self.showPostedComment = showPostedComment
    }

    func holdNextDiscovery() { holdDiscovery = true }
    func rejectDiscovery() { rejectsDiscovery = true }
    var discoveryIsPending: Bool { pendingDiscovery != nil }

    func releaseDiscovery() {
        pendingDiscovery?.resume()
        pendingDiscovery = nil
        holdDiscovery = false
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        guard let url = request.url, url.host == "api.example.test" else { throw URLError(.unsupportedURL) }
        if url.path == "/graphql" { return try await graphQL(request, url: url) }
        switch url.path {
        case "/user/repos":
            routes.append(.repositories)
            if rejectsDiscovery { return try response(["message": "Revoked fixture"], url: url, status: 401) }
            if holdDiscovery {
                await withCheckedContinuation { pendingDiscovery = $0 }
                try Task.checkCancellation()
            }
            return try response([["full_name": "fixture/project"]], url: url)
        case "/repos/fixture/project/pulls/1/files":
            let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems
            guard let page = query?.first(where: { $0.name == "page" })?.value.flatMap(Int.init), page == 21 else {
                throw URLError(.unsupportedURL)
            }
            routes.append(.patch(page))
            return try response([["filename": Self.path, "sha": Self.head, "patch": Self.patch]], url: url)
        case "/repos/fixture/project/actions/jobs/50":
            routes.append(.actions)
            return try response([
                "id": 50, "run_id": 99, "run_attempt": 3, "status": "completed", "conclusion": "failure", "head_sha": Self.head
            ], url: url)
        case "/repos/fixture/project/actions/runs/99":
            routes.append(.actions)
            return try response([
                "id": 99, "run_attempt": 3, "created_at": Self.date, "status": "completed", "conclusion": "failure", "head_sha": Self.head
            ], url: url)
        case "/repos/fixture/project/actions/runs/99/rerun-failed-jobs":
            guard request.httpMethod == "POST" else { throw URLError(.unsupportedURL) }
            routes.append(.rerun)
            return try response([String: String](), url: url, status: 201)
        default:
            throw URLError(.unsupportedURL)
        }
    }

    private func graphQL(_ request: URLRequest, url: URL) async throws -> (Data, URLResponse) {
        guard let data = request.httpBody, let payload = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let query = payload["query"] as? String else { throw URLError(.cannotDecodeContentData) }
        if query.contains("search(query:") {
            let result = try await baseline.data(for: request)
            routes.append(.listing)
            listingBytes += result.0.count
            return result
        }
        if query.contains("addComment(input:") {
            guard let variables = payload["variables"] as? [String: Any], let body = variables["body"] as? String else {
                throw URLError(.cannotDecodeContentData)
            }
            routes.append(.comment)
            postedComment = body
            return try response(["data": ["addComment": ["commentEdge": ["node": commentPayload(body, id: Self.postedCommentID)]]]], url: url)
        }
        if query.contains("comments(last: 50)") {
            routes.append(.confirmation)
            var nodes = knownComment.map { [commentPayload($0, id: Self.knownCommentID)] } ?? []
            if showPostedComment, let postedComment {
                nodes.append(commentPayload(postedComment, id: Self.postedCommentID))
            }
            return try response(envelope(["comments": ["nodes": nodes]]), url: url)
        }
        if query.contains("timelineItems(first:") {
            routes.append(.conversation)
            return try await baseline.data(for: request)
        }
        if query.contains("viewerPermission") {
            routes.append(.actions)
            return try response(envelope(["headRefOid": Self.head, "repository": ["viewerPermission": "WRITE"]]), url: url)
        }
        if query.contains("files(first:") {
            routes.append(.files)
            var fields: [String: Any] = Self.reference
            fields["changedFiles"] = 2100
            fields["files"] = [
                "pageInfo": ["hasNextPage": false], "nodes": [[
                    "path": Self.path, "additions": 0, "deletions": 0, "changeType": "MODIFIED", "viewerViewedState": "UNVIEWED"
                ]]
            ]
            return try response(envelope(fields), url: url)
        }
        if query.contains("id baseRefOid headRefOid") {
            routes.append(.revision)
            return try response(envelope(Self.reference), url: url)
        }
        throw URLError(.unsupportedURL)
    }

    private func response(_ payload: Any, url: URL, status: Int = 200) throws -> (Data, URLResponse) {
        let data = try JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys])
        return (data, HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: nil)!)
    }

    private func envelope(_ fields: [String: Any]) -> [String: Any] {
        ["data": ["repository": ["pullRequest": fields]]]
    }

    private func commentPayload(_ body: String, id: String) -> [String: Any] {
        [
            "id": id, "body": body, "bodyHTML": "<p>Fixture comment</p>", "createdAt": Self.date,
            "url": "https://github.com/fixture/project/pull/1#\(id)", "viewerDidAuthor": true,
            "author": ["login": "fixture", "url": "https://github.com/fixture", "avatarUrl": "https://example.test/fixture.png"]
        ]
    }
}
