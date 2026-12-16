import GitHubCoreModels
import Foundation
import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class PRViewerGitHubCoreTests: XCTestCase {
    func testRetiredViewerCannotInvalidateNewSessionReadsOrSendAnotherWrite() async throws {
        let transport = PRViewerFixtureTransport()
        let store = AppGitHubFixtureCredentialStore(session: .init(
            accessToken: "fixture-token", tokenType: "Bearer", username: "old-fixture"
        ))
        let backend = SwiftGitHubBackend(
            configuration: .notConfigured,
            credentialStore: store,
            transport: transport,
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!
        )
        let address = try XCTUnwrap(PullRequestAddress(
            url: URL(string: "https://github.com/orbit/nova/pull/42")!, host: "github.com"
        ))
        let oldViewer = backend.makePullRequestService()
        let displayed = try await oldViewer.summary(address)

        // The generation changes even if the replacement has the same bearer value.
        let replacement = GitHubCoreModels.GitHubSession(accessToken: "fixture-token", tokenType: "Bearer", username: "new-fixture")
        try await backend.client.replaceAuthenticatedSession(with: replacement) { _ in
            try store.saveSession(.init(
                accessToken: "fixture-token", tokenType: "Bearer", username: "new-fixture"
            ))
        }
        let newViewer = backend.makePullRequestService()
        await transport.holdNextSummary()
        let newRead = Task { try await newViewer.summary(address) }
        defer { newRead.cancel(); Task { await transport.release(.summary) } }
        try await waitUntil { await transport.isWaiting(.summary) }
        await oldViewer.invalidate(address, resources: [.summary])
        do {
            _ = try await oldViewer.addComment(pullRequestID: XCTUnwrap(displayed.id), body: "Hello **team**")
            XCTFail("A command from the retired viewer must not reach GitHub")
        } catch {
            XCTAssertTrue(error.localizedDescription.contains("session changed"), error.localizedDescription)
        }
        await transport.release(.summary)
        let loaded = try await newRead.value
        XCTAssertEqual(loaded.id, displayed.id)
        let reads = await transport.reads
        XCTAssertEqual(reads, ["summary", "summary"])
        let writes = await transport.mutations
        XCTAssertTrue(writes.isEmpty)
    }

    func testFailedFileRefreshKeepsTheLastConfirmedCatalogAndPatches() async throws {
        let transport = PRViewerFixtureTransport()
        await transport.release(.catalog)
        await transport.release(.patches)
        let model = try makeViewer(transport: transport)
        defer { model.cancel() }
        let diff = try XCTUnwrap(model.diffs)
        model.showsDiffs = true
        try await waitUntil { diff.patches.count == 101 && !diff.loading }
        let paths = diff.files.map(\.path)
        let shas = diff.patches.map(\.sha)
        diff.selectedPath = "File100.swift"

        await transport.failNextCatalogContinuation()
        model.refreshCurrentSection()
        try await waitUntil { !diff.loading && diff.errors["Files"] != nil }
        XCTAssertEqual(diff.files.map(\.path), paths)
        XCTAssertEqual(diff.patches.map(\.sha), shas)
        XCTAssertEqual(diff.selectedPath, "File100.swift")

        await transport.failNextPatchContinuation()
        model.refreshCurrentSection()
        try await waitUntil { !diff.loading && diff.errors["Patches"] != nil }
        XCTAssertEqual(diff.files.map(\.path), paths)
        XCTAssertEqual(diff.patches.map(\.sha), shas)
        XCTAssertEqual(diff.selectedPath, "File100.swift")
    }

    func testReopeningFilesDuringRefreshWaitsForTheReplacementCatalog() async throws {
        let transport = PRViewerFixtureTransport()
        await transport.release(.catalog)
        let model = try makeViewer(transport: transport)
        defer { model.cancel(); Task { await transport.release(.catalog); await transport.release(.patches) } }
        let diff = try XCTUnwrap(model.diffs)
        model.showsDiffs = true
        try await waitUntil { await transport.isWaiting(.patches) && diff.patches.count == 100 && !diff.catalogLoading }

        await transport.holdCatalogContinuation()
        model.refreshCurrentSection()
        try await waitUntil { await transport.isWaiting(.catalog) }
        model.showsDiffs = false
        model.showsDiffs = true
        XCTAssertFalse(diff.patchesLoading)
        XCTAssertEqual(diff.patches.count, 100)

        await transport.release(.catalog)
        await transport.release(.patches)
        try await waitUntil { diff.patches.count == 101 && !diff.loading }
        XCTAssertTrue(diff.errors.isEmpty)
    }

    func testConfirmedViewedWriteSurvivesAStagedSameRevisionCatalog() async throws {
        let transport = PRViewerFixtureTransport()
        await transport.release(.catalog)
        await transport.release(.patches)
        let model = try makeViewer(transport: transport)
        defer { model.cancel(); Task { await transport.release(.catalog) } }
        let diff = try XCTUnwrap(model.diffs)
        model.showsDiffs = true
        try await waitUntil { diff.patches.count == 101 && !diff.loading }
        let target = "File0.swift"
        let initialReads = await transport.catalogReads.count
        XCTAssertFalse(diff.viewed.contains(target))

        await transport.holdCatalogContinuation()
        model.refreshCurrentSection()
        try await waitUntil { await transport.isWaiting(.catalog) }
        diff.setViewed(target, true)
        try await waitUntil { !diff.isWriting && diff.viewed.contains(target) }
        XCTAssertTrue(diff.catalogLoading)
        XCTAssertTrue(diff.collapsed.contains(target))

        await transport.release(.catalog)
        try await waitUntil { !diff.loading }
        XCTAssertEqual(diff.files.count, 101)
        XCTAssertEqual(diff.patches.count, 101)
        XCTAssertTrue(diff.viewed.contains(target))
        XCTAssertTrue(diff.collapsed.contains(target))
        XCTAssertTrue(diff.errors.isEmpty)
        let writes = await transport.mutations
        let refreshReads = await Array(transport.catalogReads.dropFirst(initialReads))
        XCTAssertEqual(writes, ["PRFileViewed"])
        XCTAssertEqual(refreshReads, [nil, "catalog-next", nil])
    }

    func testLateViewedWriteCannotUpdateAReplacementRevision() async throws {
        let transport = PRViewerFixtureTransport()
        await transport.release(.catalog)
        await transport.release(.patches)
        let model = try makeViewer(transport: transport)
        defer {
            model.cancel()
            Task {
                await transport.release(.catalogStart)
                await transport.release(.viewedWrite)
            }
        }
        let diff = try XCTUnwrap(model.diffs)
        model.showsDiffs = true
        try await waitUntil { diff.patches.count == 101 && !diff.loading }
        let target = "File0.swift"

        await transport.holdNextCatalogStart()
        await transport.holdViewedWriteResponse()
        model.refreshCurrentSection()
        try await waitUntil { await transport.isWaiting(.catalogStart) }
        diff.setViewed(target, true)
        try await waitUntil { await transport.isWaiting(.viewedWrite) }

        await transport.changeRevision(base: "next-base", head: "next-head", viewedPaths: ["File100.swift"])
        await transport.release(.catalogStart)
        try await waitUntil { diff.snapshotRevision?.headRefOid == "next-head" && !diff.loading }
        XCTAssertFalse(diff.viewed.contains(target))
        let readsOnReplacement = await transport.catalogReads

        await transport.release(.viewedWrite)
        try await waitUntil { !diff.isWriting }
        XCTAssertEqual(diff.snapshotRevision?.baseRefOid, "next-base")
        XCTAssertFalse(diff.viewed.contains(target))
        XCTAssertFalse(diff.collapsed.contains(target))
        XCTAssertNil(diff.errors[target])
        let finalReads = await transport.catalogReads
        let writes = await transport.mutations
        XCTAssertEqual(finalReads, readsOnReplacement)
        XCTAssertEqual(writes, ["PRFileViewed"])
    }

    func testRefreshKeepsDraftAndReadingAnchorWhileCheckPagesStayIndependent() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try makeViewer(transport: transport)
        defer { model.cancel(); Task { await transport.release(.summary) } }
        model.refresh()
        try await waitUntil { model.loading.isEmpty && !model.rows.isEmpty }
        model.compose()
        model.composerDraft = "Keep this draft"
        model.focus(rowID: "initial")
        let initialReads = await transport.reads

        model.loadChecks()
        try await waitUntil { model.loading.isEmpty }
        let checkReads = await transport.reads.dropFirst(initialReads.count)
        XCTAssertEqual(Array(checkReads), ["checks"])
        XCTAssertEqual(model.activityCursor, "activity-next")

        await transport.holdNextSummary()
        model.refresh()
        try await waitUntil { await transport.isWaiting(.summary) }
        try await waitUntil { model.loading == ["Summary"] }
        XCTAssertEqual(model.summary?.title, "Fixture PR")
        XCTAssertEqual(model.checks.map(\.name), ["build", "lint"])
        XCTAssertEqual(model.activity.map(\.id), ["initial"])
        XCTAssertEqual(model.focusedRowID, "initial")
        XCTAssertEqual(model.composerDraft, "Keep this draft")
        XCTAssertTrue(model.composerPresented)
        let patchPages = await transport.patchPages
        XCTAssertEqual(patchPages, [])
        await transport.release(.summary)
        try await waitUntil { model.loading.isEmpty }
    }

    func testCancelledWriteIsReconciledAndAnOlderActivityPageCannotReplaceIt() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try makeViewer(transport: transport)
        defer { model.cancel(); Task { await transport.release(.activity) } }
        model.refresh()
        try await waitUntil { model.loading.isEmpty }
        await transport.holdActivityContinuation()
        model.loadActivity()
        try await waitUntil { await transport.isWaiting(.activity) }
        await transport.loseNextCommentResponse()

        model.compose()
        model.composerDraft = "Hello **team**"
        model.submitComment()
        try await waitUntil { model.loading.isEmpty && model.activity.contains { $0.id == "posted" } }
        XCTAssertFalse(model.composerPresented)
        XCTAssertNil(model.errors["Comment"])
        XCTAssertEqual(model.activityCursor, "activity-next")
        await transport.release(.activity)
        try await waitUntil { await transport.finishedHeldActivity }
        XCTAssertEqual(model.activity.map(\.id), ["initial", "posted"])
        let writes = await transport.mutations
        XCTAssertEqual(writes, ["PRComment"])
    }

    func testUnconfirmedCommentKeepsDraftAndBlocksDuplicateSubmissionUntilFound() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try makeViewer(transport: transport)
        defer { model.cancel() }
        model.refresh()
        try await waitUntil { model.loading.isEmpty }
        await transport.loseNextCommentResponse(hideConfirmation: true)
        model.compose()
        model.composerDraft = "Hello **team**"
        model.submitComment()
        try await waitUntil { model.loading.isEmpty }
        XCTAssertTrue(model.composerPresented)
        XCTAssertTrue(model.awaitingCommentConfirmation)
        XCTAssertFalse(model.canSubmitComment)
        XCTAssertEqual(model.composerDraft, "Hello **team**")
        model.submitComment()
        let writes = await transport.mutations
        XCTAssertEqual(writes, ["PRComment"])

        await transport.showConfirmation()
        model.checkCommentConfirmation()
        try await waitUntil { model.loading.isEmpty }
        XCTAssertFalse(model.awaitingCommentConfirmation)
        XCTAssertFalse(model.composerPresented)
        XCTAssertEqual(model.composerDraft, "")
        XCTAssertEqual(model.activity.filter { $0.id == "posted" }.count, 1)
    }

    func testDeniedCommentRevalidatesPermissionAndKeepsDraftAccessible() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try makeViewer(transport: transport)
        defer { model.cancel() }
        model.refresh()
        try await waitUntil { model.loading.isEmpty }
        await transport.denyNextComment()
        model.compose()
        model.composerDraft = "Hello **team**"
        model.submitComment()
        try await waitUntil { model.loading.isEmpty }
        XCTAssertEqual(model.summary?.locked, true)
        XCTAssertTrue(model.errors["Comment"]?.contains("locked") == true)
        XCTAssertFalse(model.canSubmitComment)
        XCTAssertFalse(model.awaitingCommentConfirmation)
        model.composerPresented = false
        model.compose()
        XCTAssertTrue(model.composerPresented)
        XCTAssertEqual(model.composerDraft, "Hello **team**")
    }

    func testCheckContinuationRestartsAtNewHeadWithoutReplacingConversation() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try makeViewer(transport: transport)
        defer { model.cancel() }
        model.refresh()
        try await waitUntil { model.loading.isEmpty }
        await transport.changeHead(to: "second-head")
        model.loadChecks()
        try await waitUntil { model.loading.isEmpty }
        XCTAssertEqual(model.checks.map(\.name), ["build"])
        XCTAssertEqual(model.checksCursor, "checks-next")
        XCTAssertEqual(model.summary?.headRefOid, "head")
        XCTAssertEqual(model.activityCursor, "activity-next")
    }

    func testViewerLoadsPagesAndPublishesConfirmedConversationWrites() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try makeViewer(transport: transport)
        defer { model.cancel() }

        model.refresh()
        try await waitUntil { model.loading.isEmpty }
        XCTAssertEqual(model.summary?.title, "Fixture PR")
        XCTAssertEqual(model.summary?.bodyHTML, "<p>Description</p>")
        XCTAssertEqual(model.checks.map(\.name), ["build"])
        XCTAssertEqual(model.activity.map(\.id), ["initial"])
        XCTAssertEqual(model.threads.first?.comments.nodes.map(\.id), ["starter"])

        model.loadChecks()
        model.loadActivity()
        model.loadReplies("thread")
        try await waitUntil { model.loading.isEmpty }
        XCTAssertEqual(model.checks.map(\.name), ["build", "lint"])
        XCTAssertEqual(model.activity.map(\.id), ["initial", "older"])
        XCTAssertEqual(model.threads.first?.comments.nodes.map(\.id), ["starter", "later-reply"])
        XCTAssertNil(model.checksCursor)
        XCTAssertNil(model.activityCursor)

        model.compose()
        model.composerDraft = "Hello **team**"
        let readsBeforeComment = await transport.reads.count
        model.submitComment()
        try await waitUntil { model.loading.isEmpty }
        XCTAssertEqual(model.activity.last?.id, "posted")
        XCTAssertEqual(model.activity.last?.body, "Hello **team**")
        XCTAssertFalse(model.composerPresented)
        XCTAssertTrue(model.canDeleteComment("posted"))
        let commentReads = await transport.reads.dropFirst(readsBeforeComment)
        XCTAssertEqual(Array(commentReads), ["activity", "activity"])

        model.requestCommentDeletion("posted")
        model.deleteConfirmedComment()
        try await waitUntil { model.loading.isEmpty }
        XCTAssertTrue(model.errors["Delete:posted"]?.contains("You can only delete your own comments") == true)
        XCTAssertEqual(model.activity.last?.id, "posted")
        let writes = await transport.mutations
        XCTAssertEqual(writes, ["PRComment"])
    }

    func testViewerKeepsDiffNavigationWhilePagesLoadAndRejectsStaleWrite() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try makeViewer(transport: transport)
        let diff = try XCTUnwrap(model.diffs)
        defer {
            model.cancel()
            Task {
                await transport.release(.catalog)
                await transport.release(.patches)
            }
        }

        model.refresh()
        model.showsDiffs = true
        try await waitUntil { model.threads.count == 1 && diff.files.count == 100 && diff.patches.count == 100 }
        let target = "File100.swift"
        diff.query = "File0.swift"
        diff.extensions = ["md"]
        model.openDiffThread("thread")
        XCTAssertTrue(model.showsDiffs)
        XCTAssertEqual(diff.selectedPath, target)
        XCTAssertEqual(diff.focusedThreadID, "thread")
        XCTAssertTrue(diff.query.isEmpty && diff.extensions.isEmpty)
        XCTAssertNil(diff.selectedPatch)

        await transport.release(.catalog)
        try await waitUntil { diff.selectedFile?.path == target && !diff.catalogLoading }
        XCTAssertEqual(diff.focusedThreadID, "thread")
        XCTAssertTrue(diff.viewed.contains(target))
        XCTAssertFalse(diff.collapsed.contains(target))
        XCTAssertNil(diff.selectedPatch)

        await transport.release(.patches)
        try await waitUntil { !diff.loading }
        XCTAssertEqual(diff.selectedPatch?.filename, target)
        XCTAssertEqual(diff.visiblePath, target)
        XCTAssertEqual(diff.focusedThreadID, "thread")
        XCTAssertTrue(diff.errors.isEmpty)

        await transport.changeHead(to: "new-head")
        diff.setViewed(target, false)
        try await waitUntil { !diff.isWriting }
        XCTAssertTrue(diff.viewed.contains(target))
        XCTAssertTrue(diff.errors[target]?.contains("This PR changed on GitHub") == true)
        let staleWrites = await transport.mutations
        XCTAssertTrue(staleWrites.isEmpty)

        await transport.changeHead(to: "head")
        diff.setViewed(target, false)
        try await waitUntil { !diff.isWriting }
        XCTAssertFalse(diff.viewed.contains(target))
        XCTAssertFalse(diff.collapsed.contains(target))
        let confirmedWrites = await transport.mutations
        XCTAssertEqual(confirmedWrites, ["PRFileViewed"])
    }

    func testBaseOnlyChangeAndForcePushRejectUnconfirmedPatchPages() async throws {
        for (base, head) in [("new-base", "head"), ("base", "new-head")] {
            let transport = PRViewerFixtureTransport()
            let model = try makeViewer(transport: transport)
            let diff = try XCTUnwrap(model.diffs)
            defer { model.cancel(); Task { await transport.release(.patches) } }
            await transport.release(.catalog)
            model.showsDiffs = true
            try await waitUntil { await transport.patchPages == [1, 2] && diff.patches.count == 100 && !diff.catalogLoading }

            let path = "File0.swift"
            diff.selectedPath = path
            diff.selectLines(path: path, start: 1, end: 1, startSide: .right, endSide: .right)
            diff.composeComment()
            diff.commentDraft = "Keep this draft"

            await transport.changeRevision(base: base, head: head)
            await transport.release(.patches)
            try await waitUntil { !diff.loading }
            XCTAssertTrue(diff.patches.isEmpty)
            XCTAssertNil(diff.nextPatchPage)
            XCTAssertTrue(diff.errors["Revision"]?.contains("This PR changed on GitHub") == true)
            XCTAssertFalse(diff.composerPresented)
            XCTAssertEqual(diff.selectedPath, path)

            model.refreshCurrentSection()
            try await waitUntil { !diff.loading && diff.patches.count == 101 }
            XCTAssertEqual(diff.selectedPath, path)
            XCTAssertEqual(diff.selectedPatch?.sha, "\(base)-\(head)-blob0")
            diff.selectLines(path: path, start: 1, end: 1, startSide: .right, endSide: .right)
            diff.composeComment()
            XCTAssertEqual(diff.commentDraft, "Keep this draft")
            XCTAssertTrue(diff.errors.isEmpty)
        }
    }

    func testConversationRefreshMakesNoPatchRequestsAndRejectsLateResults() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try makeViewer(transport: transport)
        let diff = try XCTUnwrap(model.diffs)
        defer { model.cancel(); Task { await transport.release(.patches) } }
        await transport.release(.catalog)

        model.refreshCurrentSection()
        try await waitUntil { model.loading.isEmpty }
        let initialPages = await transport.patchPages
        XCTAssertEqual(initialPages, [])
        model.showsDiffs = true
        try await waitUntil { await transport.patchPages == [1, 2] && diff.patches.count == 100 }

        model.showsDiffs = false
        await transport.changeRevision(base: "new-base", head: "head")
        model.refreshCurrentSection()
        try await waitUntil { model.loading.isEmpty }
        let refreshedPages = await transport.patchPages
        XCTAssertEqual(refreshedPages, [1, 2])
        XCTAssertTrue(diff.patches.isEmpty)
        XCTAssertFalse(diff.loading)

        model.showsDiffs = true
        try await waitUntil { !diff.loading && diff.patches.count == 101 }
        let reopenedPages = await transport.patchPages
        XCTAssertEqual(reopenedPages, [1, 2, 1, 2])
        await transport.release(.patches)
        try await waitUntil { await transport.completedPatchPages == [1, 1, 2, 2] }
        XCTAssertEqual(diff.patches.last?.sha, "new-base-head-blob100")
        XCTAssertTrue(diff.errors.isEmpty)
    }

    private func makeViewer(transport: PRViewerFixtureTransport) throws -> PRViewerModel {
        let client = GitHubClient(
            transport: transport,
            credentialSource: PRViewerFixtureCredentials(),
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { Date(timeIntervalSince1970: 0) }
        )
        let url = URL(string: "https://github.com/orbit/nova/pull/42")!
        let address = try XCTUnwrap(PullRequestAddress(url: url, host: "github.com"))
        return PRViewerModel(address: address, service: PullRequestBackend(client: client))
    }

    private func waitUntil(_ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while await !condition() {
            guard ContinuousClock.now < deadline else { throw URLError(.timedOut) }
            try await Task.sleep(for: .milliseconds(10))
        }
    }
}

