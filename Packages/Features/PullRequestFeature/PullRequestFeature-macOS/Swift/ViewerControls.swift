import AppKit

/// Light and dark values of the viewer's design tokens.
@MainActor
enum ViewerColors {
    static let card = dynamic(light: 0xFFFFFF, dark: 0x28282B)
    /// The space beside a comment card in the diff.
    static let codeSpace = dynamic(light: 0xFAFAFA, dark: 0x1A1A1A)
    static let inset = dynamic(light: 0xF4F4F6, dark: 0x1E1E20)
    static let border = dynamic(light: 0xDCDBE1, dark: 0x53525A)
    static let control = dynamic(light: 0xF7F7F8, dark: 0x323237)
    static let secondary = dynamic(light: 0x5C5C63, dark: 0xB4B3B8)
    static let accent = dynamic(light: 0x0969DA, dark: 0x4C9AFF)
    static let accentFill = dynamic(light: 0x0969DA, dark: 0x1F6FEB)
    static let accentTint = dynamic(light: 0x0969DA, dark: 0x4C9AFF, alpha: 0.14)
    static let submit = dynamic(light: 0x1A7F37, dark: 0x238636)
    static let danger = dynamic(light: 0xB4202B, dark: 0xFF7B72)
    static let warning = dynamic(light: 0x8A4A00, dark: 0xF0A050)
    static let added = dynamic(light: 0xDAFBE1, dark: 0x1D3324)
    static let removed = dynamic(light: 0xFFEBE9, dark: 0x3A2022)

    static func rgb(_ value: Int, alpha: CGFloat = 1) -> NSColor {
        NSColor(srgbRed: CGFloat(value >> 16 & 0xFF) / 255, green: CGFloat(value >> 8 & 0xFF) / 255,
                blue: CGFloat(value & 0xFF) / 255, alpha: alpha)
    }

    private static func dynamic(light: Int, dark: Int, alpha: CGFloat = 1) -> NSColor {
        let light = rgb(light, alpha: alpha), dark = rgb(dark, alpha: alpha)
        return NSColor(name: nil) { $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light }
    }
}

/// A filled, optionally bordered surface that follows the window's appearance.
@MainActor
class ViewerSurface: NSView {
    var fill: NSColor? { didSet { needsDisplay = true } }
    private let border: NSColor?
    private let radius: CGFloat

    init(fill: NSColor?, border: NSColor? = nil, radius: CGFloat = 0) {
        self.fill = fill
        self.border = border
        self.radius = radius
        super.init(frame: .zero)
        wantsLayer = true
        layer?.masksToBounds = radius > 0
    }

    required init?(coder: NSCoder) { nil }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.backgroundColor = fill?.cgColor
        layer?.borderColor = border?.cgColor
        layer?.borderWidth = border == nil ? 0 : 1
        layer?.cornerRadius = radius
    }

    static func hairline() -> ViewerSurface {
        let line = ViewerSurface(fill: ViewerColors.border)
        line.translatesAutoresizingMaskIntoConstraints = false
        line.heightAnchor.constraint(equalToConstant: 1).isActive = true
        return line
    }
}

/// A native button with the bordered look of GitHub's review controls. It keeps
/// AppKit's keyboard, focus ring and accessibility behaviour.
@MainActor
class ViewerBoxButton: NSButton {
    enum Style { case secondary, primary, danger, field }

    var style = Style.secondary
    var hint = ""
    var boxHeight: CGFloat { style == .field ? 32 : 30 }
    private static let inset: CGFloat = 12

    convenience init(_ title: String, style: Style = .secondary, target: AnyObject, action: Selector) {
        self.init(frame: .zero)
        self.title = title
        self.style = style
        self.target = target
        self.action = action
        isBordered = false
        font = .systemFont(ofSize: 13, weight: style == .field ? .regular : .semibold)
        setContentHuggingPriority(.required, for: .vertical)
        setAccessibilityLabel(title)
    }

    override var title: String { didSet { invalidateIntrinsicContentSize(); needsDisplay = true } }

    override var intrinsicContentSize: NSSize {
        let hintWidth = hint.isEmpty ? 0 : size(hint).width + 10
        return NSSize(width: ceil(size(title).width + hintWidth + 2 * Self.inset), height: boxHeight)
    }

    /// A held key that opened a sheet must not also confirm it.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        !event.isARepeat && super.performKeyEquivalent(with: event)
    }

    override var allowsVibrancy: Bool { false }
    override var focusRingMaskBounds: NSRect { bounds }
    override func drawFocusRingMask() { box.fill() }

    var box: NSBezierPath {
        NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 6, yRadius: 6)
    }

    override func draw(_ dirtyRect: NSRect) {
        let background: NSColor, border: NSColor, text: NSColor
        switch style {
        case .secondary: (background, border, text) = (ViewerColors.control, ViewerColors.border, .labelColor)
        case .primary: (background, border, text) = (ViewerColors.submit, .clear, .white)
        case .danger: (background, border, text) = (ViewerColors.control, ViewerColors.border, ViewerColors.danger)
        case .field: (background, border, text) = (ViewerColors.card, ViewerColors.border, ViewerColors.secondary)
        }
        alphaValue = isEnabled ? 1 : 0.5
        background.setFill()
        box.fill()
        border.setStroke()
        box.stroke()
        if isHighlighted {
            NSColor.labelColor.withAlphaComponent(0.1).setFill()
            box.fill()
        }
        let titleSize = size(title)
        let hintSize = hint.isEmpty ? .zero : size(hint)
        let gap: CGFloat = hint.isEmpty ? 0 : 10
        let content = titleSize.width + gap + hintSize.width
        let start = style == .field ? 10 : max(Self.inset, (bounds.width - content) / 2)
        draw(title, at: start, size: titleSize, color: text)
        if !hint.isEmpty { draw(hint, at: start + titleSize.width + gap, size: hintSize, color: text.withAlphaComponent(0.8)) }
    }

    func size(_ text: String) -> NSSize {
        (text as NSString).size(withAttributes: [.font: font ?? .systemFont(ofSize: 13)])
    }

    func draw(_ text: String, at x: CGFloat, size: NSSize, color: NSColor) {
        (text as NSString).draw(at: NSPoint(x: x, y: (bounds.height - size.height) / 2),
                                withAttributes: [.font: font ?? .systemFont(ofSize: 13), .foregroundColor: color])
    }
}
