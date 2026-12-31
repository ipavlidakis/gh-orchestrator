import AppKit

struct ViewerComment: Decodable, Equatable {
    let id: String
    let author: String
    let avatarURL: String?
    let time: String
    let badges: [String]
    let body: String
    let canDelete: Bool
    let isDeleting: Bool
}

/// What the comments of the review panel and the alerts of the viewer share.
@MainActor
enum ViewerCommentActions {
    static func safeURL(_ raw: String) -> String? {
        guard let parts = URLComponents(string: raw), let scheme = parts.scheme?.lowercased(),
              ["http", "https"].contains(scheme), parts.host?.isEmpty == false,
              parts.user == nil, parts.password == nil, parts.url != nil else { return nil }
        return raw
    }

    static func menu(target: AnyObject, delete: Selector) -> NSMenu {
        let menu = NSMenu(title: "Comment actions")
        menu.autoenablesItems = false
        let item = NSMenuItem(title: "Delete", action: delete, keyEquivalent: "")
        item.attributedTitle = NSAttributedString(string: "Delete", attributes: [
            .foregroundColor: ViewerColors.danger, .font: NSFont.menuFont(ofSize: 0)
        ])
        item.image = NSImage(systemSymbolName: "trash", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(paletteColors: [ViewerColors.danger]))
        item.target = target
        menu.addItem(item)
        return menu
    }

    /// Asks before a comment is dropped. Neither button answers to Return.
    static func confirmDeletion(pending: Bool, in window: NSWindow?, confirmed: @escaping @MainActor () -> Void) {
        confirm(
            title: pending ? "Delete this pending comment?" : "Delete this comment?",
            detail: pending ? "It has not been sent to GitHub, and you can’t restore it."
                : "This deletes the comment from GitHub permanently. You can’t undo it.",
            action: "Delete", in: window, confirmed: confirmed
        )
    }

    static func confirm(title: String, detail: String, action: String, in window: NSWindow?,
                        confirmed: @escaping @MainActor () -> Void) {
        guard let window, window.attachedSheet == nil else { return }
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = title
        alert.informativeText = detail
        let button = alert.addButton(withTitle: action)
        button.hasDestructiveAction = true
        button.keyEquivalent = ""
        alert.addButton(withTitle: "Cancel").keyEquivalent = "\u{1b}"
        alert.beginSheetModal(for: window) { response in
            if response == .alertFirstButtonReturn { confirmed() }
        }
    }
}

/// One comment of the review panel that waits for its review: avatar, author,
/// badges, menu and Markdown body.
@MainActor
final class ViewerCommentView: NSStackView {
    private let comment: ViewerComment
    private let delete: () -> Void
    private let text = NSTextField(wrappingLabelWithString: "")
    private(set) var buttons: [NSButton] = []

    init(comment: ViewerComment, delete: @escaping () -> Void) {
        self.comment = comment
        self.delete = delete
        super.init(frame: .zero)
        orientation = .vertical
        alignment = .leading
        spacing = 8
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(([comment.author] + comment.badges).joined(separator: ", "))
        let heading = header()
        addArrangedSubview(heading)
        heading.widthAnchor.constraint(equalTo: widthAnchor).isActive = true

        text.font = .systemFont(ofSize: 13)
        text.textColor = .labelColor
        text.isSelectable = true
        text.attributedStringValue = Self.formatted(comment.body)
        addArrangedSubview(text)
        if comment.isDeleting {
            let progress = NSProgressIndicator()
            progress.style = .spinning
            progress.controlSize = .small
            progress.startAnimation(nil)
            let label = NSTextField(labelWithString: "Deleting…")
            label.font = .systemFont(ofSize: 12)
            label.textColor = ViewerColors.secondary
            addArrangedSubview(NSStackView(views: [progress, label]))
            text.alphaValue = 0.5
        }
    }

    required init?(coder: NSCoder) { nil }

    /// Inline Markdown in the comment font. Blocks such as lists stay as written.
    private static func formatted(_ body: String) -> NSAttributedString {
        let result = NSMutableAttributedString()
        let parsed = (try? AttributedString(
            markdown: body, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        )) ?? AttributedString(body)
        for run in parsed.runs {
            let intent = run.inlinePresentationIntent ?? []
            var font = intent.contains(.code) ? NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
                : .systemFont(ofSize: 13, weight: intent.contains(.stronglyEmphasized) ? .semibold : .regular)
            if intent.contains(.emphasized) { font = NSFontManager.shared.convert(font, toHaveTrait: .italicFontMask) }
            var attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.labelColor]
            if intent.contains(.strikethrough) { attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            // AppKit opens these itself, so only web links stay active.
            if let link = run.link, let url = ViewerCommentActions.safeURL(link.absoluteString) { attributes[.link] = URL(string: url) }
            result.append(NSAttributedString(string: String(parsed[run.range].characters), attributes: attributes))
        }
        return result
    }

    func wrap(width: CGFloat) { text.preferredMaxLayoutWidth = max(1, width) }

