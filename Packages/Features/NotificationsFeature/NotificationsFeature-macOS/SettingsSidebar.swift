import AppKit

@MainActor
final class SettingsSidebar: NSVisualEffectView, NSOutlineViewDataSource, NSOutlineViewDelegate {
    private final class Entry: NSObject {
        let title: String
        let symbol: String

        init(_ title: String, _ symbol: String) {
            self.title = title
            self.symbol = symbol
        }
    }

    // Matches the Rust Pane::ALL order used at the native boundary.
    private let entries = [
        Entry("General", "gearshape"),
        Entry("GitHub", "person.crop.circle"),
        Entry("Notifications", "bell"),
        Entry("Diagnostics", "waveform.path"),
    ]
    private let outline = NSOutlineView()
    private let versionLabel = NSTextField(labelWithString: "")
    private var modelPane: Int?
    private var synchronizing = false
    private var selectionRevision: UInt64 = 0

    override init(frame: NSRect) {
        super.init(frame: frame)
        material = .sidebar
        blendingMode = .behindWindow
        state = .followsWindowActiveState

        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("pane"))
        column.resizingMask = .autoresizingMask
        outline.addTableColumn(column)
        outline.outlineTableColumn = column
        outline.headerView = nil
        outline.style = .sourceList
        outline.rowSizeStyle = .medium
        outline.backgroundColor = .clear
        outline.autoresizingMask = [.width]
        outline.allowsEmptySelection = false
        outline.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        outline.dataSource = self
        outline.delegate = self
        outline.setAccessibilityLabel("Settings panes")
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.documentView = outline
        scroll.translatesAutoresizingMaskIntoConstraints = false
        addSubview(scroll)

        let footer = makeFooter()
        footer.translatesAutoresizingMaskIntoConstraints = false
        addSubview(footer)

        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: topAnchor),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: footer.topAnchor, constant: -12),
            footer.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 18),
            footer.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -12),
            footer.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -12),
        ])
        outline.reloadData()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override var acceptsFirstResponder: Bool { true }

    override func becomeFirstResponder() -> Bool {
        // GPUI focuses the mounted root. Hand it off once AppKit finishes that change.
        DispatchQueue.main.async { [weak self] in
            guard let self, let window = self.window, window.firstResponder === self else { return }
            window.makeFirstResponder(self.outline)
        }
        return true
    }

    private func makeFooter() -> NSStackView {
        let mark = NSImageView()
        mark.image = NSImage(
            systemSymbolName: "arrow.triangle.branch", accessibilityDescription: nil
        )?.withSymbolConfiguration(.init(pointSize: 13, weight: .medium))
        mark.contentTintColor = .white
        mark.wantsLayer = true
        mark.layer?.backgroundColor = NSColor(srgbRed: 59/255, green: 47/255, blue: 136/255, alpha: 1).cgColor
        mark.layer?.cornerRadius = 5
        mark.setAccessibilityElement(false)
        NSLayoutConstraint.activate([
            mark.widthAnchor.constraint(equalToConstant: 20),
            mark.heightAnchor.constraint(equalToConstant: 20),
        ])

        let name = NSTextField(labelWithString: "GHOrchestrator")
        name.font = .systemFont(ofSize: 11, weight: .semibold)
        versionLabel.font = .systemFont(ofSize: 11)
        versionLabel.textColor = .secondaryLabelColor
        let footer = NSStackView(views: [mark, name, versionLabel])
        footer.alignment = .centerY
        footer.spacing = 8
        return footer
    }

    func update(pane: Int, version: String) {
        if versionLabel.stringValue != version {
            versionLabel.stringValue = version
        }
        guard entries.indices.contains(pane), modelPane != pane else { return }
        modelPane = pane
        guard outline.selectedRow != pane else { return }
        selectionRevision &+= 1
        synchronizing = true
        outline.selectRowIndexes(IndexSet(integer: pane), byExtendingSelection: false)
        synchronizing = false
    }

    func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
        item == nil ? entries.count : 0
    }

    func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
        entries[index]
    }

    func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool { false }

    func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
        guard let entry = item as? Entry else { return nil }
        let cell = NSTableCellView()
        let icon = NSImageView()
        icon.image = NSImage(systemSymbolName: entry.symbol, accessibilityDescription: nil)
        icon.setAccessibilityElement(false)
        let title = NSTextField(labelWithString: entry.title)
        title.font = .systemFont(ofSize: NSFont.systemFontSize)
        cell.imageView = icon
        cell.textField = title
        let content = NSStackView(views: [icon, title])
        content.alignment = .centerY
        content.spacing = 8
        content.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(content)
        NSLayoutConstraint.activate([
            icon.widthAnchor.constraint(equalToConstant: 16),
            content.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 4),
            content.trailingAnchor.constraint(lessThanOrEqualTo: cell.trailingAnchor),
            content.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
        ])
        return cell
    }

    func outlineViewSelectionDidChange(_ notification: Notification) {
        guard !synchronizing, entries.indices.contains(outline.selectedRow) else { return }
        let row = outline.selectedRow
        let receiver = FrontendNotifications.current
        let revision = selectionRevision
        DispatchQueue.main.async { [weak self, weak receiver] in
            guard let self, self.selectionRevision == revision, let window = self.window,
                  window.isVisible, !window.isMiniaturized, let receiver,
                  FrontendNotifications.current === receiver else { return }
            receiver.send(6, String(row))
        }
    }
}

@_cdecl("gh_macos_settings_sidebar_create")
@MainActor
func ghMacOSSettingsSidebarCreate() -> UnsafeMutableRawPointer {
    Unmanaged.passRetained(SettingsSidebar(frame: .zero)).toOpaque()
}

@_cdecl("gh_macos_settings_sidebar_update")
@MainActor
func ghMacOSSettingsSidebarUpdate(
    _ view: UnsafeMutableRawPointer, _ pane: Int, _ version: UnsafePointer<CChar>
) {
    Unmanaged<SettingsSidebar>.fromOpaque(view).takeUnretainedValue().update(
        pane: pane, version: String(cString: version)
    )
}

@_cdecl("gh_macos_settings_sidebar_release")
@MainActor
func ghMacOSSettingsSidebarRelease(_ view: UnsafeMutableRawPointer) {
    Unmanaged<SettingsSidebar>.fromOpaque(view).release()
}
