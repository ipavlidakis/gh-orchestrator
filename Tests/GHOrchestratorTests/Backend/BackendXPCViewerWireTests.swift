import Foundation
import GitHubCore
import XCTest
@testable import GHOrchestrator

final class BackendXPCViewerWireTests: XCTestCase {
    private let address = BackendXPCAddress(owner: "fixture", repository: "repo", number: 7)
    private let head = String(repeating: "a", count: 40)
    private let base = String(repeating: "b", count: 40)

    func testAddressOnlySummaryKeepsPermissionsRevisionsAndReviewers() throws {
        let summary = try decode(PRSummary.self, """
        {"id":"P7","locked":false,"isArchived":false,"viewerDidAuthor":false,"viewerCanUpdate":true,
         "viewerCanClose":true,"viewerCanReopen":false,"title":"Fix the café",
         "body":"- [ ] test","bodyHTML":"<ul>test</ul>","state":"OPEN","isDraft":false,
         "createdAt":1200,"headRefName":"topic","baseRefName":"main","additions":4,"deletions":1,
         "changedFiles":2,"mergeable":"MERGEABLE","reviewDecision":"APPROVED",
         "baseRefOid":"\(base)","headRefOid":"\(head)","mergeStateStatus":"CLEAN",
         "isMergeQueueEnabled":false,"viewerCanMergeAsAdmin":true,
         "viewerCanEnableAutoMerge":true,"viewerCanDisableAutoMerge":false,
         "repository":{"mergeCommitAllowed":true,"squashMergeAllowed":true,"rebaseMergeAllowed":false,
                       "autoMergeAllowed":true,"viewerPermission":"ADMIN","isArchived":true},
         "reviewRequests":{"nodes":[{"id":"R1","requestedReviewer":{"__typename":"Team"}},
                                    {"id":"R2","requestedReviewer":{"id":"U2","login":"reviewer"}}],
                           "pageInfo":{"hasNextPage":false}},
         "commits":{"totalCount":5}}
        """)
        let request = try roundTrip(BackendXPCViewerRead(address: address, operation: .summary))
        let value = try roundTrip(BackendXPCViewerReadResult.summary(summary))
        XCTAssertTrue(request.accepts(value))
        guard case .summary(let received) = value else { return XCTFail("Expected summary") }
        XCTAssertEqual(received, summary)
        XCTAssertEqual(received.repository?.isArchived, true)
        XCTAssertEqual(received.reviewRevision?.headRefOid, head)
        XCTAssertEqual(received.reviewRevision?.baseRefOid, base)
        XCTAssertEqual(received.reviewRequests?.nodes.first?.isTeam, true)
        XCTAssertEqual(received.reviewRequests?.nodes.last?.requestedReviewer?.login, "reviewer")
        XCTAssertEqual(received.lifecycleStatus?.permits(.close), true)
        XCTAssertTrue(received.canMerge(method: .squash))
        XCTAssertTrue(received.canEnableAutoMerge(method: .squash))
        XCTAssertNil(received.reviewRestriction(for: .approve))
    }