struct PRViewerFixtureCredentials: GitHubCredentialSource {
    func loadSession() throws -> GitHubCoreModels.GitHubSession? {
        GitHubCoreModels.GitHubSession(accessToken: "fixture-token", tokenType: "Bearer")
    }
}

actor PRViewerFixtureTransport: GitHubHTTPTransport {
    enum Page: Hashable { case catalogStart, catalog, patches, summary, activity, review, viewedWrite }
    enum ReviewResponse { case confirmed, denied, invalidLine, lost, movedHead }

    private let host: String
    private var released: Set<Page> = []
    private var pending: [Page: CheckedContinuation<Void, Never>] = [:]
    private var base = "base"
    private var head = "head"
    private var viewedPaths: Set<String> = ["File100.swift"]
    private var gateCatalogStart = false
    private var holdViewedWrite = false
    private var gateSummary = false
    private var gateActivity = false
    private var failCatalogContinuation = false
    private var failPatchContinuation = false
    private var loseCommentResponse = false
    private var hideCommentConfirmation = false
    private var denyComment = false
    private var locked = false
    private var postedAt: Date?
    private var reviewResponse = ReviewResponse.confirmed
    private var holdReview = false
    private var viewerDidAuthor = false
    private var review: [String: Any]?
    private var reviewThreads: [[String: Any]] = []
    private var largeThreadBody: String?
    private var hideReview = false
    private(set) var finishedHeldActivity = false
    private(set) var reads: [String] = []
    private(set) var catalogReads: [String?] = []
    private(set) var mutations: [String] = []
    private(set) var patchPages: [Int] = []
    private(set) var completedPatchPages: [Int] = []

    init(host: String = "api.example.test") { self.host = host }

    func changeHead(to value: String) { head = value }
    func changeRevision(base: String, head: String, viewedPaths: Set<String>? = nil) {
        self.base = base
        self.head = head
        if let viewedPaths { self.viewedPaths = viewedPaths }
    }
    func holdNextSummary() { gateSummary = true }
    func holdActivityContinuation() { gateActivity = true }
    func holdCatalogContinuation() { released.remove(.catalog) }
    func holdNextCatalogStart() { gateCatalogStart = true }
    func holdViewedWriteResponse() { holdViewedWrite = true }
    func failNextCatalogContinuation() { failCatalogContinuation = true }
    func failNextPatchContinuation() { failPatchContinuation = true }
    func isWaiting(_ page: Page) -> Bool { pending[page] != nil }
    func showConfirmation() { hideCommentConfirmation = false }
    func denyNextComment() { denyComment = true }
    func useLargeThreads(body: String) { largeThreadBody = body }
    func setReviewResponse(_ response: ReviewResponse, held: Bool = false) {
        reviewResponse = response
        holdReview = held
        hideReview = response == .lost
    }
    func showReview() { hideReview = false }
    func setViewerAsAuthor() { viewerDidAuthor = true }
    func loseNextCommentResponse(hideConfirmation: Bool = false) {
        loseCommentResponse = true
        hideCommentConfirmation = hideConfirmation
    }

    func release(_ page: Page) {
        released.insert(page)
        pending.removeValue(forKey: page)?.resume()
    }

    private func waitForRelease(_ page: Page) async {
        if !released.contains(page), pending[page] == nil { await withCheckedContinuation { pending[page] = $0 } }
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        let url = try XCTUnwrap(request.url)
        XCTAssertEqual(url.host, host)
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer fixture-token")
        let payload: Any
        if url.path == "/graphql" {
            XCTAssertEqual(request.httpMethod, "POST")
            payload = try await graphQL(request)
        } else {
            XCTAssertEqual(request.httpMethod, "GET")
            XCTAssertEqual(url.path, "/repos/orbit/nova/pulls/42/files")
            let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
            XCTAssertEqual(query.first { $0.name == "per_page" }?.value, "100")
            let page = try XCTUnwrap(query.first { $0.name == "page" }.flatMap { Int($0.value ?? "") })
            XCTAssertTrue(page == 1 || page == 2)
            let revisionAtRequest = "\(base)-\(head)"
            patchPages.append(page)
            if page == 2, failPatchContinuation {
                failPatchContinuation = false
                throw URLError(.networkConnectionLost)
            }
            if page == 2 { await waitForRelease(.patches) }
            let indexes = page == 2 ? 100..<101 : 0..<100
            payload = indexes.map { ["filename": "File\($0).swift", "sha": "\(revisionAtRequest)-blob\($0)", "patch": "@@ -1 +1 @@\n-old\n+new"] }
            completedPatchPages.append(page)
        }
        return (try JSONSerialization.data(withJSONObject: payload), HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil)!)
    }

    private func graphQL(_ request: URLRequest) async throws -> [String: Any] {
        let body = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(request.httpBody)) as? [String: Any])
        let query = try XCTUnwrap(body["query"] as? String)
        let variables = try XCTUnwrap(body["variables"] as? [String: Any])
        let after = variables["after"] as? String
        if query.hasPrefix("query PRViewer") {
            XCTAssertEqual(variables["owner"] as? String, "orbit")
            XCTAssertEqual(variables["name"] as? String, "nova")
            XCTAssertEqual(variables["number"] as? Int, 42)
            if query.contains("files(first:"), after != nil, failCatalogContinuation {
                failCatalogContinuation = false
                throw URLError(.networkConnectionLost)
            }
            return ["data": ["repository": ["pullRequest": await pullRequest(query: query, after: after)]]]
        }
        if query.hasPrefix("query PRReplies") {
            XCTAssertEqual(variables["id"] as? String, "thread")
            if after == nil { return ["data": ["node": ["comments": connection([comment("starter"), comment("later-reply")])]]] }
            XCTAssertEqual(after, "replies-next")
            return ["data": ["node": ["comments": connection([comment("later-reply")])]]]
        }
        if query.hasPrefix("mutation PRComment") {
            XCTAssertEqual(variables["id"] as? String, "PR42")
            XCTAssertEqual(variables["body"] as? String, "Hello **team**")
            mutations.append("PRComment")
            if denyComment {
                denyComment = false
                locked = true
                return ["data": ["addComment": NSNull()], "errors": [["type": "FORBIDDEN", "path": ["addComment"], "message": "Conversation is locked"]]]
            }
            postedAt = .now
            if loseCommentResponse {
                loseCommentResponse = false
                throw CancellationError()
            }
            return ["data": ["addComment": ["commentEdge": ["node": postedComment]]]]
        }
        if query.hasPrefix("mutation SubmitPullRequestReview") {
            return try await submitReview(variables)
        }
        if query.hasPrefix("query PRDeleteCommentPermission") {
            XCTAssertEqual(variables["id"] as? String, "posted")
            return ["data": ["node": ["id": "posted", "__typename": "IssueComment", "viewerDidAuthor": true, "viewerCanDelete": false]]]
        }
        if query.hasPrefix("mutation PRFileViewed") {
            let input = try XCTUnwrap(variables["input"] as? [String: String])
            let path = try XCTUnwrap(input["path"])
            XCTAssertEqual(input["pullRequestId"], "PR42")
            XCTAssertTrue(["File0.swift", "File100.swift"].contains(path))
            let viewed = query.contains("action: markFileAsViewed")
            XCTAssertTrue(viewed || query.contains("action: unmarkFileAsViewed"))
            mutations.append("PRFileViewed")
            if viewed { viewedPaths.insert(path) } else { viewedPaths.remove(path) }
            let writtenRevision = revision
            if holdViewedWrite { await waitForRelease(.viewedWrite) }
            return ["data": ["action": ["pullRequest": writtenRevision]]]
        }
        XCTFail("Unexpected fixture query: \(query)")
        throw URLError(.unsupportedURL)
    }

    private var revision: [String: String] { ["id": "PR42", "baseRefOid": base, "headRefOid": head] }

    private func submitReview(_ variables: [String: Any]) async throws -> [String: Any] {
        let input = try XCTUnwrap(variables["input"] as? [String: Any])
        let event = try XCTUnwrap(input["event"] as? String)
        let commit = try XCTUnwrap(input["commitOID"] as? String)
        let mutationID = try XCTUnwrap(input["clientMutationId"] as? String)
        XCTAssertEqual(input["pullRequestId"] as? String, "PR42")
        XCTAssertEqual(commit, head)
        mutations.append(event)
        if holdReview { await waitForRelease(.review) }
        if reviewResponse == .denied {
            locked = true
            return ["data": ["addPullRequestReview": NSNull()],
                    "errors": [["type": "FORBIDDEN", "path": ["addPullRequestReview"], "message": "Review permission denied"]]]
        }
        if reviewResponse == .invalidLine {
            return ["data": ["addPullRequestReview": NSNull()],
                    "errors": [["type": "UNPROCESSABLE", "path": ["addPullRequestReview"], "message": "Line must be part of the diff"]]]
        }
        let state = ["COMMENT": "COMMENTED", "APPROVE": "APPROVED", "REQUEST_CHANGES": "CHANGES_REQUESTED"][event]
        let annotations = input["threads"] as? [[String: Any]] ?? []
        let reviewID = "review-\(mutations.count)"
        let posted: [String: Any] = [
            "id": reviewID, "__typename": "PullRequestReview", "state": try XCTUnwrap(state),
            "body": input["body"] as? String ?? "", "reviewedCommit": ["oid": commit],
            "submittedAt": ISO8601DateFormatter().string(from: .now), "viewerDidAuthor": true,
            "comments": ["totalCount": annotations.count], "url": "https://github.com/orbit/nova/pull/42#\(reviewID)"
        ]
        review = posted
        reviewThreads = annotations.map { annotation in
            var thread: [String: Any] = [
                "path": annotation["path"] ?? "", "originalLine": annotation["line"] ?? 0,
                "diffSide": annotation["side"] ?? "",
                "comments": ["nodes": [["body": annotation["body"] ?? "", "pullRequestReview": ["id": reviewID]]]]
            ]
            thread["originalStartLine"] = annotation["startLine"]
            thread["startDiffSide"] = annotation["startSide"]
            return thread
        }
        if reviewResponse == .movedHead { head = "advanced-after-review-preflight" }
        if reviewResponse == .lost { throw URLError(.networkConnectionLost) }
        return ["data": ["addPullRequestReview": ["clientMutationId": mutationID, "pullRequestReview": posted]]]
    }

    private func pullRequest(query: String, after: String?) async -> [String: Any] {
        if query.contains("files(first:") {
            XCTAssertTrue(after == nil || after == "catalog-next")
            catalogReads.append(after)
            if after == nil, gateCatalogStart {
                gateCatalogStart = false
                await waitForRelease(.catalogStart)
            }
            if after != nil { await waitForRelease(.catalog) }
            let indexes = after == nil ? 0..<100 : 100..<101
            let files: [[String: Any]] = indexes.map {
                let path = "File\($0).swift"
                return ["path": path, "changeType": "MODIFIED", "additions": 1, "deletions": 1, "viewerViewedState": viewedPaths.contains(path) ? "VIEWED" : "UNVIEWED"]
            }
            // Return the focused file as viewed to exercise automatic expansion when it arrives.
            let fields: [String: Any] = ["changedFiles": 101, "files": connection(files, next: after == nil ? "catalog-next" : nil)]
            return fields.merging(revision) { current, _ in current }
        }
        if query.contains("reviewThreads(first:") {
            reads.append("threads")
            if let body = largeThreadBody {
                let threads: [[String: Any]] = (1...25).map { thread in
                    let comments = (1...20).map { index in comment("comment-\(thread)-\(index)", body: body) }
                    return [
                        "id": "thread-\(thread)", "path": "File100.swift", "line": thread, "diffSide": "RIGHT",
                        "isResolved": false, "isOutdated": false, "viewerCanReply": true,
                        "comments": connection(comments, next: "replies-\(thread)")
                    ]
                }
                return ["reviewThreads": connection(threads, next: "more-threads")]
            }
            let thread: [String: Any] = ["id": "thread", "path": "File100.swift", "line": 1, "diffSide": "RIGHT",
                "isResolved": false, "isOutdated": false, "viewerCanReply": true,
                "comments": connection([comment("starter")], next: "replies-next")]
            return ["reviewThreads": connection([thread])]
        }
        if query.contains("timelineItems(first:") {
            reads.append("activity")
            XCTAssertTrue(after == nil || after == "activity-next")
            var nodes = [comment(after == nil ? "initial" : "older")]
            if gateActivity, after != nil {
                gateActivity = false
                await waitForRelease(.activity)
                finishedHeldActivity = true
            } else if postedAt != nil, !hideCommentConfirmation, after == nil, gateActivity == false, pending[.activity] != nil {
                nodes.append(postedComment)
            }
            return ["timelineItems": connection(nodes, next: after == nil ? "activity-next" : nil)]
        }
        if query.contains("contexts(first:") {
            reads.append("checks")
            XCTAssertFalse(query.contains("bodyHTML"))
            XCTAssertTrue(after == nil || after == "checks-next")
            let check = ["name": after == nil ? "build" : "lint", "status": "COMPLETED", "conclusion": "SUCCESS"]
            let contexts = connection([check], next: after == nil ? "checks-next" : nil)
            return ["headRefOid": head, "commits": ["nodes": [["commit": ["statusCheckRollup": ["contexts": contexts]]]]]]
        }
        if query.contains("comments(last: 50)") {
            reads.append("recentComments")
            return ["comments": ["nodes": postedAt != nil && !hideCommentConfirmation ? [postedComment] : []]]
        }
        if query.contains("reviews(last: 20) { nodes { id } }") {
            reads.append("review preflight")
            var fields: [String: Any] = revision
            fields["state"] = "OPEN"
            fields["isDraft"] = false
            fields["locked"] = locked
            fields["viewerDidAuthor"] = viewerDidAuthor
            fields["repository"] = ["viewerPermission": "READ"]
            if let id = review?["id"] { fields["reviews"] = ["nodes": [["id": id]]] }
            return fields
        }
        if query.contains("reviews(last: 20)") {
            reads.append("review confirmation")
            if !hideReview, let review { return ["id": "PR42", "reviews": ["nodes": [review]]] }
            return ["id": "PR42"]
        }
        if query.contains("reviewThreads(last: 100)") {
            reads.append("review annotation confirmation")
            return ["reviewThreads": ["nodes": reviewThreads]]
        }
        if query.contains("bodyHTML") {
            reads.append("summary")
            if gateSummary {
                gateSummary = false
                await waitForRelease(.summary)
            }
            XCTAssertFalse(query.contains("contexts(first:"))
            return ["id": "PR42", "title": "Fixture PR", "body": "Description", "bodyHTML": "<p>Description</p>", "viewerCanUpdate": true, "locked": locked,
                    "viewerDidAuthor": viewerDidAuthor, "baseRefOid": base,
                    "state": "OPEN", "isDraft": false, "createdAt": "2026-10-10T00:00:00Z", "headRefName": "feature",
                    "baseRefName": "main", "additions": 1, "deletions": 1, "mergeable": "MERGEABLE",
                    "headRefOid": head, "commits": ["totalCount": 1]]
        }
        XCTAssertTrue(query.contains("id baseRefOid headRefOid"))
        XCTAssertFalse(query.contains("$after"))
        return revision
    }

    private func connection(_ nodes: [[String: Any]], next: String? = nil) -> [String: Any] {
        let pageInfo: [String: Any] = next.map { ["hasNextPage": true, "endCursor": $0] } ?? ["hasNextPage": false]
        return ["nodes": nodes, "pageInfo": pageInfo]
    }

    private func comment(_ id: String, body: String = "Fixture comment") -> [String: Any] {
        ["id": id, "__typename": "IssueComment", "body": body, "bodyHTML": "<p>\(body)</p>",
         "url": "https://github.com/orbit/nova/pull/42#\(id)", "createdAt": "2026-10-10T00:00:00Z",
         "viewerDidAuthor": true, "viewerCanDelete": true]
    }

    private var postedComment: [String: Any] {
        var result = comment("posted", body: "Hello **team**")
        result["createdAt"] = ISO8601DateFormatter().string(from: postedAt ?? .now)
        return result
    }
}
