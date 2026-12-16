import AppKit

/// Native search editing and extension menu for the Files sidebar.
@MainActor
final class ViewerFileFooter: NSView, NSSearchFieldDelegate {
    struct Controls: Decodable, Equatable {
        let query: String
        let available: [String]
        let selected: Set<String>
    }

    private let filter = NSButton()
    private let search = NSSearchField()
    private let emit: ([String: Any]) -> Void
    private var controls: Controls?

    init(emit: @escaping ([String: Any]) -> Void) {
        self.emit = emit
        super.init(frame: .zero)

        filter.imagePosition = .imageOnly
        filter.bezelStyle = .accessoryBarAction
        filter.target = self
        filter.action = #selector(showExtensions)
        filter.setAccessibilityLabel("File filters")
        filter.toolTip = "Filter file extensions"
        search.placeholderString = "Filter files…"
        search.setAccessibilityLabel("Filter files by name or path")
        search.sendsSearchStringImmediately = true
        search.delegate = self
        search.target = self
        search.action = #selector(searchChanged)
        addSubview(filter)
        addSubview(search)
    }

    required init?(coder: NSCoder) { nil }

    override func layout() {
        super.layout()
        let center = bounds.midY
        filter.frame = NSRect(x: 10, y: center - 13, width: 28, height: 26)
        search.frame = NSRect(x: 46, y: center - 12, width: max(0, bounds.width - 56), height: 24)
    }

    func apply(_ value: Controls) {
        guard value != controls else { return }
        if value.query != controls?.query && value.query != search.stringValue {
            search.stringValue = value.query
        }
        controls = value
        let allSelected = value.selected.isEmpty
        let symbol = allSelected ? "line.3.horizontal.decrease" : "line.3.horizontal.decrease.circle.fill"
        filter.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
        filter.setAccessibilityValue(allSelected ? "All extensions" : "\(value.selected.count) extensions selected")
    }

    func owns(_ responder: NSResponder?) -> Bool {
        guard let responder else { return false }
        return responder === filter || responder === search || responder === search.currentEditor()
    }

    func focus(backwards: Bool) {
        guard !isHidden else { return }
        window?.makeFirstResponder(backwards ? search : filter)
    }

    func handleTab(from responder: NSResponder?, backwards: Bool) -> Bool {
        guard !isHidden, owns(responder) else { return false }
        if responder === filter && !backwards {
            window?.makeFirstResponder(search)
        } else if responder !== filter && backwards {
            window?.makeFirstResponder(filter)
        } else {
            emit(["kind": backwards ? "focus-back" : "focus-forward"])
        }
        return true
    }

    func controlTextDidChange(_ notification: Notification) { searchChanged() }

    @objc private func searchChanged() {
        emit(["kind": "file-search", "query": search.stringValue])
    }

    @objc private func showExtensions() {
        guard let menu = extensionMenu() else { return }
        menu.popUp(positioning: nil, at: NSPoint(x: filter.frame.minX, y: filter.frame.maxY), in: self)
    }

    private func extensionMenu() -> NSMenu? {
        guard let controls else { return nil }
        let menu = NSMenu(title: "File extensions")
        let header = NSMenuItem(title: "File extensions", action: nil, keyEquivalent: "")
        menu.addItem(header)
        let all = menu.addItem(withTitle: "All extensions", action: #selector(chooseExtension(_:)), keyEquivalent: "")
        all.target = self
        all.state = controls.selected.isEmpty ? .on : .off
        for ext in controls.available {
            let item = menu.addItem(
                withTitle: ext.isEmpty ? "No extension" : ".\(ext)",
                action: #selector(chooseExtension(_:)), keyEquivalent: ""
            )
            item.target = self
            item.representedObject = ext
            item.state = controls.selected.contains(ext) ? .on : .off
        }
        return menu
    }

    @objc private func chooseExtension(_ item: NSMenuItem) {
        var value: [String: Any] = ["kind": "file-extension"]
        value["extension"] = item.representedObject
        emit(value)
    }

#if FRONTEND_RENDER_FIXTURE
    func fixtureType(_ text: String) {
        guard window?.makeFirstResponder(search) == true,
              let editor = search.currentEditor() as? NSTextView else { return }
        editor.insertText(text, replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
    }

    func fixtureExtension(_ ext: String?) {
        guard let menu = extensionMenu(),
              let index = menu.items.firstIndex(where: { $0.action != nil && $0.representedObject as? String == ext }) else { return }
        menu.performActionForItem(at: index)
    }

    func fixtureClear() {
        guard let cell = search.cell as? NSSearchFieldCell, let window, window.isKeyWindow else { return }
        let rect = cell.cancelButtonRect(forBounds: search.bounds)
        let location = search.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil)
        for type in [NSEvent.EventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
            if let event = NSEvent.mouseEvent(
                with: type, location: location, modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, eventNumber: 0, clickCount: 1, pressure: 1
            ) {
                NSApp.postEvent(event, atStart: false)
            }
        }
    }

    var fixtureReport: String {
        let current = window?.firstResponder
        let focused = owns(current) ? (current === filter ? "filter" : "search") : "outside"
        let selected = controls?.selected.sorted().joined(separator: ",") ?? ""
        return "viewer footer query=\(search.stringValue.debugDescription) extensions=\(selected) focus=\(focused)"
    }
#endif
}
