import AppKit
import GitHubCore
import WebKit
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
        XCTAssertEqual(model.lifecycleActions, [.reopen])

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

    func testNativeLifecycleAndBothCommentMenusOpenTheirSheets() async throws {
        try await wait { NSRunningApplication.current.isFinishedLaunching }
        let previousPolicy = NSApp.activationPolicy()
        NSApp.setActivationPolicy(.accessory)
        defer { NSApp.setActivationPolicy(previousPolicy) }
        let transport = PRLifecycleEditingTransport()
        let address = try self.address()
        let viewer = PRViewerWindowController(address: address, service: service(transport), openBrowser: { _ in }, onClose: {})
        defer { viewer.close() }
        viewer.present(url: address.url)
        let window = try XCTUnwrap(viewer.window)
        let model = viewer.model
        window.center()
        window.level = .floating
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        try await wait { window.isKeyWindow && model.loading.isEmpty && window.toolbar?.items.first { $0.itemIdentifier.rawValue == "lifecycle" }?.view != nil }
        let toolbar = try XCTUnwrap(window.toolbar?.items.first { $0.itemIdentifier.rawValue == "lifecycle" }?.view)
        let observer = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main) { notification in
            MainActor.assumeIsolated {
                guard let menu = notification.object as? NSMenu,
                      let index = menu.items.firstIndex(where: { ["Ready for review", "Edit comment"].contains($0.title) }) else { return }
                DispatchQueue.main.async { menu.performActionForItem(at: index); menu.cancelTracking() }
            }
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        // Let the unified toolbar finish laying out its menu after the window becomes key.
        try await Task.sleep(for: .milliseconds(200))
        try click(NSPoint(x: toolbar.bounds.midX, y: toolbar.bounds.midY), in: toolbar)
        try await wait { model.lifecycleConfirmation?.action == .readyForReview && window.attachedSheet != nil }
        try await capture(try XCTUnwrap(window.attachedSheet), name: "ready-for-review")
        model.lifecycleConfirmationPresented = false
        try await wait { window.attachedSheet == nil }

        let root = try XCTUnwrap(window.contentView)
        let web = try XCTUnwrap(descendant(WKWebView.self, in: root))
        try await wait {
            (try? await web.evaluateJavaScript("!!document.querySelector('[data-row-id=top] .comment-actions')")) as? Bool == true
        }
        _ = try await web.evaluateJavaScript("document.querySelector('[data-row-id=top] .comment-actions').click()")
        try await wait { model.commentEditorPresented && window.attachedSheet?.contentView != nil }
        let sheet = try XCTUnwrap(window.attachedSheet)
        let content = try XCTUnwrap(sheet.contentView)
        try await wait { self.descendant(NSTextView.self, in: content) != nil }
        let editor = try XCTUnwrap(descendant(NSTextView.self, in: content))
        sheet.makeFirstResponder(editor)
        editor.insertText("Edited in the native sheet", replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
        try await wait { model.commentEditBody == "Edited in the native sheet" && model.canSaveCommentEdit }
        try await capture(sheet, name: "edit-comment")
        let save = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: .command,
            timestamp: 0, windowNumber: sheet.windowNumber, context: nil,
            characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36))
        // SwiftUI can enable the native shortcut on the render after the draft changes.
        try await wait { sheet.performKeyEquivalent(with: save) }
        try await wait { window.attachedSheet == nil && model.loading.isEmpty }
        XCTAssertEqual(model.activity.first?.body, "Edited in the native sheet")
        let writes = await transport.writes
        XCTAssertEqual(writes, ["updateIssueComment"])

        window.setContentSize(NSSize(width: 860, height: 600))
        model.openDiffThread("thread")
        try await wait { self.descendant(PRDiffChromeView.self, in: root)?.reviewThreads["thread"] != nil }
        let chrome = try XCTUnwrap(descendant(PRDiffChromeView.self, in: root))
        let inline = try XCTUnwrap(chrome.reviewThreads["thread"])
        try await Task.sleep(for: .milliseconds(200))
        // The native card's first comment header ends with a 28-point menu and 12-point padding.
        let y = inline.isFlipped ? 72 : inline.bounds.height - 72
        try click(NSPoint(x: inline.bounds.width - 26, y: y), in: inline)
        try await wait { model.editingCommentID == "inline" && window.attachedSheet != nil }
        XCTAssertEqual(model.commentEditBody, "Inline starter")
        XCTAssertEqual(model.commentEditDraft?.path, "File.swift")
        try await capture(try XCTUnwrap(window.attachedSheet), name: "edit-inline-comment")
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

    private func service(_ transport: PRLifecycleEditingTransport) -> GitHubCorePullRequestDetailService {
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

    private func click(_ point: NSPoint, in view: NSView) throws {
        let window = try XCTUnwrap(view.window)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
            NSApp.postEvent(event, atStart: false)
        }
    }

    private func descendant<View: NSView>(_ type: View.Type, in view: NSView) -> View? {
        view as? View ?? view.subviews.lazy.compactMap { self.descendant(type, in: $0) }.first
    }

    private func capture(_ sheet: NSWindow, name: String) async throws {
        guard let directory = ProcessInfo.processInfo.environment["AGENT_ISSUE16_SCREENSHOTS"] else { return }
        let content = try XCTUnwrap(sheet.contentView)
        for (variant, appearance) in [("light", NSAppearance.Name.aqua), ("dark", .darkAqua)] {
            sheet.appearance = NSAppearance(named: appearance)
            try await Task.sleep(for: .milliseconds(200))
            content.layoutSubtreeIfNeeded()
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
            let path = URL(fileURLWithPath: directory).appendingPathComponent("\(name)-\(variant).png")
            try XCTUnwrap(composite.representation(using: .png, properties: [:])).write(to: path)
        }
    }
}
