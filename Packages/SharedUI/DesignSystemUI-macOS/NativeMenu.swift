import AppKit

@MainActor
final class DesignNativeMenu: NSObject {
    struct Model: Decodable {
        let title: String
        let entries: [Entry]
    }

    struct Entry: Decodable {
        enum Kind: String, Decodable { case separator, section, item }

        let kind: Kind
        var title: String? = nil
        var enabled: Bool? = nil
        var checked: Bool? = nil
        var shortcut: Shortcut? = nil
    }

    struct Shortcut: Decodable {
        let key: String
        let command: Bool
        let shift: Bool
        let option: Bool
        let control: Bool

        var modifiers: NSEvent.ModifierFlags {
            var flags: NSEvent.ModifierFlags = []
            if command { flags.insert(.command) }
            if shift { flags.insert(.shift) }
            if option { flags.insert(.option) }
            if control { flags.insert(.control) }
            return flags
        }
    }

    private(set) var selection: Int?
    let menu: NSMenu

    init(_ model: Model) {
        menu = NSMenu(title: model.title)
        super.init()
        menu.autoenablesItems = false
        for (index, entry) in model.entries.enumerated() {
            switch entry.kind {
            case .separator:
                menu.addItem(.separator())
            case .section:
                menu.addItem(.sectionHeader(title: entry.title ?? ""))
            case .item:
                let item = NSMenuItem(
                    title: entry.title ?? "",
                    action: #selector(choose(_:)),
                    keyEquivalent: entry.shortcut?.key ?? ""
                )
                item.target = self
                item.tag = index
                item.isEnabled = entry.enabled ?? false
                item.state = entry.checked == true ? .on : .off
                if let shortcut = entry.shortcut {
                    item.keyEquivalentModifierMask = shortcut.modifiers
                }
                menu.addItem(item)
            }
        }
    }

    static func anchor(in view: NSView, x: CGFloat, y: CGFloat) -> NSPoint {
        NSPoint(x: view.bounds.minX + x, y: view.isFlipped ? view.bounds.minY + y : view.bounds.maxY - y)
    }

    func track(in view: NSView, window: NSWindow, at anchor: NSPoint) {
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(windowClosed), name: NSWindow.willCloseNotification, object: window)
        let visibility = window.observe(\.isVisible, options: [.new]) { [weak self] _, change in
            if change.newValue == false {
                MainActor.assumeIsolated { self?.menu.cancelTracking() }
            }
        }
        defer {
            visibility.invalidate()
            center.removeObserver(self, name: NSWindow.willCloseNotification, object: window)
        }
        menu.popUp(positioning: nil, at: anchor, in: view)
    }

    @objc private func windowClosed() { menu.cancelTracking() }

    @objc private func choose(_ item: NSMenuItem) {
        if item.isEnabled { selection = item.tag }
    }
}

@_cdecl("gh_design_menu_show")
@MainActor
func ghDesignMenuShow(
    _ view: UnsafeMutableRawPointer, _ x: Double, _ y: Double,
    _ bytes: UnsafePointer<UInt8>, _ count: Int,
    _ context: UnsafeMutableRawPointer, _ complete: @escaping @convention(c) (UnsafeMutableRawPointer, Int) -> Void
) {
    let view = Unmanaged<NSView>.fromOpaque(view).takeUnretainedValue()
    let model = try? JSONDecoder().decode(DesignNativeMenu.Model.self, from: Data(bytes: bytes, count: count))
    // AppKit runs a nested tracking loop. Let the GPUI update finish first.
    DispatchQueue.main.async { [weak view] in
        guard let view, let window = view.window, window.isVisible, let model else {
            complete(context, -1)
            return
        }
        let tracking = DesignNativeMenu(model)
        tracking.track(in: view, window: window, at: DesignNativeMenu.anchor(in: view, x: x, y: y))
        withExtendedLifetime(tracking) { complete(context, tracking.selection ?? -1) }
    }
}
