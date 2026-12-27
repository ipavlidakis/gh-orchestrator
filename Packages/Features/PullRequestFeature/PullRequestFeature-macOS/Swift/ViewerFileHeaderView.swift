import AppKit

/// The title bar of one file. It is opaque because it stays at the top of the
/// diff, over the code and comments of its own file.
@MainActor
final class ViewerFileHeaderView: ViewerSurface {
    static let height: CGFloat = 44
    private let path: String
    private let toggle: () -> Void
    private let setViewed: () -> Void
    private let scroll: (NSEvent) -> Void
    private let disclosure = NSButton()
    private let counts = ViewerHeaderCounts(frame: .zero)
    private let line = ViewerSurface(fill: ViewerColors.border)
    private lazy var viewed = ViewerViewedButton(target: self, action: #selector(changeViewed))
    var keyboardButtons: [NSButton] { [disclosure, viewed] }

    init(path: String, toggle: @escaping () -> Void, setViewed: @escaping () -> Void, scroll: @escaping (NSEvent) -> Void) {
        self.path = path
        self.toggle = toggle
        self.setViewed = setViewed
        self.scroll = scroll
        super.init(fill: nil)
        disclosure.cell = ViewerHeaderCell(textCell: "")
        disclosure.target = self
        disclosure.action = #selector(toggleFile)
        disclosure.isBordered = false
        disclosure.alignment = .left
        disclosure.imagePosition = .imageLeft
        disclosure.font = .systemFont(ofSize: 12)
        disclosure.lineBreakMode = .byTruncatingMiddle
        disclosure.contentTintColor = .labelColor
        disclosure.title = path
        disclosure.toolTip = path
        disclosure.setAccessibilityLabel(path)
        disclosure.setAccessibilityRole(.disclosureTriangle)
        counts.setAccessibilityElement(false)
        for view in [disclosure, counts, viewed, line] { addSubview(view) }
    }

    required init?(coder: NSCoder) { nil }

    func update(file: ViewerDocument.FileHeader, collapsed: Bool, viewed isViewed: Bool, pending: Bool, retry: Bool,
                error: String?, allowsViewed: Bool, pinned: Bool) {
        disclosure.image = NSImage(systemSymbolName: collapsed ? "chevron.right" : "chevron.down", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 12, weight: .medium))
        disclosure.setAccessibilityExpanded(!collapsed)
        disclosure.setAccessibilityValue("\(file.additions) additions, \(file.deletions) deletions")
        counts.update(additions: file.additions, deletions: file.deletions)
        viewed.update(path: path, viewed: isViewed, pending: pending, retry: retry, error: error, allowed: allowsViewed)
        line.isHidden = !pinned
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let size = ViewerViewedButton.size
        viewed.frame = NSRect(x: bounds.maxX - size.width - 4, y: (bounds.height - size.height) / 2,
                              width: size.width, height: size.height)
        disclosure.frame = NSRect(x: 0, y: 3, width: bounds.width, height: 38)
        let countSize = counts.intrinsicContentSize
        let countWidth = min(countSize.width, max(0, viewed.frame.minX - 8 - 28))
        counts.frame = NSRect(x: viewed.frame.minX - 8 - countWidth, y: (bounds.height - countSize.height) / 2,
                              width: countWidth, height: countSize.height)
        (disclosure.cell as? ViewerHeaderCell)?.trailingInset = bounds.maxX - counts.frame.minX + 4
        line.frame = NSRect(x: 0, y: 0, width: bounds.width, height: 1)
    }

    override func scrollWheel(with event: NSEvent) { scroll(event) }
    // Clicks between the controls must not reach the code underneath.
    override func mouseDown(with event: NSEvent) {}

    @objc private func toggleFile() { toggle() }
    @objc private func changeViewed() { if viewed.isEnabled { setViewed() } }

#if FRONTEND_RENDER_FIXTURE
    func fixturePressViewed() { viewed.performClick(nil) }

    var fixtureReport: String {
        "path=\(path) frame=\(NSStringFromRect(frame)) pinned=\(!line.isHidden) "
            + "viewed=\(viewed.accessibilityLabel() ?? "") role=\(viewed.accessibilityRole()?.rawValue ?? "") "
            + "value=\(viewed.accessibilityValue() ?? "") enabled=\(viewed.isEnabled) help=\(viewed.accessibilityHelp() ?? "") "
            + "button=\(NSStringFromRect(viewed.convert(viewed.bounds, to: nil)))"
    }
#endif
}

@MainActor
final class ViewerHeaderCounts: NSView {
    // The label cells contribute 2 points on each side of the gap.
    private static let spacing: CGFloat = 2
    private static let height: CGFloat = 16

    private let additionsLabel = NSTextField(labelWithString: "")
    private let deletionsLabel = NSTextField(labelWithString: "")

    override init(frame: NSRect) {
        super.init(frame: frame)
        for label in [additionsLabel, deletionsLabel] {
            label.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
            label.alignment = .right
            label.lineBreakMode = .byTruncatingHead
            label.setAccessibilityElement(false)
            addSubview(label)
        }
    }

    required init?(coder: NSCoder) { nil }

    override var intrinsicContentSize: NSSize {
        NSSize(width: fittingWidth(of: additionsLabel) + Self.spacing + fittingWidth(of: deletionsLabel),
               height: Self.height)
    }

    private func fittingWidth(of label: NSTextField) -> CGFloat {
        ceil(label.sizeThatFits(NSSize(width: .greatestFiniteMagnitude, height: Self.height)).width)
    }

    override func layout() {
        super.layout()
        let deletionsWidth = min(fittingWidth(of: deletionsLabel), bounds.width)
        let deletionsX = bounds.maxX - deletionsWidth
        let additionsWidth = max(0, deletionsX - Self.spacing - bounds.minX)
        additionsLabel.frame = NSRect(x: bounds.minX, y: bounds.minY, width: additionsWidth, height: bounds.height)
        deletionsLabel.frame = NSRect(x: deletionsX, y: bounds.minY, width: deletionsWidth, height: bounds.height)
    }

    func update(additions: Int, deletions: Int) {
        additionsLabel.stringValue = "+\(additions)"
        deletionsLabel.stringValue = "−\(deletions)"
        additionsLabel.textColor = additions == 0 ? .secondaryLabelColor : .systemGreen
        deletionsLabel.textColor = deletions == 0 ? .secondaryLabelColor : .systemRed
        needsLayout = true
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

private final class ViewerHeaderCell: NSButtonCell {
    var trailingInset: CGFloat = 0

    override func drawInterior(withFrame cellFrame: NSRect, in controlView: NSView) {
        var titleFrame = cellFrame.insetBy(dx: 8, dy: 0)
        titleFrame.size.width = max(0, titleFrame.width - trailingInset)
        super.drawInterior(withFrame: titleFrame, in: controlView)
    }

    override func drawTitle(_ title: NSAttributedString, withFrame frame: NSRect, in controlView: NSView) -> NSRect {
        let gap: CGFloat = 4
        let inset = NSRect(x: frame.minX + gap, y: frame.minY, width: max(0, frame.width - gap), height: frame.height)
        return super.drawTitle(title, withFrame: inset, in: controlView)
    }
}
