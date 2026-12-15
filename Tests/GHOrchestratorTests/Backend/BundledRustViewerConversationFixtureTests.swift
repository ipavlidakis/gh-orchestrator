#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Testing
@testable import GHOrchestrator

struct BundledRustViewerConversationFixtureTests {
    private typealias Connection = BundledRustViewerFilesFixtureTests.Connection
    private let required: Set<BackendXPCCapability> = [
        .rustViewerConversationFixture, .dashboard, .lifecycle, .scopedState, .pullRequests
    ]
    private let threadID = "PRRT_fixture_1"
    private let reviewerQuery = #"  Octo/π+"dev"  "#
    private let replyCursor = #"reply/π+"cursor""#
    private let reviewerCursor = #"reviewer/π+"cursor""#

    @Test(.timeLimit(.minutes(1)))
    func signedConversationIsLazyAndRetiresWithItsViewerPeer() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Connection.connect(identity, requiring: required.union([.rustViewerFilesFixture]))
        }
        let first = try await Connection.connect(identity, requiring: required)
        let pid = first.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        #expect(first.peer.capabilities == required)
        let account = UUID()
        try await first.install(account, endpoint: endpoint)

        let earlierListings = try await trace(endpoint, at: "dashboard/trace")
        let files = try await trace(endpoint, at: "viewer/trace")
        let subscription = try await first.configureAndSubscribe(refresh: false)
        let reference = try await first.reference(subscription)
        #expect(reference.address == .init(owner: "fixture", repository: "project", number: 1))
        #expect(reference.generation == subscription.checkpoint.generation && reference.incarnation == first.peer.incarnation)
        let listings = try await trace(endpoint, at: "dashboard/trace")
        let baseline = try await first.audit(account)
        #expect(listings.count == earlierListings.count + 2 && baseline.attempts == 2)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await first.bind(reference, subscription: UUID())
        }
        try await first.bind(reference, subscription: subscription.id)
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await first.read(.files(after: nil), reference: reference)
        }
        try await rejectsUnissuedContinuations(first, reference: reference)
        #expect(try await trace(endpoint).isEmpty)
        #expect(try await first.audit(account).attempts == baseline.attempts)

        try await verifySummary(first, reference: reference)
        #expect(try await trace(endpoint).compactMap(\.operation) == ["summary"])
        try await verifyActivity(first, reference: reference)
        #expect(try await trace(endpoint).compactMap(\.operation) == ["summary", "activity-first", "activity-next"])
        try await verifyThreadsAndReplies(first, reference: reference)
        try await verifyReviewers(first, reference: reference)
        try await verifyLifecycle(first, reference: reference)
        let steady = try await trace(endpoint)
        #expect(steady.compactMap(\.operation) == proof.prefix(12).map(\.operation))

        try await control("hold-lifecycle", endpoint)
        let lifecycle = Task { try await first.read(.lifecycleStatus, reference: reference) }
        try await control("arrived", endpoint)
        try await control("partial-lifecycle", endpoint)
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.graphQLRejected))) {
            try await first.read(.lifecycleStatus, reference: reference)
        }
        await #expect(throws: BackendXPCFailure.cancelled) { try await lifecycle.value }
        try await control("release", endpoint)

        try await control("partial-activity", endpoint)
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.graphQLRejected))) {
            try await first.read(.activity(after: nil), reference: reference)
        }
        try await control("hold-activity", endpoint)
        let held = Task { try await first.read(.activity(after: nil), reference: reference) }
        try await control("arrived", endpoint)
        let replacement = try await Connection.connect(identity, requiring: required)
        #expect(replacement.peer.incarnation == first.peer.incarnation)
        #expect(replacement.peer.connectionID != first.peer.connectionID)
        try await replacement.install(account, endpoint: endpoint)
        try await control("release", endpoint)
        await #expect(throws: (any Error).self) { try await held.value }

        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await replacement.bind(reference, subscription: subscription.id)
        }
        let nextSubscriber = try await replacement.subscribe(.dashboard(.observed))
        let restored = try await replacement.reference(nextSubscriber)
        #expect(restored == reference)
        try await replacement.bind(restored, subscription: nextSubscriber.id)
        try await rejectsUnissuedContinuations(replacement, reference: restored)
        try await verifySummary(replacement, reference: restored)
        _ = try await replacement.client.send(.unsubscribe(nextSubscriber.id), on: replacement.peer)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await replacement.read(.summary, reference: restored)
        }

        verifyPinnedTrace(try await trace(endpoint))
        #expect(try await trace(endpoint, at: "dashboard/trace") == listings)
        #expect(try await trace(endpoint, at: "viewer/trace") == files)
        let audit = try await replacement.audit(account)
        #expect(audit.attempts == baseline.attempts + UInt64(proof.count))
        #expect(audit.entered == audit.terminal && audit.swiftEntries == 0)
        print("RUST_VIEWER_CONVERSATION_SIGNED appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) audit=\(audit)")
        _ = try await replacement.client.send(.retireAccount(account), on: replacement.peer)
        await first.client.shutdown()
        await replacement.client.shutdown()
    }

    private func rejectsUnissuedContinuations(_ connection: Connection, reference: BackendXPCReference) async throws {
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await connection.read(.replies(threadID: threadID, after: replyCursor), reference: reference)
        }
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await connection.read(.reviewers(query: reviewerQuery, after: reviewerCursor), reference: reference)
        }
    }

    private func verifySummary(_ connection: Connection, reference: BackendXPCReference) async throws {
        guard case .summary(let summary) = try await connection.read(.summary, reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(summary.id == "PR_fixture" && summary.title == "Keep Conversation independent")
        #expect(summary.viewerCanUpdate == true && summary.commits.totalCount == 13)
        #expect(summary.createdAt.timeIntervalSince1970 == 1_791_590_400.5)
        #expect(summary.reviewRequests?.nodes.map(\.id) == ["R1", "R2", "R3", "R4"])
    }

    private func verifyActivity(_ connection: Connection, reference: BackendXPCReference) async throws {
        guard case .activity(let first) = try await connection.read(.activity(after: nil), reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(first.nodes.map(\.id) == ["C1", "R1", "OID1", "OID2", "E1"])
        #expect(first.nodes.first?.canEdit == true && first.nodes.first?.reactionGroups?.first?.content == .heart)
        let cursor = try #require(try first.pageInfo.nextCursor())
        #expect(cursor == #"activity/π+"cursor""#)
        guard case .activity(let next) = try await connection.read(.activity(after: cursor), reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(next.nodes.map(\.id) == ["E2", "E1"])
        #expect(try next.pageInfo.nextCursor() == nil)
    }

    private func verifyThreadsAndReplies(_ connection: Connection, reference: BackendXPCReference) async throws {
        guard case .threads(let first) = try await connection.read(.threads(after: nil), reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(first.nodes.map(\.id) == [threadID, "PRRT_fixture_2"])
        let inline = try #require(first.nodes.first)
        #expect(inline.originalLine == 9 && inline.viewerCanResolve == true)
        #expect(inline.comments.nodes.first?.reactionGroups?.first?.content == .eyes)
        let threadCursor = try #require(try first.pageInfo.nextCursor())
        #expect(threadCursor == "thread-next")
        guard case .threads(let next) = try await connection.read(.threads(after: threadCursor), reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(next.nodes.map(\.id) == ["PRRT_fixture_3"])
        #expect(try next.pageInfo.nextCursor() == nil)

        guard case .replies(let replies) = try await connection.read(.replies(threadID: threadID, after: nil), reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(replies.nodes.map(\.id) == ["C1"] && replies.nodes.first?.viewerCanUpdate == true)
        #expect(try replies.pageInfo.nextCursor() == replyCursor)
        guard case .replies(let tail) = try await connection.read(
            .replies(threadID: threadID, after: replyCursor), reference: reference
        ) else { throw BackendXPCFailure.invalidMessage }
        #expect(tail.nodes.map(\.id) == ["C3", "C2"])
        #expect(try tail.pageInfo.nextCursor() == nil)
    }

    private func verifyReviewers(_ connection: Connection, reference: BackendXPCReference) async throws {
        guard case .reviewers(let blank) = try await connection.read(.reviewers(query: "", after: nil), reference: reference),
              case .reviewers(let first) = try await connection.read(.reviewers(query: reviewerQuery, after: nil), reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(blank == first && first.nodes.map(\.id) == ["U2", "U1", "U3"])
        #expect(first.nodes.first?.url?.absoluteString == "https://github.com/zeta")
        #expect(first.nodes.first?.name == "Zeta")
        #expect(try first.pageInfo.nextCursor() == reviewerCursor)
        guard case .reviewers(let next) = try await connection.read(
            .reviewers(query: reviewerQuery, after: reviewerCursor), reference: reference
        ) else { throw BackendXPCFailure.invalidMessage }
        #expect(next.nodes.map(\.id) == ["U4"] && next.nodes.first?.login == "tail")
        #expect(try next.pageInfo.nextCursor() == nil)
    }

    private func verifyLifecycle(_ connection: Connection, reference: BackendXPCReference) async throws {
        guard case .lifecycleStatus(let open) = try await connection.read(.lifecycleStatus, reference: reference),
              case .lifecycleStatus(let closed) = try await connection.read(.lifecycleStatus, reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        #expect(open.id == "PR_fixture" && open.state == .open && open.isDraft)
        #expect(open.permits(.close) && open.permits(.readyForReview))
        #expect(closed.id == open.id && closed.state == .closed && closed.isDraft && closed.permits(.reopen))
    }

    private struct Call: Decodable, Equatable {
        let operation: String?
        let method: String
        let target: String
        let status: Int
        let bytes: Int
        let requestSHA256: String
        let responseSHA256: String?
    }

    private func verifyPinnedTrace(_ calls: [Call]) {
        #expect(calls.allSatisfy { $0.method == "POST" && $0.target == "/graphql" && $0.status == 200 })
        #expect(calls.compactMap(\.operation) == proof.map(\.operation))
        #expect(calls.map(\.bytes) == proof.map(\.bytes))
        #expect(calls.map(\.requestSHA256) == proof.map(\.request))
        #expect(calls.compactMap(\.responseSHA256) == proof.map(\.response))
    }

    private func trace(_ endpoint: URL, at path: String = "viewer-conversation/trace") async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: path))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
    }

    private func control(_ action: String, _ endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "viewer-conversation/\(action)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    private let proof: [(operation: String, bytes: Int, request: String, response: String)] = [
        ("summary", 1695,
         "336b1d34c7d62242733bf8bc7ea087de8cfd1158a93bdfface61a6a101ad3b59",
         "e67e97aa23278aace4096e2b60c4476c9b31c2b4e9c771d4c676e62f8793f746"),
        ("activity-first", 1799,
         "c2ca01e1ae1ec6d5b68f4f71d180aa8d2f26f26cd83704e0dbab7aa7f7341841",
         "c43be66f7274331154547a2bf851bddbd88d1834f6717776e1694ce343d02fcf"),
        ("activity-next", 277,
         "b790b9dd6da53bd597f039eff5036f9398b3491e65655a95df29b8634fe2d021",
         "51002f7a7803ff2a66865e07223b6a3fb2a934b6b0cf4bd2f0398b2839b463c3"),
        ("threads-first", 1601,
         "c93ea88b2c8f34542971fa8889be1e015d1cffdb336dc4a9e46f5c4607021e98",
         "7daa02394def6d8e788ddeec821c8030cca814c12d06417f6a5bad7b77401edf"),
        ("threads-next", 292,
         "1d0713a6d22c80166d48b1d87dc51c60758c65e412e132735377713b6b15372c",
         "ae74659d413a0a204aa1195e4536329a34712708ed01432e7ecd100b96411b89"),
        ("replies-first", 593,
         "2201039f9a7acb4cec674a1b98f2442ca4765e025d50ddc2b7b62cf849bb44b2",
         "ba3f5a70e7f44a515244b065f78ee2a3b273ee73cea686d5f4c11295b84211fb"),
        ("replies-next", 711,
         "10e712659b1ce84a0cd67f7c74115f9da968fac9ea38531936b103343df5d8cb",
         "a95701b742ccc0a8f7eebc1a39356d47f672eeb5d956cef756be5528194eb723"),
        ("reviewers-blank", 420,
         "ac68fe4bb362ed523789e35b989aae2da85154de627da278e7ef6be351cec2e3",
         "a4253b1d0f9be7d9650183393f154a3110124fc8df96b05d96ddb450a88502a4"),
        ("reviewers-first", 420,
         "becf6acb4f8f59f8d64b88c8c38c91c12f8f9581011e632042e4e4477ca13c92",
         "a4253b1d0f9be7d9650183393f154a3110124fc8df96b05d96ddb450a88502a4"),
        ("reviewers-next", 164,
         "6b22acd06879e67b691290f82d5b59af2ab22149d3261f9bf157d7f6008f3291",
         "c9982eab6bce09cbe48bf7dbf7e93e9e4a05e24cf385a2fa9ef98ff039ff879d"),
        ("lifecycle-open", 443,
         "28512feb435ce74b022e2432518796233e2bab9bd87141d7cef2162cfcdcfeaa",
         "e79b94c0f0f8598d38ad65d1733f9e573fa38355e50c50db02537de4e8ca84f7"),
        ("lifecycle-closed", 445,
         "28512feb435ce74b022e2432518796233e2bab9bd87141d7cef2162cfcdcfeaa",
         "56bc1b541767962be1058b8a858e815aff583609ffacdcdc44214e2affc0db2f"),
        ("lifecycle-superseded", 445,
         "28512feb435ce74b022e2432518796233e2bab9bd87141d7cef2162cfcdcfeaa",
         "56bc1b541767962be1058b8a858e815aff583609ffacdcdc44214e2affc0db2f"),
        ("lifecycle-partial", 430,
         "28512feb435ce74b022e2432518796233e2bab9bd87141d7cef2162cfcdcfeaa",
         "54fec4eb3f3fd09037c2677aadba027f5cd083210b2fae69a4870aeb82d4859b"),
        ("activity-partial", 1484,
         "c2ca01e1ae1ec6d5b68f4f71d180aa8d2f26f26cd83704e0dbab7aa7f7341841",
         "57a5533afd29092c4f0037b3ab05f8fb692b64e2e213dd8b7631d1f046860ad9"),
        ("activity-retired", 1799,
         "c2ca01e1ae1ec6d5b68f4f71d180aa8d2f26f26cd83704e0dbab7aa7f7341841",
         "c43be66f7274331154547a2bf851bddbd88d1834f6717776e1694ce343d02fcf"),
        ("summary", 1695,
         "336b1d34c7d62242733bf8bc7ea087de8cfd1158a93bdfface61a6a101ad3b59",
         "e67e97aa23278aace4096e2b60c4476c9b31c2b4e9c771d4c676e62f8793f746"),
    ]
}
#endif
