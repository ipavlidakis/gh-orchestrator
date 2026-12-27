import AppKit

struct ViewerPendingComment: Decodable, Equatable {
    struct Row: Decodable, Equatable {
        enum Kind: String, Decodable { case addition, deletion, context }
        let kind: Kind
        let number: Int
        let text: String
    }

    let path: String
    let line: String
    let label: String
    let rows: [Row]
    let comment: ViewerComment
}

/// A read-only pending comment with the file, line and diff rows it refers to.
@MainActor
final class ViewerPendingCommentView: ViewerSurface {
    private let content: ViewerCommentView
    private let details = NSStackView()
    private let disclosure: ViewerDisclosureButton
    private let toggled: (Bool) -> Void

    init(item: ViewerPendingComment, expanded: Bool, toggled: @escaping (Bool) -> Void, delete: @escaping () -> Void) {
        self.toggled = toggled
        content = ViewerCommentView(comment: item.comment, open: { _ in }, delete: delete)
        let truncating = NSMutableParagraphStyle()
        truncating.lineBreakMode = .byTruncatingHead
        disclosure = ViewerDisclosureButton(
            title: NSAttributedString(string: " \(item.path)", attributes: [
                .font: NSFont.monospacedSystemFont(ofSize: 12, weight: .semibold),
                .foregroundColor: NSColor.labelColor, .paragraphStyle: truncating
            ]),
            expanded: expanded, label: item.label
        )
        super.init(fill: ViewerColors.card, border: ViewerColors.border, radius: 6)
        disclosure.target = self
        disclosure.action = #selector(toggle)
        disclosure.cell?.lineBreakMode = .byTruncatingHead
        disclosure.toolTip = item.path
        disclosure.setContentHuggingPriority(.init(1), for: .horizontal)
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel("Pending comment, \(item.label)")

        let line = NSTextField(labelWithString: item.line)
        line.font = .systemFont(ofSize: 12)
        line.textColor = ViewerColors.secondary
        line.setContentCompressionResistancePriority(.required, for: .horizontal)
        let header = NSStackView(views: [disclosure, line])
        header.edgeInsets = NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 12)
        header.heightAnchor.constraint(equalToConstant: 32).isActive = true

        let body = NSStackView(views: [content])
        body.edgeInsets = NSEdgeInsets(top: 10, left: 12, bottom: 12, right: 8)
        content.widthAnchor.constraint(equalTo: body.widthAnchor, constant: -20).isActive = true
        let stack = NSStackView()
        for list in [stack, details] {
            list.orientation = .vertical
            list.spacing = 0
            list.alignment = .leading
        }
        fill(details, with: [ViewerSurface.hairline()] + (item.rows.isEmpty ? [] : [ViewerDiffRowsView(rows: item.rows)]) + [body])
        fill(stack, with: [header, details])
        details.isHidden = !expanded
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])
    }

    required init?(coder: NSCoder) { nil }

    func wrap(width: CGFloat) { content.wrap(width: width - 20) }

    private func fill(_ stack: NSStackView, with views: [NSView]) {
        for view in views {
            stack.addArrangedSubview(view)
            view.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
    }

    @objc private func toggle() {
        details.isHidden.toggle()
        disclosure.setExpanded(!details.isHidden)
        toggled(!details.isHidden)
    }
}

/// The diff rows next to a pending comment, with a number and sign gutter.
@MainActor
private final class ViewerDiffRowsView: NSView {
    private static let rowHeight: CGFloat = 20
    private let rows: [ViewerPendingComment.Row]

    init(rows: [ViewerPendingComment.Row]) {
        self.rows = rows
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        heightAnchor.constraint(equalToConstant: Self.rowHeight * CGFloat(rows.count)).isActive = true
        clipsToBounds = true
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        setAccessibilityLabel("Diff lines")
        setAccessibilityValue(rows.map { row in
            let kind = switch row.kind { case .addition: "added"; case .deletion: "removed"; case .context: "unchanged" }
            return "Line \(row.number), \(kind): \(row.text)"
        }.joined(separator: "\n"))
    }

    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        let font = NSFont.monospacedSystemFont(ofSize: 11.5, weight: .regular)
        ViewerColors.inset.setFill()
        bounds.fill()
        for (index, row) in rows.enumerated() {
            let frame = NSRect(x: 0, y: CGFloat(index) * Self.rowHeight, width: bounds.width, height: Self.rowHeight)
            let sign: String
            switch row.kind {
            case .addition: sign = "+"; ViewerColors.added.setFill(); frame.fill()
            case .deletion: sign = "−"; ViewerColors.removed.setFill(); frame.fill()
            case .context: sign = " "
            }
            let muted: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: ViewerColors.secondary]
            let number = NSAttributedString(string: "\(row.number)", attributes: muted)
            let baseline = frame.minY + (Self.rowHeight - number.size().height) / 2
            number.draw(at: NSPoint(x: 48 - number.size().width, y: baseline))
            NSAttributedString(string: sign, attributes: muted).draw(at: NSPoint(x: 62, y: baseline))
            let text = row.text.replacingOccurrences(of: "\t", with: "    ")
            NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: NSColor.labelColor])
                .draw(at: NSPoint(x: 80, y: baseline))
        }
    }
}
