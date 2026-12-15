#if RUST_BACKEND_BRIDGE_TESTS
import CryptoKit
import Foundation
import GitHubCore
import Testing
@testable import GHOrchestrator

struct BundledRustViewerFreshReadsFixtureTests {
    private typealias Connection = BundledRustViewerFilesFixtureTests.Connection
    private let required: Set<BackendXPCCapability> = [
        .rustViewerConversationFixture, .rustViewerFreshReadsFixture, .dashboard, .lifecycle, .scopedState, .pullRequests
    ]
    private let after = "a/b\"é\\\t"
    private let issue = PRCommentTarget(id: "IC_fixture_1", pullRequestID: "PR_fixture", kind: .issue)
    private let review = PRCommentTarget(id: "PRRC_fixture_2", pullRequestID: "PR_fixture", kind: .review)

    @Test(.timeLimit(.minutes(1)))
    func signedFreshReadsReuseTheIssuedCursorAndParentAndFenceRetiredPeers() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Connection.connect(
                identity, requiring: required.subtracting([.rustViewerConversationFixture]).union([.rustViewerFilesFixture])
            )
        }
        let first = try await Connection.connect(identity, requiring: required)
        let pid = first.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        #expect(first.peer.capabilities == required)
        let account = UUID()
        try await first.install(account, endpoint: endpoint)
        try await control("enable", endpoint)
        let earlierListings = try await trace(endpoint, at: "dashboard/trace")
        let earlierFiles = try await trace(endpoint, at: "viewer/trace")
        let earlierConversation = try await trace(endpoint, at: "viewer-conversation/trace")

        let subscription = try await first.configureAndSubscribe(refresh: false)
        let reference = try await first.reference(subscription)
        #expect(reference.address == .init(owner: "fixture", repository: "project", number: 1))
        let listings = try await trace(endpoint, at: "dashboard/trace")
        let baseline = try await first.audit(account)
        #expect(listings.count == earlierListings.count + 2 && baseline.attempts == 2)
        try await first.bind(reference, subscription: subscription.id)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await first.read(.comment(issue), reference: reference)
        }
        #expect(try await trace(endpoint).isEmpty)
        try await verifyFileViewed(first, reference: reference, endpoint: endpoint)

        // The signed Files fixture issued a different node. A comment under
        // PR_fixture needs the viewer's successfully decoded summary.
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await first.read(.comment(issue), reference: reference)
        }
        #expect(try await trace(endpoint).count == 7)
        try await loadSummary(first, reference: reference)
        try await verifyEditableComments(first, reference: reference, endpoint: endpoint)

        try await control("hold-review", endpoint)
        let retired = Task { try await first.read(.comment(review), reference: reference) }
        try await control("arrived", endpoint)
        let replacement = try await Connection.connect(identity, requiring: required)
        #expect(replacement.peer.incarnation == first.peer.incarnation)
        #expect(replacement.peer.connectionID != first.peer.connectionID)
        try await replacement.install(account, endpoint: endpoint)
        try await control("release", endpoint)
        await #expect(throws: (any Error).self) { try await retired.value }
        await #expect(throws: (any Error).self) { try await first.read(.comment(review), reference: reference) }
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await replacement.bind(reference, subscription: subscription.id)
        }
        let nextSubscriber = try await replacement.subscribe(.dashboard(.observed))
        let restored = try await replacement.reference(nextSubscriber)
        #expect(restored == reference)
        try await replacement.bind(restored, subscription: nextSubscriber.id)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await replacement.read(.comment(review), reference: restored)
        }
        try await loadSummary(replacement, reference: restored)
        try await verifyReviewComment(replacement, reference: restored)
        _ = try await replacement.client.send(.unsubscribe(nextSubscriber.id), on: replacement.peer)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await replacement.read(.comment(review), reference: restored)
        }

        verifyPinnedTrace(try await trace(endpoint))
        #expect(try await trace(endpoint, at: "dashboard/trace") == listings)
        #expect(try await trace(endpoint, at: "viewer/trace") == earlierFiles)
        let summaries = try await trace(endpoint, at: "viewer-conversation/trace").dropFirst(earlierConversation.count)
        #expect(summaries.compactMap(\.operation) == ["summary", "summary"])
        #expect(summaries.allSatisfy {
            $0.requestSHA256 == "336b1d34c7d62242733bf8bc7ea087de8cfd1158a93bdfface61a6a101ad3b59" &&
                $0.responseSHA256 == "e67e97aa23278aace4096e2b60c4476c9b31c2b4e9c771d4c676e62f8793f746"
        })
        let audit = try await replacement.audit(account)
        #expect(audit.attempts == baseline.attempts + 18)
        #expect(audit.entered == audit.terminal && audit.swiftEntries == 0)
        print("RUST_VIEWER_FRESH_READS_SIGNED appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) audit=\(audit)")
        _ = try await replacement.client.send(.retireAccount(account), on: replacement.peer)
        await first.client.shutdown()
        await replacement.client.shutdown()
    }

    private func verifyFileViewed(_ connection: Connection, reference: BackendXPCReference, endpoint: URL) async throws {
        let first = try await connection.files(reference)
        let next = try first.files.pageInfo.nextCursor()
        let cursor = try #require(next)
        #expect(cursor == after)
        #expect(first.files.nodes.map(\.path) == ["File1.swift"] && first.changedFiles == 2)
        let tail = try await connection.files(reference, after: cursor)
        #expect(tail.revision == first.revision && tail.files.nodes.map(\.path) == ["File2.swift"])
        #expect(!tail.files.nodes.contains(where: \.isViewed))

        let page = BackendXPCViewerPatchPage(id: UUID(), number: 1, revision: first.revision)
        await #expect(throws: BackendXPCFailure.unavailable) { try await connection.patch(page, reference: reference) }
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await connection.read(.fileViewed(path: "File2.swift", after: nil, expected: first.revision), reference: reference)
        }
        #expect(try await trace(endpoint).count == 2)
        let target = BackendXPCViewerRead.Operation.fileViewed(path: "File2.swift", after: cursor, expected: first.revision)
        #expect(try await connection.read(target, reference: reference) == .fileViewed(true))
        try await control("wrong-base", endpoint)
        await #expect(throws: BackendXPCFailure.viewer(.diffRevisionChanged)) {
            try await connection.read(target, reference: reference)
        }
        #expect(try await trace(endpoint).count == 4)

        try await control("hold-file", endpoint)
        // The replacement must complete the original XPC waiter, not the UUID
        // of the read that invalidates it.
        let request = UUID()
        let held = Task { try await connection.read(target, reference: reference, request: request) }
        try await control("arrived", endpoint)
        let firstPage = BackendXPCViewerRead.Operation.fileViewed(path: "File1.swift", after: nil, expected: first.revision)
        #expect(try await connection.read(firstPage, reference: reference) == .fileViewed(false))
        try await control("unviewed", endpoint)
        #expect(try await connection.read(target, reference: reference) == .fileViewed(false))
        await #expect(throws: BackendXPCFailure.cancelled) { try await held.value }
        try await control("release", endpoint)

        #expect(first.files.nodes.map(\.path) == ["File1.swift"])
        #expect(tail.files.nodes.map(\.path) == ["File2.swift"] && !tail.files.nodes.contains(where: \.isViewed))
    }

    private func loadSummary(_ connection: Connection, reference: BackendXPCReference) async throws {
        guard case .summary(let summary) = try await connection.read(.summary, reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(summary.id == issue.pullRequestID)
    }

    private func verifyEditableComments(_ connection: Connection, reference: BackendXPCReference, endpoint: URL) async throws {
        let issueComment = try await readComment(issue, on: connection, reference: reference)
        #expect(issueComment.id == issue.id && issueComment.author?.login == "editor")
        #expect(issueComment.viewerCanUpdate == false && issueComment.viewerCanReact == true && !issueComment.canDelete)
        #expect(issueComment.reactionGroups?.first?.content == .rocket && issueComment.pullRequestReview == nil)
        #expect(issueComment.editVersion == PRCommentVersion(
            body: "Cafe\u{301}\nLatest text", lastEditedAt: Date(timeIntervalSince1970: 1_791_590_404.5)
        ))
        try await verifyReviewComment(connection, reference: reference)

        let forged = PRCommentTarget(id: issue.id, pullRequestID: "other-pr", kind: .issue)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await connection.read(.comment(forged), reference: reference)
        }
        #expect(try await trace(endpoint).count == 9)
        for action in ["wrong-kind", "wrong-parent"] {
            try await control(action, endpoint)
            await #expect(throws: BackendXPCFailure.viewer(.gitHub(.invalidResponse))) {
                try await connection.read(.comment(issue), reference: reference)
            }
        }
        #expect(try await trace(endpoint).count == 11)

        try await control("hold-issue", endpoint)
        let request = UUID()
        let held = Task { try await connection.read(.comment(issue), reference: reference, request: request) }
        try await control("arrived", endpoint)
        try await verifyReviewComment(connection, reference: reference)
        try await control("new-issue", endpoint)
        let current = try await readComment(issue, on: connection, reference: reference)
        #expect(current.editVersion == PRCommentVersion(
            body: "Fresh issue body", lastEditedAt: Date(timeIntervalSince1970: 1_791_590_406)
        ))
        await #expect(throws: BackendXPCFailure.cancelled) { try await held.value }
        try await control("release", endpoint)
    }

    private func verifyReviewComment(_ connection: Connection, reference: BackendXPCReference) async throws {
        let comment = try await readComment(review, on: connection, reference: reference)
        #expect(comment.id == review.id && comment.body == "Inline review draft")
        #expect(comment.pullRequestReview?.id == "PRR_fixture")
        #expect(comment.viewerCanUpdate == true && comment.canDelete)
    }

    private func readComment(
        _ target: PRCommentTarget, on connection: Connection, reference: BackendXPCReference
    ) async throws -> PRComment {
        guard case .comment(let value) = try await connection.read(.comment(target), reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        return value
    }

    private struct Call: Decodable, Equatable {
        let operation: String?
        let method: String
        let target: String
        let status: Int
        let bytes: Int
        let requestSHA256: String
        let responseSHA256: String
    }

    private func verifyPinnedTrace(_ calls: [Call]) {
        #expect(calls.allSatisfy { $0.method == "POST" && $0.target == "/graphql" && $0.status == 200 })
        #expect(calls.compactMap(\.operation) == [
            "catalog-first", "catalog-next", "file-viewed", "file-wrong-base", "file-held", "file-first-page", "file-unviewed",
            "issue", "review", "issue-wrong-kind", "issue-wrong-parent", "issue-held", "review", "issue-current",
            "review-retired", "review"
        ])
        #expect(calls.map(\.bytes) == [316, 291, 289, 295, 289, 316, 291, 621, 582, 581, 539, 621, 582, 534, 582, 582])
        #expect(digest(calls.map(\.requestSHA256)) == "7b408c7fb2ebbe21e7e0bd37f97ef57ac065809f1036b827d7b492f3cb5ef8be")
        #expect(digest(calls.map(\.responseSHA256)) == "a27b8cbc7779ce902524963a73213f7476ff3af5060ad45cf50d8d6e88f8d473")
    }

    private func digest(_ values: [String]) -> String {
        SHA256.hash(data: Data(values.joined().utf8)).map { String(format: "%02x", $0) }.joined()
    }

    private func control(_ action: String, _ endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "viewer-fresh/\(action)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    private func trace(_ endpoint: URL, at path: String = "viewer-fresh/trace") async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: path))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
    }
}
#endif