    func testConversationRetainsThreadCoordinatesPermissionsAndReplyCursor() throws {
        let thread = try decode(PRThread.self, """
        {"id":"T1","path":"src/é.swift","line":5500,"originalLine":5498,"diffSide":"RIGHT",
         "startLine":5496,"startDiffSide":"LEFT","isResolved":false,"isOutdated":false,
         "viewerCanReply":true,"viewerCanResolve":true,"viewerCanUnresolve":false,
         "comments":{"pageInfo":{"hasNextPage":true,"endCursor":"reply-page-2"},"nodes":[
           {"id":"C1","body":"Keep this draft","bodyHTML":"<p>Keep this draft</p>",
            "url":"https://github.com/fixture/repo/pull/7#discussion_r1","createdAt":1200,
            "lastEditedAt":1240,"viewerDidAuthor":true,"viewerCanUpdate":true,"viewerCanDelete":true,
            "viewerCanReact":true,"pullRequestReview":{"id":"R1"},
            "reactionGroups":[{"content":"THUMBS_UP","viewerHasReacted":true,"reactors":{"totalCount":3}}]}]}}
        """)
        let page = PRConnection(nodes: [thread], pageInfo: PRPageInfo(hasNextPage: true, endCursor: "threads-2"))
        let received = try roundTrip(BackendXPCViewerReadResult.threads(page))
        XCTAssertEqual(received, .threads(page))
        guard case .threads(let threads) = received, let comment = threads.nodes.first?.comments.nodes.first else {
            return XCTFail("Expected a thread and its first comment")
        }
        XCTAssertTrue(comment.canDelete)
        XCTAssertEqual(comment.viewerCanUpdate, true)
        XCTAssertEqual(comment.reactionGroups?.first?.reactors.totalCount, 3)
        XCTAssertEqual(try threads.nodes.first?.comments.pageInfo.nextCursor(), "reply-page-2")

        let request = BackendXPCViewerRead(address: address, operation: .replies(threadID: thread.id, after: "reply-page-2"))
        XCTAssertTrue(request.accepts(try roundTrip(.replies(thread.comments))))
        XCTAssertFalse(request.accepts(received))
    }

    func testTimelinePreservesNormalizedCommitAndReviewFields() throws {
        let commit = try decode(PRActivity.self, """
        {"__typename":"PullRequestCommit","commit":{"oid":"\(head)","messageHeadline":"Fix timing",
         "committedDate":1200,"url":"https://github.com/fixture/repo/commit/\(head)",
         "author":{"name":"Fixture Contributor"}}}
        """)
        let review = try decode(PRActivity.self, """
        {"id":"R1","__typename":"PullRequestReview","body":"Looks good","submittedAt":1250,"state":"APPROVED",
         "viewerDidAuthor":true,"comments":{"totalCount":3}}
        """)
        let page = PRConnection(nodes: [commit, review], pageInfo: PRPageInfo(hasNextPage: false, endCursor: nil))
        let received = try roundTrip(BackendXPCViewerReadResult.activity(page))
        XCTAssertEqual(received, .activity(page))
        guard case .activity(let activity) = received else { return XCTFail("Expected timeline") }
        XCTAssertEqual(activity.nodes.first?.author?.login, "Fixture Contributor")
        XCTAssertEqual(activity.nodes.last?.reviewCommentCount, 3)
    }

    func testChecksPreserveActionsOriginAndRejectReferenceFromAnotherAddress() throws {
        let check = try decode(PRCheck.self, """
        {"id":"A1","name":"build","status":"COMPLETED","conclusion":"FAILURE",
         "detailsUrl":"https://github.com/fixture/repo/actions/runs/50/job/60","checkSuite":{"app":{"slug":"github-actions"}}}
        """)
        let checks = PRConnection(nodes: [check], pageInfo: PRPageInfo(hasNextPage: true, endCursor: "checks-2"))
        let reference = BackendXPCReference(incarnation: UUID(), generation: BackendXPCGeneration(),
                                            scope: .pullRequest(address), id: UUID(), address: address, head: head, base: nil)
        let result = try roundTrip(BackendXPCViewerReadResult.checks(
            BackendXPCViewerCheckPage(headRefOid: head, checks: checks, actionsReference: reference)
        ))
        XCTAssertTrue(BackendXPCViewerRead(address: address, operation: .checks(after: nil)).accepts(result))
        let other = BackendXPCAddress(owner: "fixture", repository: "repo", number: 8)
        XCTAssertFalse(BackendXPCViewerRead(address: other, operation: .checks(after: nil)).accepts(result))
        guard case .checks(let received) = result else { return XCTFail("Expected checks") }
        let repository = try XCTUnwrap(address.viewerAddress?.repository)
        XCTAssertNotNil(received.checks.nodes.first?.actionsTarget(in: repository))
        XCTAssertEqual(received.actionsReference, reference)
    }

