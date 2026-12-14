import Foundation
import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class BackendXPCViewerParityTests: XCTestCase {
    func testLargeThreadPageCrossesBoundedTransfersWithOneGitHubRead() async throws {
        let http = PRViewerFixtureTransport()
        let body = String(repeating: "Bounded reply café. ", count: 300)
        await http.useLargeThreads(body: body)
        let fixture = try await BackendXPCViewerFixture.signed(transport: http)
        defer { fixture.listener.invalidate() }

        let threads = try await fixture.adapter.threads(fixture.adapter.address, after: nil)
        XCTAssertEqual(threads.nodes.count, 25)
        XCTAssertEqual(threads.pageInfo.endCursor, "more-threads")
        for (index, thread) in threads.nodes.enumerated() {
            XCTAssertEqual(thread.comments.nodes.count, 20)
            XCTAssertTrue(thread.comments.nodes.allSatisfy { $0.body == body })
            XCTAssertEqual(thread.comments.pageInfo.endCursor, "replies-\(index + 1)")
        }
        let reads = await http.reads
        XCTAssertEqual(reads, ["threads"])
        let sizes = fixture.replySizes.withLock { $0 }
        XCTAssertGreaterThan(sizes.count, 2)
        XCTAssertLessThanOrEqual(sizes.max() ?? 0, BackendXPCCodec.maximumMessageBytes + 28)
    }

    func testAddressOnlyConversationAndChecksStayIndependentOfFiles() async throws {
        let http = PRViewerFixtureTransport()
        let head = String(repeating: "a", count: 40)
        await http.changeHead(to: head)
        let fixture = try await BackendXPCViewerFixture.signed(transport: http)
        let model = PRViewerModel(address: fixture.adapter.address, service: fixture.adapter)
        defer { model.cancel(); fixture.listener.invalidate() }

        model.refresh()
        try await wait { model.loading.isEmpty && !model.rows.isEmpty }
        let initialReads = await http.reads
        XCTAssertEqual(initialReads.sorted(), ["activity", "checks", "summary", "threads"])
        XCTAssertEqual(model.summary?.viewerCanUpdate, true)
        XCTAssertEqual(model.summary?.reviewRevision?.headRefOid, head)
        XCTAssertEqual(model.threads.first?.viewerCanReply, true)
        XCTAssertEqual(model.activityCursor, "activity-next")
        guard case .xpc(let firstReference) = model.actionsCheckRevision else {
            return XCTFail("Expected an Actions reference from the displayed checks")
        }
        XCTAssertEqual(firstReference.head, head)
        XCTAssertEqual(firstReference.scope, .pullRequest(BackendXPCAddress(viewerAddress: fixture.adapter.address)))

        model.loadChecks()
        model.loadReplies("thread")
        try await wait { model.loading.isEmpty }
        XCTAssertEqual(model.checks.map(\.name), ["build", "lint"])
        XCTAssertEqual(model.actionsCheckRevision, .xpc(firstReference))
        XCTAssertEqual(model.threads.first?.comments.nodes.map(\.id), ["starter", "later-reply"])
        XCTAssertEqual(model.activity.map(\.id), ["initial"])
        let patchPages = await http.patchPages
        let catalogReads = await http.catalogReads
        XCTAssertTrue(patchPages.isEmpty)
        XCTAssertTrue(catalogReads.isEmpty)
    }

    func testPatchPage21CrossesBoundedChunksAfterCatalogAndPreservesOldLine5500() async throws {
        let http = try BackendXPCHTTPFixture()
        let fixture = try await BackendXPCViewerFixture.signed(transport: http, url: "https://github.com/fixture/project/pull/1")
        defer { fixture.listener.invalidate() }
        let address = fixture.adapter.address

        _ = try await fixture.adapter.activity(address, after: nil)
        let catalog = try await fixture.adapter.diffSnapshot(address, after: nil)
        XCTAssertEqual(catalog.changedFiles, 2_100)
        XCTAssertEqual(catalog.files.nodes.map(\.path), [BackendXPCHTTPFixture.path])
        let beforeSelection = await http.routes
        XCTAssertEqual(beforeSelection, [.conversation, .files])

        let patches = try await fixture.adapter.diffPatches(address, page: 21, expected: catalog.revision)
        XCTAssertEqual(patches.first?.filename, BackendXPCHTTPFixture.path)
        XCTAssertEqual(patches.first?.patch, BackendXPCHTTPFixture.patch)
        XCTAssertTrue(patches.first?.patch?.contains(" line 5500 of the selected fixture file") == true)
        let offsets = await fixture.requests.patchOffsets
        XCTAssertGreaterThan(offsets.count, 1)
        XCTAssertEqual(offsets, (0..<offsets.count).map { $0 * BackendXPCViewerPatchChunk.maximumBytes })
        let routes = await http.routes
        XCTAssertEqual(routes, [.conversation, .files, .patch(21), .revision])
    }

    func testBaseOnlyChangeReturnsTheExistingDiffErrorThroughTheWire() async throws {
        let http = PRViewerFixtureTransport()
        let fixture = try await BackendXPCViewerFixture.signed(transport: http)
        defer { fixture.listener.invalidate() }
        let address = fixture.adapter.address
        let catalog = try await fixture.adapter.diffSnapshot(address, after: nil)
        await http.changeRevision(base: "moved-base", head: catalog.headRefOid)

        do {
            _ = try await fixture.adapter.diffPatches(address, page: 1, expected: catalog.revision)
            XCTFail("A REST patch page from the wrong base must be rejected")
        } catch is PullRequestDiffRevisionChanged {
        }
        let pages = await http.patchPages
        let offsets = await fixture.requests.patchOffsets
        XCTAssertEqual(pages, [1])
        XCTAssertEqual(offsets, [0])
    }

    func testLostCommentReplyDoesNotResendAndIgnoresPreviouslyKnownComment() async throws {
        let http = try BackendXPCHTTPFixture()
        let draft = "Reconcile **this** café"
        await http.seedKnownComment(draft, showPostedComment: true)
        let fixture = try await BackendXPCViewerFixture.signed(transport: http, url: "https://github.com/fixture/project/pull/1")
        defer { fixture.listener.invalidate() }
        let first = try await fixture.client.ready()

        fixture.dropReply()
        do {
            _ = try await fixture.adapter.addComment(pullRequestID: "fixture-pr", body: draft)
            XCTFail("Expected an uncertain outcome")
        } catch is PRWriteUnconfirmed {
        }
        let confirmation = PRCommentConfirmation(
            body: draft, started: Date(timeIntervalSince1970: 0), knownIDs: [BackendXPCHTTPFixture.knownCommentID]
        )
        let comment = try await fixture.adapter.confirmComment(fixture.adapter.address, threadID: nil, confirmation: confirmation)
        XCTAssertEqual(comment?.id, BackendXPCHTTPFixture.postedCommentID)
        let reconnected = try await fixture.client.ready()
        XCTAssertNotEqual(first.connectionID, reconnected.connectionID)
        XCTAssertEqual(first.incarnation, reconnected.incarnation)
        let routes = await http.routes
        XCTAssertEqual(routes, [.comment, .confirmation])
    }

    func testGraphQLDenialDoesNotForwardExternalTextAndStillPreservesTheDraft() async throws {
        let http = PRViewerFixtureTransport()
        let fixture = try await BackendXPCViewerFixture.signed(transport: http)
        let model = PRViewerModel(address: fixture.adapter.address, service: fixture.adapter)
        defer { model.cancel(); fixture.listener.invalidate() }
        model.refresh()
        try await wait { model.loading.isEmpty && model.summary != nil }
        await http.denyNextComment()
        model.compose()
        model.composerDraft = "Hello **team**"
        model.submitComment()
        try await wait { model.loading.isEmpty }

        let failure = await fixture.requests.lastWriteFailure
        XCTAssertEqual(failure, .viewer(.gitHub(.graphQLRejected)))
        let bytes = try BackendXPCCodec.encode(XCTUnwrap(failure))
        XCTAssertFalse(String(decoding: bytes, as: UTF8.self).contains("Conversation is locked"))
        XCTAssertTrue(model.errors["Comment"]?.contains("check your permissions") == true)
        XCTAssertEqual(model.summary?.locked, true)
        XCTAssertEqual(model.composerDraft, "Hello **team**")
        XCTAssertFalse(model.awaitingCommentConfirmation)
        let writes = await http.mutations
        XCTAssertEqual(writes, ["PRComment"])
    }

    func testReviewWithLostGitHubAndMachRepliesRetainsTheDraftUntilTargetedReadBack() async throws {
        let http = PRViewerFixtureTransport()
        let fixture = try await BackendXPCViewerFixture.signed(transport: http)
        let model = PRViewerModel(address: fixture.adapter.address, service: fixture.adapter)
        defer { model.cancel(); fixture.listener.invalidate() }
        model.refresh()
        try await wait { model.loading.isEmpty && model.summary != nil }
        model.openReview()
        model.reviewDraft.body = "Review retained through reconnect"
        let selection = try XCTUnwrap(PRDiffLineSelection(
            path: "File0.swift", start: 1, end: 1, startSide: .left, endSide: .left
        ))
        model.reviewDraft.setAnnotation(selection, body: "Keep the old line")
        XCTAssertTrue(model.canSubmitReview)

        await http.setReviewResponse(.lost)
        fixture.dropReply()
        model.submitReview()
        try await wait { model.loading.isEmpty && model.reviewDraft.uncertain != nil }
        model.submitReview()
        model.checkReviewConfirmation()
        try await wait { model.loading.isEmpty }
        XCTAssertFalse(model.canSubmitReview)
        XCTAssertTrue(model.reviewDraft.isPresented)
        XCTAssertEqual(model.reviewDraft.body, "Review retained through reconnect")
        XCTAssertEqual(model.reviewDraft.annotations.first?.selection, selection)

        await http.showReview()
        model.checkReviewConfirmation()
        try await wait { model.loading.isEmpty && model.reviewDraft.uncertain == nil }
        XCTAssertFalse(model.reviewDraft.isPresented)
        XCTAssertEqual(model.activity.filter { $0.id == "review-1" }.count, 1)
        let writes = await http.mutations
        let reads = await http.reads
        XCTAssertEqual(writes, ["COMMENT"])
        XCTAssertEqual(reads.filter { $0 == "review confirmation" }.count, 2)
        XCTAssertEqual(reads.filter { $0 == "review annotation confirmation" }.count, 1)
    }

    func testFreshServiceNeverGuessesOrReplaysAReviewWithoutItsReceipt() async throws {
        let http = PRViewerFixtureTransport()
        let account = UUID()
        let original = try await BackendXPCViewerFixture.signed(transport: http, account: account)
        let address = original.adapter.address
        let summary = try await original.adapter.summary(address)
        let revision = try XCTUnwrap(summary.reviewRevision)
        let request = PRReviewSubmission(revision: revision, event: .approve, body: "", annotations: [])
        original.dropReply()

        let attempt: PullRequestReviewPending
        do {
            _ = try await original.adapter.submitReview(address, request: request)
            return XCTFail("Expected an uncertain outcome")
        } catch let pending as PullRequestReviewPending {
            attempt = pending
        }
        await original.client.shutdown()
        original.listener.invalidate()

        let restarted = try await BackendXPCViewerFixture.signed(transport: http, account: account)
        defer { restarted.listener.invalidate() }
        let confirmed = try await restarted.adapter.confirmReview(attempt)
        XCTAssertNil(confirmed)
        XCTAssertNotEqual(original.state.incarnation, restarted.state.incarnation)
        let writes = await http.mutations
        let reads = await http.reads
        XCTAssertEqual(writes, ["APPROVE"])
        XCTAssertFalse(reads.contains("review confirmation"))
    }

    func testLifecycleDenialAndLostReplyKeepTheReviewDraftAndRequireFreshConfirmation() async throws {
        let http = PRLifecycleEditingTransport()
        let fixture = try await BackendXPCViewerFixture.signed(transport: http)
        let adapter = fixture.adapter
        let address = adapter.address
        let model = PRViewerModel(address: address, service: adapter)
        defer { model.cancel(); fixture.listener.invalidate() }
        model.refresh()
        try await wait { model.loading.isEmpty && model.summary != nil }
        model.openReview()
        model.reviewDraft.body = "Unsent review"
        model.reviewDraft.isPresented = false

        let expected = try XCTUnwrap(model.summary?.lifecycleStatus)
        await http.setLifecycle(state: "OPEN", draft: true, canClose: false)
        do {
            _ = try await adapter.updateLifecycle(address, action: .close, expected: expected)
            XCTFail("The current close permission must be checked before sending the write")
        } catch PRActionRejection.unavailableLifecycle {
        }
        let deniedWrites = await http.writes
        XCTAssertTrue(deniedWrites.isEmpty)

        await http.setLifecycle(state: "OPEN", draft: true)
        model.beginLifecycle(.close)
        XCTAssertTrue(model.canConfirmLifecycle)
        fixture.dropReply()
        model.confirmLifecycle()
        try await wait { model.loading.isEmpty && model.lifecycleConfirmation?.isUnconfirmed == true }
        model.confirmLifecycle()
        XCTAssertEqual(model.reviewDraft.body, "Unsent review")
        model.checkLifecycleConfirmation()
        try await wait { model.loading.isEmpty && model.lifecycleConfirmation == nil }
        XCTAssertEqual(model.summary?.state, "CLOSED")
        XCTAssertEqual(model.reviewDraft.body, "Unsent review")
        let writes = await http.writes
        XCTAssertEqual(writes, ["closePullRequest"])
    }

    func testStaleInlineEditReturnsTypedPreflightFailureWithoutSendingTheWrite() async throws {
        let http = PRLifecycleEditingTransport()
        let fixture = try await BackendXPCViewerFixture.signed(transport: http)
        defer { fixture.listener.invalidate() }
        let target = PRCommentTarget(id: "reply", pullRequestID: "PR42", kind: .review)
        let comment = try await fixture.adapter.comment(target)
        XCTAssertEqual(comment.viewerCanUpdate, true)
        await http.changeComment("reply", body: "Already revised on GitHub", canUpdate: true)

        do {
            _ = try await fixture.adapter.updateComment(target, body: "Draft edit", expected: comment.editVersion)
            XCTFail("An edit bound to the prior body must fail")
        } catch PRActionRejection.staleComment {
        }
        let writes = await http.writes
        XCTAssertTrue(writes.isEmpty)
    }

    func testLostViewedReplyUsesTheOwningCatalogPageAndRetiredViewerCannotWrite() async throws {
        let http = PRViewerFixtureTransport()
        await http.release(.catalog)
        let fixture = try await BackendXPCViewerFixture.signed(transport: http)
        defer { fixture.listener.invalidate() }
        let address = fixture.adapter.address
        let catalog = try await fixture.adapter.diffSnapshot(address, after: nil)
        let cursor = try XCTUnwrap(catalog.files.pageInfo.nextCursor())
        let page = try await fixture.adapter.diffSnapshot(address, after: cursor)
        let file = try XCTUnwrap(page.files.nodes.first)
        XCTAssertTrue(file.isViewed)

        fixture.dropReply()
        do {
            try await fixture.adapter.setFileViewed(address, path: file.path, viewed: false, expected: catalog.revision)
            XCTFail("Expected an uncertain outcome")
        } catch is PRWriteUnconfirmed {
        }
        let viewed = try await fixture.adapter.fileViewed(address, path: file.path, after: cursor, expected: catalog.revision)
        XCTAssertFalse(viewed)
        let catalogReads = await http.catalogReads
        XCTAssertEqual(catalogReads, [nil, cursor, cursor])

        await fixture.state.replaceAccountGeneration(signedIn: true)
        do {
            try await fixture.adapter.setFileViewed(address, path: file.path, viewed: true, expected: catalog.revision)
            XCTFail("A retired viewer must not write under the replacement account")
        } catch BackendXPCFailure.staleGeneration {
        }
        let writes = await http.mutations
        XCTAssertEqual(writes, ["PRFileViewed"])
    }

    private func wait(_ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while await !condition() {
            guard ContinuousClock.now < deadline else { throw URLError(.timedOut) }
            try await Task.sleep(for: .milliseconds(10))
        }
    }
}
