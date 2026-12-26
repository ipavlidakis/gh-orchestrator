import AppKit

/// Native search editing and extension menu for the Files sidebar.
@MainActor
final class ViewerFileFooter: NSView, NSMenuDelegate {
    struct Controls: Decodable, Equatable {
        let query: String
        let available: [String]
        let selected: Set<String>
    }

    private let filter = ViewerActionButton()
    private var searchGlass: NSView?
    private var search: NSTextField { searchBinding.field }
    private lazy var searchBinding = DesignTextBinding(
        search: true, label: "Filter files by name or path", placeholder: "Filter files…", value: "",
        immediateSearch: true
    ) { [weak self] value in
        self?.emit(["kind": "file-search", "query": value])
    }
    private let emit: ([String: Any]) -> Void
    private var controls: Controls?
#if FRONTEND_RENDER_FIXTURE
    var closeFixtureMenu = false
    private weak var fixtureTrackedMenu: NSMenu?
#endif

    init(emit: @escaping ([String: Any]) -> Void) {
        self.emit = emit
        super.init(frame: .zero)

        filter.imagePosition = .imageOnly
        filter.controlSize = .small
        filter.contentTintColor = .labelColor
        filter.target = self
        filter.action = #selector(showExtensions)
        filter.setAccessibilityLabel("File filters")
        filter.toolTip = "Filter file extensions"
        addSubview(filter)
        addSubview(search)
        updateMaterial()
        NSWorkspace.shared.notificationCenter.addObserver(
            self, selector: #selector(displayOptionsChanged(_:)),
            name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil
        )
    }

    required init?(coder: NSCoder) { nil }

    override func layout() {
        super.layout()
        let center = bounds.midY
        let diameter = ViewerActionButton.actionDiameter
        filter.layoutAction(in: NSRect(x: 10, y: center - diameter / 2, width: diameter, height: diameter))
        let searchSurface = NSRect(x: 46, y: center - 14, width: max(0, bounds.width - 56), height: 28)
        searchGlass?.frame = searchSurface
        search.frame = searchSurface.insetBy(dx: searchGlass == nil ? 0 : 5, dy: 2)
    }

    @objc private func displayOptionsChanged(_ notification: Notification) {
        updateMaterial()
    }

    private func updateMaterial() {
        filter.updateActionSurface()
#if compiler(>=6.2)
        var solid = NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
#if FRONTEND_RENDER_FIXTURE
        solid = solid || ProcessInfo.processInfo.environment["GHO_FRONTEND_FIXTURE_SOLID"] == "1"
#endif
        if #available(macOS 26.0, *), !solid {
            if searchGlass == nil {
                let glass = NSGlassEffectView()
                glass.cornerRadius = 14
                glass.setAccessibilityElement(false)
                addSubview(glass, positioned: .below, relativeTo: search)
                searchGlass = glass
                search.isBezeled = false
                search.drawsBackground = false
                needsLayout = true
            }
            return
        }
#endif
        searchGlass?.removeFromSuperview()
        searchGlass = nil
        search.isBezeled = true
        search.drawsBackground = true
        needsLayout = true
    }

    func apply(_ value: Controls) -> Bool {
        guard value != controls else { return false }
        let replacedQuery = value.query != controls?.query && searchBinding.setValue(value.query)
        controls = value
        let allSelected = value.selected.isEmpty
        let symbol = allSelected ? "line.3.horizontal.decrease" : "line.3.horizontal.decrease.circle.fill"
        filter.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 12, weight: .medium))
        filter.setAccessibilityValue(allSelected ? "All extensions" : "\(value.selected.count) extensions selected")
        return replacedQuery
    }

    func owns(_ responder: NSResponder?) -> Bool {
        guard let responder else { return false }
        return responder === filter || searchBinding.owns(responder)
    }

    func focus(backwards: Bool) {
        guard !isHidden else { return }
        window?.makeFirstResponder(backwards ? search : filter)
    }

    func handleKey(_ event: NSEvent, firstResponder: NSResponder?) -> Bool {
        guard !isHidden, let responder = firstResponder, owns(responder) else { return false }
        let shift = event.modifierFlags.contains(.shift)
        if event.keyCode == 48 {
            if responder === filter && !shift {
                window?.makeFirstResponder(search)
            } else if responder !== filter && shift {
                window?.makeFirstResponder(filter)
            } else {
                emit(["kind": shift ? "focus-back" : "focus-forward"])
            }
            return true
        }
        // GPUI also binds these keys to its last focused button. Give the
        // active AppKit control the event before that binding can run.
        guard [UInt16(36), 49, 76].contains(event.keyCode) else { return false }
        if responder === filter {
            guard filter.isEnabled, !shift else { return false }
            if !event.isARepeat { filter.performClick(nil) }
        } else {
            responder.keyDown(with: event)
        }
        return true
    }

    @objc private func showExtensions() {
        guard let menu = extensionMenu() else { return }
        menu.popUp(positioning: nil, at: NSPoint(x: filter.frame.minX, y: filter.frame.maxY), in: self)
    }

    private func extensionMenu() -> NSMenu? {
        guard let controls else { return nil }
        let menu = NSMenu(title: "File extensions")
#if FRONTEND_RENDER_FIXTURE
        menu.delegate = self
#endif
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
    func menuWillOpen(_ menu: NSMenu) {
        let choices = menu.items.filter { $0.action != nil }.map { $0.title }.joined(separator: ", ")
        try? FileHandle.standardError.write(contentsOf: Data("viewer footer menu opened: \(choices)\n".utf8))
        if closeFixtureMenu {
            closeFixtureMenu = false
            fixtureTrackedMenu = menu
            let timer = Timer(timeInterval: 0.3, repeats: false) { [weak self] _ in
                MainActor.assumeIsolated { self?.fixtureTrackedMenu?.cancelTracking() }
            }
            RunLoop.main.add(timer, forMode: .eventTracking)
        }
    }

    func menuDidClose(_ menu: NSMenu) {
        if fixtureTrackedMenu === menu { fixtureTrackedMenu = nil }
    }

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
            + " width=\(Int(bounds.width)) searchGlass=\(searchGlass != nil) filterGlass=\(filter.actionContainer !== filter)"
    }
#endif
}