    func testCatalogAndBoundedPatchChunksAreIndependent() throws {
        let snapshot = try decode(PRDiffSnapshot.self, """
        {"id":"P7","baseRefOid":"\(base)","headRefOid":"\(head)","changedFiles":2100,
         "files":{"nodes":[{"path":"src/2100.swift","additions":1,"deletions":2,"changeType":"RENAMED",
                            "viewerViewedState":"VIEWED"}],
                  "pageInfo":{"hasNextPage":true,"endCursor":"file-page-2"}}}
        """)
        let files = BackendXPCViewerRead(address: address, operation: .files(after: nil))
        XCTAssertTrue(files.accepts(try roundTrip(.files(snapshot))))
        let page = BackendXPCViewerPatchPage(id: UUID(), number: 21, revision: snapshot.revision)
        let patch = BackendXPCViewerRead(address: address, operation: .patchPage(page, offset: 0))
        let bytes = Data(repeating: 97, count: BackendXPCViewerPatchChunk.maximumBytes)
        let chunk = BackendXPCViewerPatchChunk(page: page, bytes: bytes, nextOffset: bytes.count)
        let value = try roundTrip(BackendXPCViewerReadResult.patchPage(chunk))
        XCTAssertTrue(patch.accepts(value))
        XCTAssertFalse(files.accepts(value))
        XCTAssertFalse(patch.accepts(.patchPage(.init(page: page, bytes: bytes + Data([1]), nextOffset: nil))))
        XCTAssertFalse(patch.accepts(.patchPage(.init(page: page, bytes: bytes, nextOffset: bytes.count + 1))))
        XCTAssertFalse(chunk.isValid(for: page, offset: Int.max))
        let other = BackendXPCViewerPatchPage(id: UUID(), number: 21, revision: snapshot.revision)
        XCTAssertFalse(chunk.isValid(for: other, offset: 0))
    }

