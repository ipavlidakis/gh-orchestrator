#if RUST_BACKEND_BRIDGE_TESTS
import AppKit
import CryptoKit
import Foundation
import GitHubCore
import SwiftUI
import Testing
import WebKit
@testable import GHOrchestrator

@MainActor
struct BundledRustViewerSelectedLineFixtureTests {
    private typealias Connection = BundledRustViewerFilesFixtureTests.Connection
    private let path = "File2100.swift"

    @Test(.timeLimit(.minutes(1)))
    func signedFilesRenderAndSelectLateOldAndNewCoordinatesWithoutMoreReads() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        let connection = try await Connection.connect(identity)
        let pid = connection.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        let account = UUID()
        try await connection.install(account, endpoint: endpoint)
        let subscriber = try await connection.configureAndSubscribe(refresh: false)
        let reference = try await connection.reference(subscriber)
        try await connection.bind(reference, subscription: subscriber.id)
        let auditBefore = try await connection.audit(account)
        let listing = try await trace(endpoint, at: "dashboard/trace")
        let earlier = try await trace(endpoint)
        let address = try #require(reference.address.viewerAddress)

        let requests = SerialFilesRequests(client: connection.client, peer: connection.peer, generation: reference.generation)
        let service = BackendXPCViewerAdapter(address: address, requests: requests, actions: nil)
        let model = PRDiffModel(address: address, service: service)
        let reviewModel = PRViewerModel(address: address, service: PRViewerFixtureService(diffReviewThreads: true, diffThreadPath: path))
        reviewModel.reloadThreads()
        try await wait("the existing fixture review thread") { reviewModel.threads.contains { $0.id == "thread-2" } }
        let thread = try #require(reviewModel.threads.first { $0.id == "thread-2" })
        #expect(thread.path == path && thread.line == 5_500 && thread.diffSide == "LEFT")

