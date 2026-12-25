import AppKit

@MainActor
private final class NotificationSearchItem: NSSearchToolbarItem {
    private(set) lazy var binding = DesignTextBinding(
        search: true, hostedField: searchField, label: label, placeholder: label, value: initialQuery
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
    private var liveSearchItem: NotificationSearchItem? {
        toolbar.items.compactMap { $0 as? NotificationSearchItem }.first
    }

    override init() {
        super.init()
        toolbar.delegate = self
        toolbar.allowsUserCustomization = false
        toolbar.displayMode = .iconOnly
    }

    func show(in window: NSWindow, query: String) {
        guard self.window !== window else { return }
        hide()
        currentQuery = query
        acceptingEdits = true
        self.window = window
        previous = window.toolbar
        previousStyle = window.toolbarStyle
        let frame = window.frame
        window.toolbarStyle = .unified
        window.toolbar = toolbar
        window.setFrame(frame, display: true)
        liveSearchItem?.binding.setValue(query)
    }

    func invalidateEdits() {
        acceptingEdits = false
        paneRevision &+= 1
    }

    func hide() {
        invalidateEdits()
        if let window, window.toolbar === toolbar {
            if liveSearchItem?.binding.owns(window.firstResponder) == true {
                window.makeFirstResponder(window.contentView)
            }
            let frame = window.frame
            window.toolbar = previous
            window.toolbarStyle = previousStyle
            window.setFrame(frame, display: true)
        }
        window = nil
        previous = nil
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.flexibleSpace, Self.refreshID, Self.searchID]
    }

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        toolbarAllowedItemIdentifiers(toolbar)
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
            item.action = #selector(refreshRepositories)
            return item
        default:
            return nil
        }
    }

    private func queueEdit(_ query: String, from item: NotificationSearchItem) {
        guard acceptsEdits(from: item), let receiver = FrontendNotifications.current else { return }
        currentQuery = query
        let revision = paneRevision
        DispatchQueue.main.async { [weak self, weak item, weak receiver] in
            guard let self, let item, let receiver, self.paneRevision == revision,
                  self.acceptsEdits(from: item), FrontendNotifications.current === receiver else { return }
            receiver.send(3, query)
        }
    }

    private func acceptsEdits(from item: NotificationSearchItem) -> Bool {
        acceptingEdits && window?.toolbar === toolbar && liveSearchItem === item
    }

    @objc private func refreshRepositories() {
        Task { FrontendNotifications.current?.send(4, "") }
    }
}

@_cdecl("gh_macos_notifications_toolbar")
@MainActor
func ghMacOSNotificationsToolbar(_ view: UnsafeMutableRawPointer, _ query: UnsafePointer<CChar>?) {
    let view = Unmanaged<NSView>.fromOpaque(view).takeUnretainedValue()
    let search = query.map { String(cString: $0) }
    if search == nil { NotificationSearchToolbar.shared.invalidateEdits() }
    // AppKit resizes the content view when the toolbar changes. Allow GPUI to receive
    // that resize after its current window update has finished.
    DispatchQueue.main.async { [weak view] in
        if let search, let window = view?.window {
            NotificationSearchToolbar.shared.show(in: window, query: search)
        } else {
            NotificationSearchToolbar.shared.hide()
        }
    }
}

@MainActor
private final class NotificationRepositoryMenu: NSObject {
    let repository: String

    init(repository: String) {
        self.repository = repository
    }

    func show() {
        let menu = NSMenu()
        let remove = NSMenuItem(title: "Remove", action: #selector(removeRepository), keyEquivalent: "")
        remove.target = self
        menu.addItem(remove)
        menu.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil)
    }

    @objc private func removeRepository() {
        Task { FrontendNotifications.current?.send(5, repository) }
    }
}

@_cdecl("gh_macos_notifications_repository_menu")
func ghMacOSNotificationsRepositoryMenu(_ repository: UnsafePointer<CChar>) {
    let name = String(cString: repository)
    Task { @MainActor in
        let menu = NotificationRepositoryMenu(repository: name)
        withExtendedLifetime(menu) { menu.show() }
    }
}