    func testReviewAndMergeKeepRevisionBoundInputsAndTypedRejections() throws {
        let revision = try decode(PRDiffRevision.self, """
        {"id":"P7","baseRefOid":"\(base)","headRefOid":"\(head)"}
        """)
        let selection = try XCTUnwrap(PRDiffLineSelection(path: "src/2100.swift", start: 5500, end: 5500,
                                                          startSide: .left, endSide: .left))
        let review = PRReviewSubmission(revision: revision, event: .requestChanges, body: "Please fix the edge case",
                                        annotations: [PRReviewAnnotation(selection: selection, body: "Restore validation")])
        let write = BackendXPCViewerWrite(address: address, operation: .submitReview(review))
        XCTAssertEqual(try roundTrip(write), write)
        XCTAssertFalse(write.accepts(.acknowledged))
        XCTAssertEqual(write.invalidation, .pullRequest(address))
        let invalid = #"{"path":"f.swift","start":0,"end":2,"startSide":"LEFT","endSide":"LEFT"}"#
        XCTAssertThrowsError(try decode(PRDiffLineSelection.self, invalid))

        let merge = PRMergeRequest(method: .squash, action: .disableAutoMerge, expectedHeadOID: head, expectedBaseRefName: "main")
        let mergeWrite = BackendXPCViewerWrite(address: address, operation: .merge(merge))
        let result = try decode(PRMergeUpdate.self, #"{"id":"P7","state":"OPEN","autoMergeRequest":null}"#)
        XCTAssertEqual(try roundTrip(mergeWrite), mergeWrite)
        XCTAssertTrue(mergeWrite.accepts(try roundTrip(.merge(result))))
        XCTAssertEqual(try roundTrip(BackendXPCViewerFailure.reviewRejected(.staleRevision)), .reviewRejected(.staleRevision))
    }

    func testMetadataMessagesMatchTheFrontendContract() throws {
        typealias Read = BackendXPCViewerRead.Operation
        typealias Write = BackendXPCViewerWrite.Operation
        func object(_ value: some Encodable) throws -> NSDictionary {
            try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(value)) as? NSDictionary)
        }
        XCTAssertEqual(try object(Read.projects(source: .owner, query: "road", after: "c")),
                       ["projects": ["source": "owner", "query": "road", "after": "c"]])
        XCTAssertEqual(try object(Read.projectItems), ["projectItems": [:]])
        XCTAssertEqual(try object(Read.reviewRequests), ["reviewRequests": [:]])
        XCTAssertEqual(try object(Write.updateReviewers(addUserIDs: ["U"], addTeamIDs: ["T"], removeIDs: ["R"])),
                       ["updateReviewers": ["addUserIDs": ["U"], "addTeamIDs": ["T"], "removeIDs": ["R"]]])
        XCTAssertEqual(try object(Write.setMilestone(id: nil, expected: "M1")), ["setMilestone": ["expected": "M1"]])
        XCTAssertEqual(try object(Write.setProjectStatus(projectID: "P", itemID: "I", optionID: "O", expected: nil)),
                       ["setProjectStatus": ["projectID": "P", "itemID": "I", "optionID": "O"]])
        XCTAssertEqual(try object(BackendXPCViewerFailure.scopeMissing(.readOrg)), ["scopeMissing": ["_0": "readOrg"]])
        XCTAssertEqual(try object(BackendXPCViewerFailure.actionRejected(.refusedMerge)),
                       ["actionRejected": ["_0": ["refusedMerge": [:]]]])
        let page = PRConnection<PRLabel>(nodes: [], pageInfo: PRPageInfo(hasNextPage: false, endCursor: nil))
        let labels = BackendXPCViewerRead(address: address, operation: .labels(query: "", after: nil))
        XCTAssertTrue(labels.accepts(try roundTrip(.labels(page))))
        XCTAssertFalse(labels.accepts(.milestones(PRConnection(nodes: [], pageInfo: page.pageInfo))))
    }

    func testGitHubFailuresEncodeOnlyTypedStatusAndDiscardExternalMessages() throws {
        let externalText = "Untrusted error body supplied by a GitHub integration"
        let failures: [(GitHubAPIClientError, BackendXPCViewerGitHubFailure)] = [
            (.transportFailed(message: externalText), .transportUnavailable),
            (.requestFailed(statusCode: 403, message: externalText), .httpStatus(403)),
            (.requestFailed(statusCode: Int.max, message: externalText), .invalidResponse),
            (.graphQLRequestFailed(messages: [externalText]), .graphQLRejected),
            (.invalidResponse(message: externalText), .invalidResponse)
        ]
        for (error, expected) in failures {
            let failure = BackendXPCViewerFailure.gitHub(BackendXPCViewerGitHubFailure(error))
            let bytes = try BackendXPCCodec.encode(failure)
            XCTAssertFalse(String(decoding: bytes, as: UTF8.self).contains(externalText))
            XCTAssertEqual(try BackendXPCCodec.decode(BackendXPCViewerFailure.self, from: bytes), .gitHub(expected))
        }
    }

    func testViewedDenialsKeepTheirReasonAndDegradeUnknownValues() throws {
        for reason in [BackendXPCViewerFailure.FileViewedReason.oauthAppRestricted, .samlRequired, .ipNotAllowed] {
            let failure = BackendXPCFailure.viewer(.fileViewedGraphQL(
                stage: .mutation, reason: reason, code: .forbidden, requestID: "C0DE:1A2B"
            ))
            XCTAssertEqual(try roundTrip(failure), failure)
        }
        let newer = try decode(BackendXPCViewerFailure.self, """
        {"fileViewedGraphQL":{"stage":"mutation","reason":"fromANewerHelper","code":"fromANewerHelper"}}
        """)
        XCTAssertEqual(newer, .fileViewedGraphQL(stage: .mutation, reason: .accessDenied, code: .unknown))
        let older = try decode(BackendXPCViewerFailure.self, """
        {"fileViewedGraphQL":{"stage":"preflight","reason":"accessDenied"}}
        """)
        XCTAssertEqual(older, .fileViewedGraphQL(stage: .preflight, reason: .accessDenied))
    }

    private func roundTrip<Value: Codable>(_ value: Value) throws -> Value {
        try BackendXPCCodec.decode(Value.self, from: BackendXPCCodec.encode(value))
    }

    private func decode<Value: Decodable>(_ type: Value.Type, _ json: String) throws -> Value {
        try JSONDecoder().decode(type, from: Data(json.utf8))
    }
}
