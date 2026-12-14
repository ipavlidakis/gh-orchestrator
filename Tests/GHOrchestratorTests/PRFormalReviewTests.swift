import AppKit
import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class PRFormalReviewTests: XCTestCase {
    func testSubmitEveryReviewOutcomeAndRefreshOnlyAffectedSections() async throws {
        for (event, state) in [(PRReviewEvent.comment, "COMMENTED"), (.approve, "APPROVED"), (.requestChanges, "CHANGES_REQUESTED")] {
            let transport = PRViewerFixtureTransport()
            let model = try await preparedViewer(transport)
            defer { model.cancel() }
            model.openReview()
            model.reviewDraft.event = event
            if event != .approve { model.reviewDraft.body = "Review of the displayed changes." }
            if event == .comment { _ = try await stageLine(on: model) }
            let initialReads = await transport.reads
            model.submitReview()
            model.submitReview()
            try await wait { !model.reviewDraft.isPresented && model.loading.isEmpty }
            XCTAssertEqual(model.activity.filter { $0.state == state }.count, 1)
            XCTAssertNil(model.reviewDraft.revision)
            XCTAssertEqual(model.reviewDraft.body, "")
            let writes = await transport.mutations
            let reads = await transport.reads.dropFirst(initialReads.count)
            XCTAssertEqual(writes, [event.rawValue])
            let expected = ["review preflight", "activity", "summary"] + (event == .comment ? ["threads"] : [])
            XCTAssertEqual(reads.sorted(), expected.sorted())
        }
    }

    func testDeniedReviewKeepsItsTextOutcomeAndLineSelectionThroughRefresh() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }
        let annotation = try await stageLine(on: model)
        model.openReview()
        model.reviewDraft.event = .requestChanges
        model.reviewDraft.body = "Keep the review summary."
        await transport.setReviewResponse(.denied)
        model.submitReview()
        try await wait { model.loading.isEmpty }
        XCTAssertTrue(model.reviewDraft.error?.contains("Review permission denied") == true)
        XCTAssertTrue(model.reviewDraft.isPresented)
        XCTAssertNil(model.reviewDraft.uncertain)
        XCTAssertFalse(model.canSubmitReview)

        model.reviewDraft.isPresented = false
        model.refreshCurrentSection()
        try await wait { model.loading.isEmpty && model.diffs?.loading == false }
        model.openReview()
        XCTAssertTrue(model.reviewDraft.isPresented)
        XCTAssertEqual(model.reviewDraft.event, .requestChanges)
        XCTAssertEqual(model.reviewDraft.body, "Keep the review summary.")
        XCTAssertEqual(model.reviewDraft.annotations, [annotation])
        let writes = await transport.mutations
        XCTAssertEqual(writes, ["REQUEST_CHANGES"])
    }

    func testBothSelfReviewVerdictsAreUnavailableAndCommentStillWorks() async throws {
        let transport = PRViewerFixtureTransport()
        await transport.setViewerAsAuthor()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }
        model.openReview()
        model.reviewDraft.body = "My own review note."
        for event in [PRReviewEvent.approve, .requestChanges] {
            model.reviewDraft.event = event
            XCTAssertFalse(model.canSubmitReview)
            model.submitReview()
        }
        let noWrites = await transport.mutations
        XCTAssertTrue(noWrites.isEmpty)

        model.reviewDraft.event = .comment
        XCTAssertTrue(model.canSubmitReview)
        model.submitReview()
        try await wait { model.loading.isEmpty && !model.reviewDraft.isPresented }
        let writes = await transport.mutations
        XCTAssertEqual(writes, ["COMMENT"])
    }

    func testInvalidLineResponseLeavesTheAnnotationAvailableToCorrect() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }
        let annotation = try await stageLine(on: model)
        await transport.setReviewResponse(.invalidLine)
        model.openReview()
        model.submitReview()
        try await wait { model.loading.isEmpty }
        XCTAssertTrue(model.reviewDraft.isPresented)
        XCTAssertTrue(model.reviewDraft.error?.contains("Line must be part of the diff") == true)
        XCTAssertNil(model.reviewDraft.uncertain)
        XCTAssertEqual(model.reviewDraft.annotations, [annotation])
        let writes = await transport.mutations
        XCTAssertEqual(writes, ["COMMENT"])
    }

    func testBaseOnlyChangeRequiresRefreshAndKeepsStaleLineAnnotations() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }
        let annotation = try await stageLine(on: model)
        model.openReview()
        model.reviewDraft.body = "Review the original base."
        await transport.changeRevision(base: "moved-base", head: "head")
        model.submitReview()
        try await wait { model.loading.isEmpty }
        XCTAssertTrue(model.reviewDraft.requiresRefresh)
        XCTAssertTrue(model.reviewDraft.isPresented)
        XCTAssertEqual(model.reviewDraft.annotations, [annotation])
        XCTAssertFalse(model.canSubmitReview)
        let noWrites = await transport.mutations
        XCTAssertTrue(noWrites.isEmpty)

        model.refreshReviewRevision()
        try await wait { model.loading.isEmpty && model.diffs?.loading == false }
        XCTAssertTrue(model.reviewRevisionChanged)
        model.useDisplayedReviewRevision()
        XCTAssertEqual(model.reviewDraft.revision?.baseRefOid, "base")
        XCTAssertEqual(model.reviewDraft.body, "Review the original base.")
        model.reviewDraft.annotations.removeAll()
        model.useDisplayedReviewRevision()
        XCTAssertEqual(model.reviewDraft.revision?.baseRefOid, "moved-base")
        XCTAssertTrue(model.canSubmitReview)
    }

    func testUnconfirmedReviewKeepsDraftAndSuppressesAnotherPostUntilReadBack() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try await preparedViewer(transport)
        defer {
            model.cancel()
            Task { await transport.release(.review) }
        }
        let annotation = try await stageLine(on: model)
        model.openReview()
        model.reviewDraft.body = "A review needing confirmation."
        await transport.setReviewResponse(.lost, held: true)
        model.submitReview()
        try await wait { await transport.isWaiting(.review) }
        XCTAssertTrue(model.reviewBusy)
        model.submitReview()
        await transport.release(.review)
        try await wait { model.reviewDraft.uncertain != nil && model.loading.isEmpty }
        model.submitReview()
        model.checkReviewConfirmation()
        try await wait { model.loading.isEmpty }
        XCTAssertTrue(model.reviewDraft.isPresented)
        XCTAssertFalse(model.canSubmitReview)
        XCTAssertEqual(model.reviewDraft.body, "A review needing confirmation.")
        XCTAssertEqual(model.reviewDraft.annotations, [annotation])

        await transport.showReview()
        model.checkReviewConfirmation()
        try await wait { model.loading.isEmpty && model.reviewDraft.uncertain == nil }
        XCTAssertFalse(model.reviewDraft.isPresented)
        XCTAssertTrue(model.reviewDraft.annotations.isEmpty)
        XCTAssertEqual(model.activity.filter { $0.id == "review-1" }.count, 1)
        let writes = await transport.mutations
        let reads = await transport.reads
        XCTAssertEqual(writes, ["COMMENT"])
        XCTAssertEqual(reads.filter { $0 == "review confirmation" }.count, 2)
        XCTAssertEqual(reads.filter { $0 == "review annotation confirmation" }.count, 1)
    }

    func testAcceptedReviewSurfacesAHeadThatMovesAfterPreflight() async throws {
        let transport = PRViewerFixtureTransport()
        let model = try await preparedViewer(transport)
        defer { model.cancel() }
        model.openReview()
        model.reviewDraft.event = .approve
        await transport.setReviewResponse(.movedHead)
        model.submitReview()
        try await wait { model.loading.isEmpty && !model.reviewDraft.isPresented }
        XCTAssertEqual(model.summary?.headRefOid, "advanced-after-review-preflight")
        XCTAssertEqual(model.reviewDraft.postedReview?.revision.headRefOid, "head")
        XCTAssertTrue(model.postedReviewRevisionChanged)
        XCTAssertEqual(model.activity.last?.state, "APPROVED")
    }

    func testNativeReviewSheetOpensFromToolbarAndKeepsUnconfirmedSubmissionVisible() async throws {
        let transport = PRViewerFixtureTransport()
        let viewer = PRViewerWindowController(address: try address(), service: service(transport), openBrowser: { _ in }, onClose: {})
        defer { viewer.close() }
        viewer.present(url: viewer.model.address.url)
        let window = try XCTUnwrap(viewer.window)
        let model = viewer.model
        try await wait { model.canOpenReview && model.loading.isEmpty }
        try await wait { window.toolbar?.items.first { $0.itemIdentifier.rawValue == "formalReview" }?.view != nil }
        let reviewButton = try XCTUnwrap(window.toolbar?.items.first { $0.itemIdentifier.rawValue == "formalReview" }?.view)
        try clickToolbarItem(reviewButton)
        try await wait { window.attachedSheet?.contentView != nil }
        let sheet = try XCTUnwrap(window.attachedSheet)
        let content = try XCTUnwrap(sheet.contentView)
        try await wait { self.editor(in: content) != nil }
        let editor = try XCTUnwrap(editor(in: content))
        sheet.makeFirstResponder(editor)
        editor.insertText("Reviewed in the native sheet.", replacementRange: editor.selectedRange())
        try await wait { model.reviewDraft.body == "Reviewed in the native sheet." && model.canSubmitReview }
        try await captureReviewSheet(sheet)
        await transport.setReviewResponse(.lost)
        let submit = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: .command,
            timestamp: 0, windowNumber: sheet.windowNumber, context: nil,
            characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36))
        XCTAssertTrue(sheet.performKeyEquivalent(with: submit))
        try await wait { model.reviewDraft.uncertain != nil && model.loading.isEmpty }
        XCTAssertTrue(window.attachedSheet === sheet)
        XCTAssertFalse(model.canSubmitReview)
        _ = sheet.performKeyEquivalent(with: submit)
        let writes = await transport.mutations
        XCTAssertEqual(writes, ["COMMENT"])
        try await captureReviewSheet(sheet, named: "review-unconfirmed")

        await transport.showReview()
        model.checkReviewConfirmation()
        try await wait { window.attachedSheet == nil && model.loading.isEmpty }
        XCTAssertEqual(model.activity.last?.body, "Reviewed in the native sheet.")
    }

    private func stageLine(on model: PRViewerModel) async throws -> PRReviewAnnotation {
        model.showsDiffs = true
        let diff = try XCTUnwrap(model.diffs)
        try await wait { !diff.loading && diff.selectedPatch?.patch != nil }
        let path = try XCTUnwrap(diff.selectedPath)
        diff.selectLines(path: path, start: 1, end: 1, startSide: .left, endSide: .left)
        diff.composeComment()
        diff.commentDraft = "Keep the old-line annotation."
        XCTAssertTrue(model.canAddReviewAnnotation)
        model.addReviewAnnotation()
        XCTAssertFalse(diff.composerPresented)
        return try XCTUnwrap(model.reviewDraft.annotations.first)
    }

    private func preparedViewer(_ transport: PRViewerFixtureTransport) async throws -> PRViewerModel {
        await transport.release(.catalog)
        await transport.release(.patches)
        let model = try PRViewerModel(address: address(), service: service(transport))
        model.refresh()
        try await wait { model.loading.isEmpty && model.summary != nil }
        return model
    }

    private func address() throws -> PullRequestAddress {
        try XCTUnwrap(PullRequestAddress(url: URL(string: "https://github.com/orbit/nova/pull/42")!, host: "github.com"))
    }

    private func service(_ transport: PRViewerFixtureTransport) -> GitHubCorePullRequestDetailService {
        GitHubCorePullRequestDetailService(client: GitHubClient(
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

    private func clickToolbarItem(_ view: NSView) throws {
        let window = try XCTUnwrap(view.window)
        let point = view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
            NSApp.postEvent(event, atStart: false)
        }
    }

    private func editor(in view: NSView) -> NSTextView? {
        if let editor = view as? NSTextView, editor.isEditable { return editor }
        return view.subviews.lazy.compactMap { self.editor(in: $0) }.first
    }

    private func captureReviewSheet(_ sheet: NSWindow, named filename: String = "review-sheet") async throws {
        guard let directory = ProcessInfo.processInfo.environment["AGENT_REVIEW_SCREENSHOTS"] else { return }
        let content = try XCTUnwrap(sheet.contentView)
        for (name, appearance) in [("light", NSAppearance.Name.aqua), ("dark", .darkAqua)] {
            sheet.appearance = NSAppearance(named: appearance)
            try await Task.sleep(for: .milliseconds(200))
            let bitmap = try XCTUnwrap(content.bitmapImageRepForCachingDisplay(in: content.bounds))
            content.cacheDisplay(in: content.bounds, to: bitmap)
            let image = NSImage(size: content.bounds.size, flipped: false) { rect in
                NSColor.windowBackgroundColor.setFill()
                NSBezierPath(rect: rect).fill()
                bitmap.draw(in: rect, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
                return true
            }
            var data: Data?
            sheet.effectiveAppearance.performAsCurrentDrawingAppearance { data = image.tiffRepresentation }
            let composite = try XCTUnwrap(NSBitmapImageRep(data: XCTUnwrap(data)))
            let path = URL(fileURLWithPath: directory).appendingPathComponent("\(filename)-\(name).png")
            try XCTUnwrap(composite.representation(using: .png, properties: [:])).write(to: path)
        }
    }
}
