import AppKit

@MainActor
private final class NotificationSearchItem: NSSearchToolbarItem {
    private(set) lazy var binding = DesignTextBinding(
        search: true, hostedField: searchField, label: label, placeholder: "Search or enter owner/name", value: initialQuery
    ) { [weak self] query in
        self?.edited?(query)
    }
    var initialQuery = ""
    var edited: ((String) -> Void)?
}

/// The notification pane supplies the search and refresh actions. AppKit supplies search focus and toolbar placement.
@MainActor
private final class NotificationSearchToolbar: NSObject, NSToolbarDelegate {
    private static let searchID = NSToolbarItem.Identifier("NotificationRepositorySearch")
    private static let refreshID = NSToolbarItem.Identifier("NotificationRepositoryRefresh")
    static let shared = NotificationSearchToolbar()

    private weak var window: NSWindow?
    private var previous: NSToolbar?
    private var previousStyle: NSWindow.ToolbarStyle = .automatic
    private let toolbar = NSToolbar(identifier: "NotificationSettings")
    private var currentQuery = ""
    private var paneRevision: UInt64 = 0
    private var acceptingEdits = false
    private var visibilityObservation: NSKeyValueObservation?
    private var liveRefreshItem: NSToolbarItem? {
        toolbar.items.first { $0.itemIdentifier == Self.refreshID }
    }
    private weak var requestedWindow: NSWindow?
    private var requestRevision: UInt64 = 0
    private var liveSearchItem: NotificationSearchItem? {
        toolbar.items.compactMap { $0 as? NotificationSearchItem }.first
    }

    override init() {
        super.init()
        toolbar.delegate = self
        toolbar.allowsUserCustomization = false
        toolbar.displayMode = .iconOnly
        NotificationCenter.default.addObserver(
            self, selector: #selector(windowWillClose(_:)), name: NSWindow.willCloseNotification,
            object: nil
        )
        NotificationCenter.default.addObserver(
            self, selector: #selector(windowVisibilityChanged(_:)), name: NSWindow.didMiniaturizeNotification,
            object: nil
        )
    }

    private func isVisible(_ window: NSWindow) -> Bool {
        window.isVisible && !window.isMiniaturized
    }

    private func update(in window: NSWindow, host: NSView, query: String?) {
        if self.window !== window || window.toolbar !== toolbar {
            hide()
            self.window = window
            visibilityObservation = window.observe(\.isVisible, options: [.new]) { [weak self] observed, _ in
                MainActor.assumeIsolated {
                    if let self, self.window === observed, !self.isVisible(observed) {
                        self.paneRevision &+= 1
                    }
                }
            }
            previous = window.toolbar
            previousStyle = window.toolbarStyle
            let frame = window.frame
            window.toolbarStyle = .unified
            window.toolbar = toolbar
            window.setFrame(frame, display: true)
        }

        guard let query else {
            if liveSearchItem?.binding.owns(window.firstResponder) == true {
                window.makeFirstResponder(host)
            }
            for index in toolbar.items.indices.reversed()
            where toolbar.items[index].itemIdentifier != .flexibleSpace {
                toolbar.removeItem(at: index)
            }
            return
        }
        currentQuery = query
        if liveSearchItem == nil {
            toolbar.insertItem(withItemIdentifier: Self.refreshID, at: toolbar.items.count)
            toolbar.insertItem(withItemIdentifier: Self.searchID, at: toolbar.items.count)
        }
        liveSearchItem?.binding.setValue(query)
        acceptingEdits = true
    }

    func request(for view: NSView, query: String?) {
        guard let window = view.window else { return }
        if self.window !== window || query != currentQuery { invalidateEdits() }
        requestedWindow = window
        requestRevision &+= 1
        let revision = requestRevision
        let receiver = FrontendNotifications.current
        // Toolbar installation can resize the host. Finish the GPUI update first.
        DispatchQueue.main.async { [weak self, weak view, weak window, weak receiver] in
            guard let self, self.requestRevision == revision else { return }
            self.requestedWindow = nil
            guard let window, let view, view.window === window,
                  FrontendNotifications.current === receiver else { return }
            self.update(in: window, host: view, query: query)
        }
    }

    private func invalidateEdits() {
        acceptingEdits = false
        paneRevision &+= 1
    }

    func hide() {
        invalidateEdits()
        visibilityObservation = nil
        if let window, window.toolbar === toolbar {
            if liveSearchItem?.binding.owns(window.firstResponder) == true {
                window.makeFirstResponder(window.contentView)
            }
            let frame = window.frame
            window.toolbar = previous
            window.toolbarStyle = previousStyle
            window.setFrame(frame, display: true)
        }
        for index in toolbar.items.indices.reversed()
        where toolbar.items[index].itemIdentifier != .flexibleSpace {
            toolbar.removeItem(at: index)
        }
        window = nil
        previous = nil
    }

    @objc private func windowVisibilityChanged(_ notification: Notification) {
        if let changed = notification.object as? NSWindow, changed === window, !isVisible(changed) {
            paneRevision &+= 1
        }
    }

    func focusSearch(in window: NSWindow) {
        guard self.window === window, let item = liveSearchItem, acceptsEdits(from: item) else { return }
        item.beginSearchInteraction()
    }