        try await wait("the hosted app to finish launching") { NSRunningApplication.current.isFinishedLaunching }
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1180, height: 820),
            styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false
        )
        window.isReleasedWhenClosed = false
        let host = NSHostingView(rootView: PRDiffView(
            model: model, columnVisibility: .constant(.all), openBrowser: { _ in
                Issue.record("Selected line navigation left the viewer")
            }, reviewModel: reviewModel
        ))
        window.contentView = host
        defer {
            window.close()
            model.cancel()
            reviewModel.cancel()
        }

        try await control("selected-line", endpoint: endpoint)
        try await control("hold", endpoint: endpoint)
        model.style = "split"
        model.openThread(thread)
        window.center()
        window.level = .floating
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)

        try await control("arrived", endpoint: endpoint)
        #expect(model.selectedPath == path && model.focusedThreadID == thread.id)
        #expect(model.selectedPatch == nil && diffWeb(in: host) == nil)
        try await control("release", endpoint: endpoint)
        try await wait("the complete 2,100-file catalog and page 21") {
            !model.loading && model.files.count == 2_100 && model.patches.count == 2_100 && model.selectedPatch?.patch != nil
        }
        let fetched = try await trace(endpoint)
        verifyTraffic(Array(fetched.dropFirst(earlier.count)))
        let revision = try #require(model.snapshotRevision)
        #expect(model.total == 2_100 && model.nextPatchPage == nil && model.errors.isEmpty)
        #expect(model.selectedFile?.path == path && model.selectedPatch?.filename == path)

        try await wait("the Files renderer to mount") { diffWeb(in: host) != nil }
        let web = try #require(diffWeb(in: host))
        let old = try #require(PRDiffLineSelection(path: path, start: 5_500, end: 5_500, startSide: .left, endSide: .left))
        let replacement = try #require(PRDiffLineSelection(path: path, start: 5_500, end: 5_500, startSide: .right, endSide: .right))
        let insertion = try #require(PRDiffLineSelection(path: path, start: 5_501, end: 5_501, startSide: .right, endSide: .right))

        try await select(old, text: "old line 5500 of the selected fixture file", in: web, model: model)
        model.composeComment()
        try await wait("the old-side composer") { window.attachedSheet != nil }
        model.commentDraft = "Keep the old-side draft."
        #expect(model.commentSelection == old && model.commentRevision == revision)
        model.composerPresented = false
        try await wait("the old-side composer to close") { window.attachedSheet == nil }

        // Pierre treats a second click on the same line number as deselection.
        // Check the replacement's screen position and select the new insertion.
        try await select(replacement, text: "new line 5500 of the selected fixture file", in: web, model: model, click: false)
        try await select(insertion, text: "inserted line 5501 of the selected fixture file", in: web, model: model)
        model.composeComment()
        try await wait("the new-side composer") { window.attachedSheet != nil }
        #expect(model.commentDraft.isEmpty && model.commentSelection == insertion && model.commentRevision == revision)
        model.commentDraft = "Keep the new-side draft."
        model.composerPresented = false
        try await wait("the new-side composer to close") { window.attachedSheet == nil }

        try await select(old, text: "old line 5500 of the selected fixture file", in: web, model: model)
        model.composeComment()
        #expect(model.commentDraft == "Keep the old-side draft." && model.commentSelection == old)
        model.composerPresented = false
        try await wait("the reopened composer to close") { window.attachedSheet == nil }
        try await select(insertion, text: "inserted line 5501 of the selected fixture file", in: web, model: model)
        model.composeComment()
        #expect(model.commentDraft == "Keep the new-side draft." && model.commentSelection == insertion)
        model.composerPresented = false

        #expect(model.visiblePath == path && model.selection == insertion && model.snapshotRevision == revision)
        #expect(try await trace(endpoint) == fetched)
        #expect(try await trace(endpoint, at: "dashboard/trace") == listing)
        #expect(await requests.writesAttempted == 0)
        let audit = try await connection.audit(account)
        #expect(audit.attempts == auditBefore.attempts + 63 && audit.entered == audit.terminal && audit.swiftEntries == 0)
        print("RUST_VIEWER_SELECTED_LINE appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) old=5500 new=5500,5501 audit=\(audit)")
        _ = try await connection.client.send(.retireAccount(account), on: connection.peer)
        await connection.client.shutdown()
    }

    private actor SerialFilesRequests: XPCBackendRequesting {
        let client: BackendXPCClient
        let peer: BackendXPCPeer
        let generation: BackendXPCGeneration
        private var tail: Task<Void, Never>?
        private(set) var writesAttempted = 0

        init(client: BackendXPCClient, peer: BackendXPCPeer, generation: BackendXPCGeneration) {
            self.client = client
            self.peer = peer
            self.generation = generation
        }

        func read(_ operation: BackendXPCRead) async throws -> BackendXPCReadResult {
            try Task.checkCancellation()
            let previous = tail
            let read = Task { [client, peer, generation] in
                await previous?.value
                try Task.checkCancellation()
                let result = try await client.send(.read(operation, generation: generation), on: peer)
                guard case .read(let value, let received) = result, received == generation
                else { throw BackendXPCFailure.invalidMessage }
                return value
            }
            // The signed Files fixture admits one read at a time. The app can
            // queue both model tasks, and the original XPC request owns cancellation.
            tail = Task { _ = await read.result }
            return try await withTaskCancellationHandler { try await read.value } onCancel: { read.cancel() }
        }

        func write(_ operation: BackendXPCWrite, id: UUID) async throws -> BackendXPCWriteResult {
            writesAttempted += 1
            throw BackendXPCFailure.unavailable
        }
    }

    private func select(
        _ selection: PRDiffLineSelection, text: String, in web: WKWebView, model: PRDiffModel, click: Bool = true
    ) async throws {
        let arguments: [String: Any] = [
            "path": selection.path, "number": selection.start, "text": text, "click": click,
            "type": selection.startSide == .left ? "change-deletion" : "change-addition"
        ]
        try await wait("the visible \(selection.startSide.rawValue) \(selection.start) marker") {
            guard web.window?.isVisible == true, !web.isHiddenOrHasHiddenAncestor, !web.visibleRect.isEmpty else { return false }
            return (try? await web.callAsyncJavaScript(
                Self.visibleSelection, arguments: arguments, in: nil, contentWorld: .page
            )) as? Bool == true
        }
        if click {
            try await wait("the renderer's typed \(selection.startSide.rawValue) \(selection.start) selection") {
                model.selection == selection
            }
        }
    }

    // Same selected-file, viewport clip, and occlusion checks as
    // BackendFirstPatchProbe. Select the numbered cell only after its text
    // really appears in the viewport.
    private static let visibleSelection = """
    const root = document.getElementById('diffs');
    const container = Array.from(root.querySelectorAll('diffs-container')).find(element =>
        element.querySelector('[data-native-header]')?.dataset.nativeHeader === path);
    const shadow = container?.shadowRoot;
    const line = shadow?.querySelector(`[data-line="${number}"][data-line-type="${type}"]`);
    const gutter = shadow?.querySelector(`[data-column-number="${number}"][data-line-type="${type}"]`);
    if (!line || !gutter || line.textContent.trim() !== text) return false;
    const code = document.createRange();
    code.selectNodeContents(line);
    const rect = code.getBoundingClientRect();
    const bounds = root.getBoundingClientRect();
    const left = Math.max(0, bounds.left, rect.left);
    const right = Math.min(innerWidth, bounds.right, rect.right);
    const top = Math.max(0, bounds.top, rect.top);
    const bottom = Math.min(innerHeight, bounds.bottom, rect.bottom);
    if (right <= left || bottom <= top || !line.checkVisibility({
        checkOpacity: true, checkVisibilityCSS: true
    })) return false;
    if (document.elementFromPoint((left + right) / 2, (top + bottom) / 2) !== container) return false;
    if (!click) return true;
    const cell = gutter.getBoundingClientRect();
    const point = {
        bubbles: true, composed: true, pointerId: 1, pointerType: 'mouse',
        clientX: cell.x + cell.width / 2, clientY: cell.y + cell.height / 2
    };
    gutter.dispatchEvent(new PointerEvent('pointerdown', { ...point, buttons: 1 }));
    gutter.dispatchEvent(new PointerEvent('pointerup', point));
    return true;
    """

    private struct Call: Decodable, Equatable {
        let operation: String?
        let method: String
        let target: String
        let status: Int
        let bytes: Int
        let requestSHA256: String
        let responseSHA256: String
    }

    private func verifyTraffic(_ calls: [Call]) {
        let catalogs = calls.filter { $0.operation == "catalog" }
        let patches = calls.filter { $0.operation == "patch" }
        let revisions = calls.filter { $0.operation == "revision" }
        #expect(calls.count == 63 && catalogs.count == 21 && patches.count == 21 && revisions.count == 21)
        #expect(calls.allSatisfy { $0.status == 200 })
        #expect((catalogs + revisions).allSatisfy { $0.method == "POST" && $0.target == "/graphql" })
        #expect(patches.allSatisfy { $0.method == "GET" })
        #expect(patches.map(\.target) == (1...21).map { "/repos/fixture/project/pulls/1/files?per_page=100&page=\($0)" })
        #expect(calls.filter { $0.operation != "catalog" }.compactMap(\.operation) ==
                (1...21).flatMap { _ in ["patch", "revision"] })
        #expect(revisions.allSatisfy { $0.requestSHA256 == "276901d5fa3751ec9c05d547731137a508b340ca9100d309b53fcd6610aa6e35" })
        #expect(digest(catalogs.map(\.requestSHA256)) == "97f0e39084d4c590d24f86dd0994c3f45128c2ec7850bbc7a96f6f55a9d62d9a")
        #expect(digest(patches.map(\.responseSHA256)) == "d122686f6a2ae8840d9ef30f4ce6d826f91b0bbeed938bac7a9ea233ead3e7ad")
        #expect(patches.last?.bytes == 229_268)
    }

    private func digest(_ digests: [String]) -> String {
        SHA256.hash(data: Data(digests.joined().utf8)).map { String(format: "%02x", $0) }.joined()
    }

    private func trace(_ endpoint: URL, at path: String = "viewer/trace") async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: path))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
    }

    private func control(_ action: String, endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "viewer/\(action)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    private func wait(_ description: String, _ condition: () async -> Bool) async throws {
        let clock = ContinuousClock()
        let deadline = clock.now + .seconds(10)
        while clock.now < deadline {
            if await condition() { return }
            try await Task.sleep(for: .milliseconds(20))
        }
        Issue.record("Timed out waiting for \(description)")
        throw CancellationError()
    }

    private func diffWeb(in view: NSView) -> WKWebView? {
        if let web = view as? WKWebView, web.accessibilityLabel() == "Pull request file diffs" { return web }
        return view.subviews.lazy.compactMap { diffWeb(in: $0) }.first
    }
}
#endif