    private func header() -> NSStackView {
        let author = NSTextField(labelWithString: comment.author)
        author.font = .systemFont(ofSize: 13, weight: .semibold)
        author.lineBreakMode = .byTruncatingTail
        author.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        var views: [NSView] = [ViewerAvatarView(author: comment.author, address: comment.avatarURL), author]
        let gap = NSView()
        gap.setContentHuggingPriority(.init(1), for: .horizontal)
        gap.setContentCompressionResistancePriority(.init(1), for: .horizontal)
        views.append(gap)
        views += comment.badges.map(ViewerPill.init)
        if comment.canDelete { views.append(menuButton()) }
        let row = NSStackView(views: views)
        row.spacing = 6
        row.setHuggingPriority(.defaultLow, for: .horizontal)
        return row
    }

    private func menuButton() -> NSButton {
        let button = NSButton(title: "", target: self, action: #selector(showMenu(_:)))
        button.isBordered = false
        button.image = NSImage(systemSymbolName: "ellipsis", accessibilityDescription: nil)
        button.contentTintColor = ViewerColors.secondary
        button.identifier = .init("menu:\(comment.id)")
        button.toolTip = "Comment actions"
        button.setAccessibilityRole(.menuButton)
        button.setAccessibilityLabel("Comment actions for \(comment.author)")
        button.isEnabled = !comment.isDeleting
        button.translatesAutoresizingMaskIntoConstraints = false
        button.widthAnchor.constraint(equalToConstant: 28).isActive = true
        button.heightAnchor.constraint(equalToConstant: 28).isActive = true
        buttons.append(button)
        return button
    }

    @objc private func showMenu(_ sender: NSButton) {
        let menu = ViewerCommentActions.menu(target: self, delete: #selector(askToDelete))
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: sender.isFlipped ? sender.bounds.maxY + 4 : -4), in: sender)
    }

    @objc private func askToDelete() {
        ViewerCommentActions.confirmDeletion(pending: true, in: window, confirmed: delete)
    }

}

@MainActor
final class ViewerPill: ViewerSurface {
    init(_ title: String) {
        let tone = title == "Pending" ? ViewerColors.warning : ViewerColors.secondary
        super.init(fill: nil, border: title == "Pending" ? tone : ViewerColors.border, radius: 10)
        let label = NSTextField(labelWithString: title)
        label.font = .systemFont(ofSize: 11, weight: .medium)
        label.textColor = tone
        label.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        setContentHuggingPriority(.required, for: .horizontal)
        NSLayoutConstraint.activate([
            heightAnchor.constraint(equalToConstant: 20),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 7),
            label.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -7),
        ])
    }

    required init?(coder: NSCoder) { nil }
}

/// A disclosure row whose whole width toggles its section.
@MainActor
final class ViewerDisclosureButton: NSButton {
    init(title: NSAttributedString, expanded: Bool, label: String, target: AnyObject? = nil, action: Selector? = nil) {
        super.init(frame: .zero)
        self.target = target
        self.action = action
        isBordered = false
        alignment = .left
        imagePosition = .imageLeading
        imageHugsTitle = true
        contentTintColor = ViewerColors.secondary
        attributedTitle = title
        setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        setAccessibilityRole(.disclosureTriangle)
        setAccessibilityLabel(label)
        setExpanded(expanded)
    }

    required init?(coder: NSCoder) { nil }

    func setExpanded(_ expanded: Bool) {
        image = NSImage(systemSymbolName: expanded ? "chevron.down" : "chevron.right", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 13, weight: .medium))
        setAccessibilityExpanded(expanded)
    }
}

/// The inline Markdown of a comment as HTML, for a card of the diff that GitHub has not
/// rendered yet. Blocks such as lists stay as written, as in `ViewerCommentView`.
@_cdecl("gh_viewer_comment_html")
func ghViewerCommentHTML(_ markdown: UnsafePointer<CChar>, _ context: UnsafeMutableRawPointer,
                         _ deliver: @convention(c) (UnsafeMutableRawPointer, UnsafePointer<CChar>) -> Void) {
    let source = String(cString: markdown)
    let parsed = (try? AttributedString(
        markdown: source, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    )) ?? AttributedString(source)
    func escaped(_ text: String) -> String {
        [("&", "&amp;"), ("<", "&lt;"), (">", "&gt;"), ("\"", "&quot;"), ("\n", "<br>")]
            .reduce(text) { $0.replacingOccurrences(of: $1.0, with: $1.1) }
    }
    let html = parsed.runs.map { run in
        let intent = run.inlinePresentationIntent ?? []
        var part = escaped(String(parsed[run.range].characters))
        let tags: [(InlinePresentationIntent, String)] = [
            (.code, "code"), (.stronglyEmphasized, "strong"), (.emphasized, "em"), (.strikethrough, "del")
        ]
        for (kind, tag) in tags where intent.contains(kind) { part = "<\(tag)>\(part)</\(tag)>" }
        if let link = run.link, let url = MainActor.assumeIsolated({ ViewerCommentActions.safeURL(link.absoluteString) }) {
            part = "<a href=\"\(escaped(url))\">\(part)</a>"
        }
        return part
    }.joined()
    "<p>\(html)</p>".withCString { deliver(context, $0) }
}
