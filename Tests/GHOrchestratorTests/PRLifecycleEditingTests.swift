import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class PRLifecycleEditingTests: XCTestCase {
    func testEveryLifecycleActionKeepsTheReviewDraftAndRefreshesOnlySummaryAndActivity() async throws {
        let transport = PRLifecycleEditingTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }
        model.openReview()
        model.reviewDraft.body = "Review to finish later"
        model.reviewDraft.isPresented = false

        for (action, state, draft) in [
            (PRLifecycleAction.readyForReview, "OPEN", false),
            (.convertToDraft, "OPEN", true),
            (.close, "CLOSED", true),
            (.reopen, "OPEN", true)
        ] {
            let previousReads = await transport.reads.count
            XCTAssertTrue(model.lifecycleActions.contains(action))
            model.beginLifecycle(action)
            XCTAssertTrue(model.canConfirmLifecycle)
            model.confirmLifecycle()
            model.confirmLifecycle()
            try await wait { model.loading.isEmpty && !model.lifecycleConfirmationPresented }
            XCTAssertEqual(model.summary?.state, state)
            XCTAssertEqual(model.summary?.isDraft, draft)
            XCTAssertEqual(model.reviewDraft.body, "Review to finish later")
            let reads = await transport.reads.dropFirst(previousReads)
            XCTAssertEqual(reads.sorted(), ["activity", "lifecycle", "summary"])
        }
        let writes = await transport.writes
        XCTAssertEqual(writes, ["markPullRequestReadyForReview", "convertPullRequestToDraft", "closePullRequest", "reopenPullRequest"])
    }

    func testLifecycleDenialStaleAndAlreadyAppliedReconcileWithoutWriting() async throws {
        let transport = PRLifecycleEditingTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }

        model.beginLifecycle(.close)
        await transport.setLifecycle(state: "OPEN", draft: true, canClose: false)
        model.confirmLifecycle()
        try await wait { model.loading.isEmpty && model.lifecycleConfirmation?.error != nil }
        XCTAssertFalse(model.lifecycleActions.contains(.close))
        XCTAssertFalse(model.canConfirmLifecycle)
        XCTAssertEqual(model.summary?.state, "OPEN")

        model.beginLifecycle(.readyForReview)
        await transport.setLifecycle(state: "CLOSED", draft: true)
        model.confirmLifecycle()
        try await wait { model.loading.isEmpty && model.summary?.state == "CLOSED" }
        XCTAssertTrue(model.lifecycleConfirmation?.error?.contains("changed") == true)
        XCTAssertEqual(model.lifecycleActions, [.reopen, .archive])

        model.beginLifecycle(.reopen)
        await transport.setLifecycle(state: "OPEN", draft: true)
        model.confirmLifecycle()
        try await wait { model.loading.isEmpty && !model.lifecycleConfirmationPresented }
        XCTAssertEqual(model.summary?.state, "OPEN")
        let writes = await transport.writes
        XCTAssertTrue(writes.isEmpty)
    }

    func testLifecycleUncertaintyUsesReadOnlyCheckAndBlocksRepeatingTheAction() async throws {
        let transport = PRLifecycleEditingTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }
        await transport.loseNextMutation()
        model.beginLifecycle(.close)
        model.confirmLifecycle()
        try await wait { model.loading.isEmpty && model.lifecycleConfirmation?.isUnconfirmed == true }
        XCTAssertEqual(model.summary?.state, "OPEN")
        model.lifecycleConfirmationPresented = false
        model.beginLifecycle(.readyForReview)
        XCTAssertFalse(model.lifecycleConfirmationPresented)
        model.confirmLifecycle()

        await transport.revealPendingWrite()
        model.checkLifecycleConfirmation()
        try await wait { model.loading.isEmpty && model.lifecycleConfirmation == nil }
        XCTAssertEqual(model.summary?.state, "CLOSED")
        let writes = await transport.writes
        XCTAssertEqual(writes, ["closePullRequest"])
    }

    func testTopLevelEditReplacesConfirmedBodyAndLateActivityCannotRestoreTheOriginal() async throws {
        let transport = PRLifecycleEditingTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel(); Task { await transport.releaseActivity() } }
        XCTAssertTrue(model.canOpenCommentEditor("top"))
        XCTAssertFalse(model.canDeleteComment("top"), "Edit permission can exist independently of authorship")
        XCTAssertFalse(model.canOpenCommentEditor("restricted"))
        model.openCommentEditor("top")
        model.commentEditBody = "New top-level text"
        await transport.setCommentPermission("top", canUpdate: false)
        await transport.holdNextActivity()
        model.refresh()
        try await wait { await transport.activityIsHeld }
        XCTAssertEqual(model.commentEditBody, "New top-level text")
        await transport.setCommentPermission("top", canUpdate: true)
        model.saveCommentEdit()
        try await wait { model.loading.isEmpty && !model.commentEditorPresented }
        XCTAssertEqual(model.activity.first?.body, "New top-level text")
        await transport.releaseActivity()
        try await wait { await transport.heldActivityFinished }
        XCTAssertEqual(model.activity.first?.body, "New top-level text")
        XCTAssertEqual(model.activity.first?.bodyHTML, "<p>New top-level text</p>")
        XCTAssertTrue(model.canOpenCommentEditor("top"), "A late response must preserve GitHub's confirmed edit permission")
        let writes = await transport.writes
        XCTAssertEqual(writes, ["updateIssueComment"])
    }

    func testInlineEditKeepsDraftAcrossPermissionLossAndRequiresExplicitRebaseOnNewBody() async throws {
        let transport = PRLifecycleEditingTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }
        model.loadReplies("thread")
        try await wait { model.loading.isEmpty && model.threads.first?.comments.nodes.count == 2 }
        model.openCommentEditor("reply")
        model.commentEditBody = "Revised inline reply"
        await transport.changeComment("reply", body: "Changed on GitHub", canUpdate: false)
        model.saveCommentEdit()
        try await wait { model.loading.isEmpty && model.commentEditDraft?.error != nil }
        XCTAssertEqual(model.commentEditBody, "Revised inline reply")
        XCTAssertFalse(model.commentEditPermitted)
        XCTAssertFalse(model.canSaveCommentEdit)
        XCTAssertTrue(model.commentEditorPresented)
        XCTAssertEqual(model.currentCommentEditVersion?.body, "Changed on GitHub")
        model.dismissCommentEditor()
        XCTAssertTrue(model.canOpenCommentEditor("reply"), "The draft remains accessible after permission loss")

        await transport.changeComment("reply", body: "Changed on GitHub", canUpdate: true)
        model.openCommentEditor("reply")
        model.checkCommentEdit()
        try await wait { model.loading.isEmpty && model.commentEditPermitted }
        XCTAssertFalse(model.canSaveCommentEdit)
        XCTAssertEqual(model.currentCommentEditVersion?.body, "Changed on GitHub")
        model.useCurrentCommentVersion()
        XCTAssertTrue(model.canSaveCommentEdit)
        let previousReads = await transport.reads.count
        model.saveCommentEdit()
        try await wait { model.loading.isEmpty && !model.commentEditorPresented }
        XCTAssertEqual(model.threads.first?.comments.nodes.map(\.body), ["Inline starter", "Revised inline reply"])
        try await wait { model.rows.first { $0.id == "reply" }?.body == "Revised inline reply" }
        let reads = await transport.reads.dropFirst(previousReads)
        XCTAssertEqual(reads.sorted(), ["comment", "replies", "threads"])
        let writes = await transport.writes
        XCTAssertEqual(writes, ["updatePullRequestReviewComment"])
    }

    func testLostInlineResponseKeepsDraftUntilTheEditedNodeCanBeReadBack() async throws {
        let transport = PRLifecycleEditingTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }
        model.openCommentEditor("inline")
        model.commentEditBody = "A confirmed edit"
        await transport.loseNextMutation()
        model.saveCommentEdit()
        try await wait { model.loading.isEmpty && model.commentEditDraft?.uncertainBody != nil }
        XCTAssertTrue(model.commentEditorPresented)
        XCTAssertEqual(model.commentEditBody, "A confirmed edit")
        XCTAssertFalse(model.canSaveCommentEdit)
        model.saveCommentEdit()
        model.checkCommentEdit()
        try await wait { model.loading.isEmpty }
        XCTAssertTrue(model.commentEditorPresented)
        XCTAssertNotNil(model.commentEditDraft?.uncertainBody)
        await transport.revealPendingWrite()
        model.checkCommentEdit()
        try await wait { model.loading.isEmpty && !model.commentEditorPresented }
        XCTAssertEqual(model.threads.first?.comments.nodes.first?.body, "A confirmed edit")
        let writes = await transport.writes
        XCTAssertEqual(writes, ["updatePullRequestReviewComment"])
    }

    func testStaleCommentIsPreservedAndAnAlreadyAppliedEditDoesNotWrite() async throws {
        let transport = PRLifecycleEditingTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }
        model.openCommentEditor("top")
        model.commentEditBody = "Keep this draft"
        await transport.changeComment("top", body: "A newer body", canUpdate: true)
        model.saveCommentEdit()
        try await wait { model.loading.isEmpty && model.commentEditDraft?.error?.contains("changed") == true }
        XCTAssertEqual(model.activity.first?.body, "A newer body")
        XCTAssertEqual(model.commentEditBody, "Keep this draft")
        XCTAssertFalse(model.canSaveCommentEdit)
        model.useCurrentCommentVersion()
        XCTAssertTrue(model.canSaveCommentEdit)
        await transport.changeComment("top", body: "Keep this draft", canUpdate: true)
        model.saveCommentEdit()
        try await wait { model.loading.isEmpty && !model.commentEditorPresented }
        XCTAssertEqual(model.activity.first?.body, "Keep this draft")
        let writes = await transport.writes
        XCTAssertTrue(writes.isEmpty)
    }

    private func preparedViewer(_ transport: PRLifecycleEditingTransport) async throws -> PRViewerModel {
        let model = try PRViewerModel(address: address(), service: service(transport))
        model.refresh()
        try await wait { model.loading.isEmpty && model.rows.contains { $0.id == "top" } }
        return model
    }

    private func address() throws -> PullRequestAddress {
        try XCTUnwrap(PullRequestAddress(url: URL(string: "https://github.com/orbit/nova/pull/42")!, host: "github.com"))
    }

    private func service(_ transport: PRLifecycleEditingTransport) -> PullRequestBackend {
        PullRequestBackend(client: GitHubClient(
            transport: transport, credentialSource: PRViewerFixtureCredentials(),
            apiBaseURL: URL(string: "https://api.example.test")!, graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { .now }
        ))
    }

    private func wait(file: StaticString = #filePath, line: UInt = #line, _ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(8)
        while await !condition() {
            if ContinuousClock.now >= deadline {
                XCTFail("The viewer did not reach the expected state", file: file, line: line)
                throw URLError(.timedOut)
            }
            try await Task.sleep(for: .milliseconds(10))
        }
    }
}
