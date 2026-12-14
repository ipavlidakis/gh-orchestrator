import AppKit
import GHOrchestratorCore
import SwiftUI
import XCTest
@testable import GHOrchestrator

@MainActor
final class ObservedRepositoryRemovalTests: XCTestCase {
    @MainActor
    private final class ContextMenuSelection {
        var removeItem: NSMenuItem?
    }

    func testNotificationsRemovesContextRowAndFocusedRowsWhileSearchEditsNormally() async throws {
        let alpha = ObservedRepository(owner: "orbit", name: "alpha")
        let beta = ObservedRepository(owner: "orbit", name: "beta")
        let gamma = ObservedRepository(owner: "orbit", name: "gamma")
        let catalogOnly = ObservedRepository(owner: "orbit", name: "catalog-only")
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let settingsURL = directory.appendingPathComponent("settings.json")
        let store = SettingsStore(storageURL: settingsURL)
        store.settings = AppSettings(observedRepositories: [alpha, beta, gamma])
        let model = SettingsModel(
            store: store,
            authenticationState: .authenticated(username: "fixture"),
            notificationAuthorizationStatus: .authorized,
            repositoryListService: RemovalRepositoryCatalog(repositories: [alpha, beta, gamma, catalogOnly])
        )

        try await waitFor("test host launch") { NSRunningApplication.current.isFinishedLaunching }
        let previousPolicy = NSApp.activationPolicy()
        NSApp.setActivationPolicy(.accessory)
        defer { NSApp.setActivationPolicy(previousPolicy) }
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 820, height: 840),
                              styleMask: [.titled, .closable], backing: .buffered, defer: false)
        let host = NSHostingView(rootView: NavigationSplitView {
            List { Label("Notifications", systemImage: "bell") }
                .navigationSplitViewColumnWidth(196)
        } detail: {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) { NotificationSettingsPane(model: model) }
                    .padding(28)
            }
        })
        window.contentView = host
        window.isReleasedWhenClosed = false
        window.center()
        window.level = .floating
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        defer { window.close() }

        func repositoryTable(rows: Int) -> NSTableView? {
            descendants(of: NSTableView.self, in: host).first { $0.numberOfRows == rows }
        }

        try await waitFor("three configured rows") {
            window.isKeyWindow && repositoryTable(rows: 3) != nil && model.repositoryListState == .loaded
        }
        let table = try XCTUnwrap(repositoryTable(rows: 3))
        try click(row: 0, in: table)
        try await waitFor("initial row selection and keyboard focus") {
            table.selectedRow == 0 && window.firstResponder === table
        }
        try await chooseRemove(row: 1, in: table, window: window)
        try await confirmRemoval(of: beta, in: window)
        try await waitFor("alternate row removal") { repositoryTable(rows: 2) != nil }
        XCTAssertEqual(model.observedRepositories, [alpha, gamma])

        let toolbar = try XCTUnwrap(window.toolbar)
        let search = try XCTUnwrap(toolbar.items.compactMap { ($0 as? NSSearchToolbarItem)?.searchField }.first
            ?? descendants(of: NSSearchField.self, in: try XCTUnwrap(host.superview)).first,
            "Toolbar items: \(toolbar.items.map { ($0.itemIdentifier.rawValue, String(describing: type(of: $0))) })")
        XCTAssertTrue(window.makeFirstResponder(search))
        let editor = try XCTUnwrap(search.currentEditor() as? NSTextView)
        editor.insertText("orbitz", replacementRange: NSRange(location: 0, length: 0))
        try await waitFor("search with no results") { repositoryTable(rows: 2) == nil }
        try pressBackspace(in: window)
        try await waitFor("search editing exposed saved and catalogue rows") {
            editor.string == "orbit" && repositoryTable(rows: 4) != nil
        }
        XCTAssertNil(window.attachedSheet)
        XCTAssertEqual(model.observedRepositories, [alpha, gamma])

        let searchResults = try XCTUnwrap(repositoryTable(rows: 4))
        try click(row: 3, in: searchResults)
        try await waitFor("configured gamma selection cleared the query and focused the list") {
            guard let configuredTable = repositoryTable(rows: 2) else { return false }
            return window.isKeyWindow && configuredTable.selectedRow == 1 && window.firstResponder === configuredTable
        }
        // The toolbar search and list selection finish updating on different render passes.
        try await Task.sleep(for: .milliseconds(200))
        try pressBackspace(in: window)
        try await confirmRemoval(of: gamma, in: window)
        XCTAssertEqual(model.observedRepositories, [alpha])

        try await waitFor("final configured row") { repositoryTable(rows: 1) != nil }
        let lastTable = try XCTUnwrap(repositoryTable(rows: 1))
        try click(row: 0, in: lastTable)
        try await waitFor("final row selection") { lastTable.selectedRow == 0 && window.firstResponder === lastTable }
        try pressBackspace(in: window)
        try await confirmRemoval(of: alpha, in: window)
        XCTAssertTrue(model.observedRepositories.isEmpty)
        XCTAssertTrue(SettingsStore(storageURL: settingsURL).settings.observedRepositories.isEmpty)
    }

    private func descendants<View: NSView>(of type: View.Type, in view: NSView) -> [View] {
        [view as? View].compactMap { $0 } + view.subviews.flatMap { descendants(of: type, in: $0) }
    }

    private func click(row: Int, in table: NSTableView, right: Bool = false) throws {
        let rect = table.rect(ofRow: row)
        let point = table.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil)
        let window = try XCTUnwrap(table.window)
        let events: [NSEvent.EventType] = right ? [.rightMouseDown, .rightMouseUp] : [.leftMouseDown, .leftMouseUp]
        for type in events {
            let event = try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1
            ))
            NSApp.postEvent(event, atStart: false)
        }
    }

    private func chooseRemove(row: Int, in table: NSTableView, window: NSWindow) async throws {
        let selection = ContextMenuSelection()
        let observer = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification,
                                                              object: nil, queue: .main) { notification in
            MainActor.assumeIsolated {
                guard let menu = notification.object as? NSMenu else { return }
                print("Repository context menu items: \(menu.items.map(\.title))")
                selection.removeItem = menu.items.first { $0.title == "Remove" }
                DispatchQueue.main.async { menu.cancelTracking() }
            }
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        try click(row: row, in: table, right: true)
        try await waitFor("native Remove item") { selection.removeItem != nil }
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        try await waitFor("fixture window to regain focus") { window.isKeyWindow }
        let item = try XCTUnwrap(selection.removeItem)
        let action = try XCTUnwrap(item.action)
        // A user-selectable menu action runs after the context menu has closed.
        XCTAssertTrue(NSApp.sendAction(action, to: item.target, from: item))
        try await waitFor("repository context menu confirmation") { window.attachedSheet != nil }
    }

    private func pressBackspace(in window: NSWindow) throws {
        let event = try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, characters: "\u{7f}",
            charactersIgnoringModifiers: "\u{7f}", isARepeat: false, keyCode: 51
        ))
        window.sendEvent(event)
    }

    private func confirmRemoval(of repository: ObservedRepository, in window: NSWindow) async throws {
        try await waitFor("confirmation for \(repository.fullName)") { window.attachedSheet?.contentView != nil }
        let content = try XCTUnwrap(window.attachedSheet?.contentView)
        let labels = descendants(of: NSTextField.self, in: content).map(\.stringValue)
        XCTAssertTrue(labels.contains { $0.contains(repository.fullName) }, "Confirmation should name the targeted repository: \(labels)")
        if let bitmap = content.bitmapImageRepForCachingDisplay(in: content.bounds) {
            content.cacheDisplay(in: content.bounds, to: bitmap)
            if let png = bitmap.representation(using: .png, properties: [:]) {
                let attachment = XCTAttachment(data: png, uniformTypeIdentifier: "public.png")
                attachment.name = "Confirmation for \(repository.name)"
                attachment.lifetime = .keepAlways
                add(attachment)
            }
        }
        let buttons = descendants(of: NSButton.self, in: content)
        XCTAssertTrue(buttons.contains { $0.title == "Cancel" })
        let button = try XCTUnwrap(buttons.first { $0.title == "Forget settings" })
        button.performClick(nil)
        try await waitFor("dismissed confirmation") { window.attachedSheet == nil && window.isKeyWindow }
    }

    private func waitFor(_ description: String, _ condition: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while !condition() {
            guard ContinuousClock.now < deadline else {
                XCTFail("Timed out waiting for \(description)")
                throw URLError(.timedOut)
            }
            try await Task.sleep(for: .milliseconds(10))
        }
    }
}

private struct RemovalRepositoryCatalog: RepositoryListing {
    let repositories: [ObservedRepository]

    func listRepositories() async throws -> [ObservedRepository] { repositories }
}
