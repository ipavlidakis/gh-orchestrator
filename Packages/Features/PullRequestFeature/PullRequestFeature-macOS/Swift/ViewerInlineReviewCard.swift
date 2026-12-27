import AppKit

struct ViewerInlineReview: Decodable, Equatable {
    let id: String
    let threadId: String?
    let path: String
    let heading: String
    let location: String
    let status: String?
    let label: String
    let comments: [ViewerComment]
    let hasMore: Bool
    let canReply: Bool
    let canResolve: Bool
    let isResolved: Bool
    let loading: Bool
    let error: String?
    let isPending: Bool
}

/// A native overlay for a mounted Pierre annotation slot. The payload supplies
/// its scope, text, line context and paging state.
@MainActor
final class ViewerInlineReviewCard: ViewerSurface {
    enum Action { case toggle, open(String), loadMore, reply, resolve, delete(String) }

    let review: ViewerInlineReview
    let fileLevel: Bool
    let expanded: Bool
    private let stack = NSStackView()
    private lazy var stackWidth = stack.widthAnchor.constraint(equalToConstant: 0)
    private var comments: [ViewerCommentView] = []
    private var notes: [NSTextField] = []
    private var buttons: [NSButton] = []
    private let act: (Action) -> Void
    private let scroll: (NSEvent) -> Void
    var keyboardButtons: [NSButton] { buttons.filter(\.isEnabled) }

    init(review: ViewerInlineReview, fileLevel: Bool, expanded: Bool,
         act: @escaping (Action) -> Void, scroll: @escaping (NSEvent) -> Void) {
        self.review = review
        self.fileLevel = fileLevel
        self.expanded = expanded
        self.act = act
        self.scroll = scroll
        super.init(fill: ViewerColors.card, border: ViewerColors.border, radius: 6)
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(review.label)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 0
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stackWidth,
        ])
        addHeader()
        guard expanded else { return }
        add(ViewerSurface.hairline())
        addComments()
        if review.canReply {
            let reply = ViewerBoxButton("Write a reply", style: .field, target: self, action: #selector(replyToThread))
            reply.identifier = .init("reply")
            reply.setAccessibilityHelp("Opens the reply editor")
            buttons.append(reply)
            addStrip(reply, fill: ViewerColors.inset, fillsWidth: true)
        }
        if review.canResolve {
            let title = review.isResolved ? "Reopen comment" : "Resolve comment"
            let resolve = ViewerBoxButton(title, target: self, action: #selector(resolveThread))
            resolve.identifier = .init("resolve")
            buttons.append(resolve)
            add(ViewerSurface.hairline())
            addStrip(resolve, fill: nil, fillsWidth: false)
        }
    }

    required init?(coder: NSCoder) { nil }

    private func add(_ view: NSView) {
        view.translatesAutoresizingMaskIntoConstraints = false
        stack.addArrangedSubview(view)
        view.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
    }

    private func addHeader() {
        let title = NSMutableAttributedString(string: " \(review.heading) ", attributes: [
            .font: NSFont.systemFont(ofSize: 12), .foregroundColor: ViewerColors.secondary
        ])
        title.append(NSAttributedString(string: review.location, attributes: [
            .font: NSFont.systemFont(ofSize: 12, weight: .semibold), .foregroundColor: NSColor.labelColor
        ]))
        let toggle = ViewerDisclosureButton(title: title, expanded: expanded, label: review.label,
                                            target: self, action: #selector(toggleCard))
        toggle.identifier = .init("toggle")
        toggle.setContentHuggingPriority(.init(1), for: .horizontal)
        toggle.heightAnchor.constraint(equalToConstant: 32).isActive = true
        buttons.append(toggle)
        let row = NSStackView(views: [toggle] + [review.status].compactMap { $0 }.map(ViewerPill.init))
        row.edgeInsets = NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10)
        add(row)
    }

    private func addComments() {
        let body = NSStackView()
        body.orientation = .vertical
        body.alignment = .leading
        body.spacing = 14
        body.edgeInsets = NSEdgeInsets(top: 10, left: 12, bottom: 12, right: 12)
        add(body)
        if fileLevel && !review.location.isEmpty {
            body.addArrangedSubview(note("The original line is outside the available diff."))
        }
        for comment in review.comments {
            let view = ViewerCommentView(
                comment: comment,
                open: { [weak self] in self?.act(.open($0)) },
                delete: { [weak self] in self?.act(.delete(comment.id)) }
            )
            comments.append(view)
            buttons += view.buttons
            body.addArrangedSubview(view)
            view.widthAnchor.constraint(equalTo: body.widthAnchor, constant: -24).isActive = true
        }
        if review.hasMore || review.error != nil || review.loading {
            let more = NSButton(
                title: review.loading ? "Loading replies…" : review.error == nil ? "Load more replies" : "Retry replies",
                target: self, action: #selector(loadReplies)
            )
            more.identifier = .init("replies")
            more.isEnabled = !review.loading
            more.controlSize = .small
            buttons.append(more)
            body.addArrangedSubview(more)
        }
        if let error = review.error { body.addArrangedSubview(note(error)) }
    }

    private func note(_ text: String) -> NSTextField {
        let field = NSTextField(wrappingLabelWithString: text)
        field.font = .systemFont(ofSize: 11)
        field.textColor = ViewerColors.secondary
        notes.append(field)
        return field
    }

    private func addStrip(_ control: NSView, fill: NSColor?, fillsWidth: Bool) {
        let strip = ViewerSurface(fill: fill)
        control.translatesAutoresizingMaskIntoConstraints = false
        strip.addSubview(control)
        let trailing = strip.trailingAnchor
        NSLayoutConstraint.activate([
            control.leadingAnchor.constraint(equalTo: strip.leadingAnchor, constant: 8),
            fillsWidth ? control.trailingAnchor.constraint(equalTo: trailing, constant: -8)
                : control.trailingAnchor.constraint(lessThanOrEqualTo: trailing, constant: -8),
            control.topAnchor.constraint(equalTo: strip.topAnchor, constant: 8),
            control.bottomAnchor.constraint(equalTo: strip.bottomAnchor, constant: -8),
        ])
        add(strip)
    }

    override func scrollWheel(with event: NSEvent) { scroll(event) }

    func measure(width: CGFloat) -> CGFloat {
        for comment in comments { comment.wrap(width: width - 24) }
        for note in notes { note.preferredMaxLayoutWidth = max(1, width - 24) }
        stackWidth.constant = width
        return ceil(stack.fittingSize.height)
    }

    @objc private func toggleCard() { act(.toggle) }
    @objc private func replyToThread() { act(.reply) }
    @objc private func resolveThread() { act(.resolve) }
    @objc private func loadReplies() { act(.loadMore) }

#if FRONTEND_RENDER_FIXTURE
    func fixtureComment(_ id: String) -> ViewerCommentView? { comments.first { $0.fixtureID == id } }

    var fixtureAccessibility: String {
        let actions = buttons.compactMap { button in
            button.accessibilityLabel().map { "\($0) frame=\(NSStringFromRect(button.convert(button.bounds, to: nil)))" }
        }
        return ([review.label, "expanded=\(expanded)"] + comments.map(\.fixtureReport) + actions).joined(separator: " | ")
    }
#endif
}