    @objc private func windowWillClose(_ notification: Notification) {
        guard let closed = notification.object as? NSWindow else { return }
        if closed === requestedWindow {
            requestRevision &+= 1
            requestedWindow = nil
        }
        if closed === window { hide() }
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.flexibleSpace, Self.refreshID, Self.searchID]
    }

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.flexibleSpace]
    }

    func toolbar(
        _ toolbar: NSToolbar, itemForItemIdentifier identifier: NSToolbarItem.Identifier,
        willBeInsertedIntoToolbar flag: Bool
    ) -> NSToolbarItem? {
        switch identifier {
        case Self.searchID:
            let item = NotificationSearchItem(itemIdentifier: identifier)
            item.label = "Search repositories"
            item.initialQuery = currentQuery
            item.edited = { [weak self, weak item] query in
                guard let self, let item else { return }
                self.queueEdit(query, from: item)
            }
            _ = item.binding
            return item
        case Self.refreshID:
            let item = NSToolbarItem(itemIdentifier: identifier)
            item.label = "Refresh repositories"
            item.toolTip = item.label
            item.image = NSImage(systemSymbolName: "arrow.clockwise", accessibilityDescription: item.label)
            item.target = self
            item.action = #selector(refreshRepositories(_:))
            return item
        default:
            return nil
        }
    }

    private func queueEdit(_ query: String, from item: NotificationSearchItem) {
        guard let window, acceptsEdits(from: item), let receiver = FrontendNotifications.current else { return }
        currentQuery = query
        let revision = paneRevision
        DispatchQueue.main.async { [weak self, weak item, weak window, weak receiver] in
            guard let self, let item, let window, let receiver,
                  self.window === window, self.paneRevision == revision,
                  self.acceptsEdits(from: item), FrontendNotifications.current === receiver else { return }
            receiver.send(3, query)
        }
    }

    private func acceptsEdits(from item: NotificationSearchItem) -> Bool {
        guard let window else { return false }
        return acceptingEdits && isVisible(window) && window.toolbar === toolbar && liveSearchItem === item
    }

    @objc private func refreshRepositories(_ item: NSToolbarItem) {
        guard let window, acceptsRefresh(from: item, in: window),
              let receiver = FrontendNotifications.current else { return }
        let revision = paneRevision
        DispatchQueue.main.async { [weak self, weak item, weak window, weak receiver] in
            guard let self, let item, let window, let receiver,
                  self.paneRevision == revision, self.acceptsRefresh(from: item, in: window),
                  FrontendNotifications.current === receiver else { return }
            receiver.send(4, "")
        }
    }

    func queueRepositoryMenu(_ repository: String) {
        guard let window, isVisible(window), acceptingEdits, window.toolbar === toolbar,
              let receiver = FrontendNotifications.current else { return }
        let revision = paneRevision
        let valid = { [weak self, weak window, weak receiver] in
            guard let self, let window, let receiver else { return false }
            return self.window === window && self.isVisible(window) && self.acceptingEdits
                && window.toolbar === self.toolbar && self.paneRevision == revision
                && FrontendNotifications.current === receiver
        }
        DispatchQueue.main.async { [weak receiver] in
            guard valid() else { return }
            let menu = NotificationRepositoryMenu {
                DispatchQueue.main.async { [weak receiver] in
                    guard valid() else { return }
                    receiver?.send(5, repository)
                }
            }
            withExtendedLifetime(menu) { menu.show() }
        }
    }

    private func acceptsRefresh(from item: NSToolbarItem, in window: NSWindow) -> Bool {
        acceptingEdits && self.window === window && isVisible(window)
            && window.toolbar === toolbar && liveRefreshItem === item
    }

}

@_cdecl("gh_macos_notifications_toolbar")
@MainActor
func ghMacOSNotificationsToolbar(_ view: UnsafeMutableRawPointer, _ query: UnsafePointer<CChar>?) {
    let view = Unmanaged<NSView>.fromOpaque(view).takeUnretainedValue()
    NotificationSearchToolbar.shared.request(for: view, query: query.map { String(cString: $0) })
}

@_cdecl("gh_macos_notifications_focus_search")
@MainActor
func ghMacOSNotificationsFocusSearch(_ view: UnsafeMutableRawPointer) {
    let view = Unmanaged<NSView>.fromOpaque(view).takeUnretainedValue()
    if let window = view.window { NotificationSearchToolbar.shared.focusSearch(in: window) }
}

@MainActor
private final class NotificationRepositoryMenu: NSObject {
    let completion: () -> Void

    init(completion: @escaping () -> Void) {
        self.completion = completion
    }

    func show() {
        let menu = NSMenu()
        let remove = NSMenuItem(title: "Remove", action: #selector(removeRepository), keyEquivalent: "")
        remove.target = self
        menu.addItem(remove)
        menu.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil)
    }

    @objc private func removeRepository() {
        completion()
    }
}

@_cdecl("gh_macos_notifications_repository_menu")
@MainActor
func ghMacOSNotificationsRepositoryMenu(_ repository: UnsafePointer<CChar>) {
    NotificationSearchToolbar.shared.queueRepositoryMenu(String(cString: repository))
}
