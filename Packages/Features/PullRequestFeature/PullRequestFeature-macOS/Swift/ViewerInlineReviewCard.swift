import AppKit

struct ViewerInlineReview: Decodable, Equatable {
    struct Comment: Decodable, Equatable {
        let author: String
        let time: String
        let body: String
        let url: String
    }

    struct Draft: Decodable, Equatable {
        let id: String
        let body: String
        let canRemove: Bool
    }

    let id: String
    let threadId: String?
    let path: String
    let title: String
    let coordinates: String
    let comments: [Comment]
    let hasMore: Bool
    let canReply: Bool
    let canResolve: Bool
    let isResolved: Bool
    let loading: Bool
    let error: String?
    let draft: Draft?
}

/// A native overlay for a mounted Pierre annotation slot. The payload supplies
/// its scope, text, line context and paging state.
@MainActor
final class ViewerInlineReviewCard: NSView {
    let review: ViewerInlineReview
    let fileLevel: Bool
    private let stack = NSStackView()
    private var wrappingLabels: [NSTextField] = []
    private var buttons: [NSButton] = []
    var keyboardButtons: [NSButton] { buttons.filter(\.isEnabled) }
    private var openURL: (String) -> Void
    private var loadMore: () -> Void
    private let act: (String) -> Void
    private var scroll: (NSEvent) -> Void

    init(
        review: ViewerInlineReview, fileLevel: Bool,
        openURL: @escaping (String) -> Void, loadMore: @escaping () -> Void,
        act: @escaping (String) -> Void, scroll: @escaping (NSEvent) -> Void
    ) {
        self.review = review
        self.fileLevel = fileLevel
        self.openURL = openURL
        self.loadMore = loadMore
        self.scroll = scroll
        self.act = act
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 8
        layer?.borderWidth = 0.5
        applyAppearance()
        setAccessibilityElement(false)
        setAccessibilityRole(.group)
        setAccessibilityLabel(review.coordinates.isEmpty ? review.title : "\(review.title), \(review.coordinates)")
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 8
        addSubview(stack)

        let title = [review.title, review.coordinates].filter { !$0.isEmpty }.joined(separator: "  ·  ")
        append(title, color: .secondaryLabelColor, font: .systemFont(ofSize: 12, weight: .medium))
        if let draft = review.draft {
            appendCommentBody(draft.body)
            if draft.canRemove {
                let remove = NSButton(title: "Remove", target: self, action: #selector(removeDraft))
                remove.controlSize = .small
                remove.setAccessibilityLabel("Remove pending comment on \(review.path), \(review.coordinates)")
                buttons.append(remove)
                stack.addArrangedSubview(remove)
            }
            return
        }
        if fileLevel && !review.coordinates.isEmpty {
            append("The original line is outside the available diff.", color: .secondaryLabelColor, font: .systemFont(ofSize: 11))
        }
        for (index, comment) in review.comments.enumerated() {
            let metadata = [comment.author, comment.time].filter { !$0.isEmpty }.joined(separator: "  ·  ")
            let author = NSTextField(labelWithString: metadata)
            author.font = .systemFont(ofSize: 12, weight: .semibold)
            let browser = NSButton(title: "↗", target: self, action: #selector(openComment(_:)))
            browser.tag = index
            buttons.append(browser)
            browser.isBordered = false
            browser.toolTip = "Open comment on GitHub"
            browser.setAccessibilityLabel("Open comment on GitHub")
            let row = NSStackView(views: [author, browser])
            row.spacing = 10
            stack.addArrangedSubview(row)
            appendCommentBody(comment.body)
        }
        if review.hasMore || review.error != nil || review.loading {
            let button = NSButton(
                title: review.loading ? "Loading replies…" : review.error == nil ? "Load more replies" : "Retry replies",
                target: self, action: #selector(loadReplies)
            )
            button.tag = -1
            buttons.append(button)
            button.isEnabled = !review.loading
            button.controlSize = .small
            stack.addArrangedSubview(button)
        }
        let actions = NSStackView()
        if review.canReply {
            let reply = NSButton(title: "Reply…", target: self, action: #selector(replyToThread))
            reply.tag = -2
            reply.controlSize = .small
            buttons.append(reply)
            actions.addArrangedSubview(reply)
        }
        if review.canResolve {
            let resolve = NSButton(title: review.isResolved ? "Reopen" : "Resolve", target: self, action: #selector(resolveThread))
            resolve.tag = -3
            resolve.controlSize = .small
            buttons.append(resolve)
            actions.addArrangedSubview(resolve)
        }
        if !actions.arrangedSubviews.isEmpty { stack.addArrangedSubview(actions) }
        if let error = review.error {
            append(error, color: .secondaryLabelColor, font: .systemFont(ofSize: 11))
        }
    }

    required init?(coder: NSCoder) { nil }

    private func applyAppearance() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = NSColor.controlBackgroundColor.cgColor
            layer?.borderColor = NSColor.separatorColor.cgColor
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyAppearance()
    }

#if FRONTEND_RENDER_FIXTURE
    var fixtureAccessibility: String {
        let heading = accessibilityLabel() ?? ""
        let texts = wrappingLabels.map { $0.accessibilityValue() ?? $0.stringValue }
        let actions = buttons.compactMap { button in
            button.accessibilityLabel().map { label in
                "\(label) frame=\(NSStringFromRect(button.convert(button.bounds, to: nil)))"
            }
        }
        let identity = review.draft.map { ["draft=\($0.id)"] } ?? []
        return ([heading] + texts + actions + identity).joined(separator: " | ")
    }
#endif

    override func scrollWheel(with event: NSEvent) { scroll(event) }

    @discardableResult
    private func append(_ text: String, color: NSColor, font: NSFont) -> NSTextField {
        let field = NSTextField(wrappingLabelWithString: text)
        field.textColor = color
        field.font = font
        field.isSelectable = true
        stack.addArrangedSubview(field)
        wrappingLabels.append(field)
        return field
    }

    private func appendCommentBody(_ text: String) {
        let body = append(text, color: .labelColor, font: .systemFont(ofSize: 13))
        if let formatted = try? AttributedString(
            markdown: text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        ) {
            body.attributedStringValue = NSAttributedString(formatted)
        }
    }

    func measure(width: CGFloat) -> CGFloat {
        let bodyWidth = max(1, width - 24)
        for label in wrappingLabels { label.preferredMaxLayoutWidth = bodyWidth }
        let height = ceil(stack.fittingSize.height)
        stack.frame = NSRect(x: 12, y: 12, width: bodyWidth, height: height)
        return height + 24
    }

    @objc private func openComment(_ sender: NSButton) {
        guard review.comments.indices.contains(sender.tag) else { return }
        openURL(review.comments[sender.tag].url)
    }

    @objc private func replyToThread() { act("reply") }
    @objc private func resolveThread() { act("resolve") }
    @objc private func removeDraft() { act("remove-inline-annotation") }

    @objc private func loadReplies() { loadMore() }
}
