import AppKit

/// The formal review panel. Rust owns the draft, the outcome rules and the
/// pending comments; this sheet draws them and forwards each action.
@MainActor
final class ViewerFinishReviewSheet: NSObject, NSTextViewDelegate, ViewerSheet {
    private static let width: CGFloat = 640
    private static let margin: CGFloat = 20
    private static let editorHeight: CGFloat = 112

    let generation: UInt64
    private let panel = NSPanel(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: false)
    private weak var parent: NSWindow?
    private weak var previousFocus: NSResponder?
    private let emit: ([String: Any]) -> Void
    private let editor = ReviewTextView()
    private let content = NSStackView()
    private let choices = NSStackView()
    private var radios: [NSButton] = []
    private var details: [NSTextField] = []
    private let pending = NSStackView()
    private let pendingHeader = NSStackView()
    private let pendingCount = NSTextField(labelWithString: "")
    private lazy var pendingToggle = ViewerDisclosureButton(
        title: NSAttributedString(string: " Pending comments", attributes: [
            .font: NSFont.systemFont(ofSize: 13, weight: .semibold), .foregroundColor: NSColor.labelColor
        ]),
        expanded: true, label: "Pending comments", target: self, action: #selector(togglePending)
    )
    private var showsPending = true
    private var collapsed: Set<String> = []
    private let message = NSTextField(wrappingLabelWithString: "")
    private let notice = NSStackView()
    private lazy var check = ViewerBoxButton("Check on GitHub", target: self, action: #selector(checkReceipt))
    private lazy var refresh = ViewerBoxButton("Refresh revision", target: self, action: #selector(refreshRevision))
    private lazy var useRevision = ViewerBoxButton("Use current revision", target: self, action: #selector(adoptRevision))
    private lazy var discard = ViewerBoxButton("Discard review", style: .danger, target: self, action: #selector(askToDiscard))
    private lazy var cancel = ViewerBoxButton("Cancel", target: self, action: #selector(dismiss))
    private lazy var submit = ViewerBoxButton("Submit review", style: .primary, target: self, action: #selector(submitReview))
    private let scroll = NSScrollView()
    private let chrome = NSStackView()
    private var applied: ViewerSheetModel?

    init(model: ViewerSheetModel, parent: NSWindow, emit: @escaping ([String: Any]) -> Void) {
        generation = model.generation
        self.parent = parent
        previousFocus = parent.firstResponder
        self.emit = emit
        super.init()
        panel.title = model.title
        panel.titleVisibility = .hidden
        panel.isReleasedWhenClosed = false
        panel.autorecalculatesKeyViewLoop = true
        panel.contentView = ViewerSurface(fill: ViewerColors.card)
        buildContent()
        buildChrome(title: model.title)
        apply(model)
        parent.beginSheet(panel)
        panel.makeFirstResponder(editor)
    }

    // MARK: Layout

    private func buildChrome(title: String) {
        guard let root = panel.contentView else { return }
        let heading = NSTextField(labelWithString: title)
        heading.font = .systemFont(ofSize: 14, weight: .semibold)
        heading.setAccessibilityRole(.staticText)
        let close = NSButton(title: "", target: self, action: #selector(dismiss))
        close.isBordered = false
        close.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: nil)
        close.contentTintColor = ViewerColors.secondary
        close.toolTip = "Close"
        close.setAccessibilityLabel("Close")
        close.widthAnchor.constraint(equalToConstant: 28).isActive = true
        close.heightAnchor.constraint(equalToConstant: 28).isActive = true
        let header = NSStackView(views: [heading, spacer(), close])
        header.edgeInsets = NSEdgeInsets(top: 10, left: Self.margin, bottom: 10, right: 14)

        message.font = .systemFont(ofSize: 12)
        message.preferredMaxLayoutWidth = Self.width - 2 * Self.margin
        notice.orientation = .vertical
        notice.alignment = .leading
        notice.spacing = 8
        notice.edgeInsets = NSEdgeInsets(top: 10, left: Self.margin, bottom: 2, right: Self.margin)
        notice.addArrangedSubview(message)
        notice.addArrangedSubview(NSStackView(views: [check, refresh, useRevision]))

        cancel.keyEquivalent = "\u{1b}"
        submit.keyEquivalent = "\r"
        submit.keyEquivalentModifierMask = [.command]
        submit.hint = "⌘⏎"
        let footer = NSStackView(views: [discard, spacer(), cancel, submit])
        footer.edgeInsets = NSEdgeInsets(top: 12, left: Self.margin, bottom: 14, right: Self.margin)

        chrome.orientation = .vertical
        chrome.alignment = .leading
        chrome.spacing = 0
        chrome.translatesAutoresizingMaskIntoConstraints = false
        for view in [header, ViewerSurface.hairline(), scroll, ViewerSurface.hairline(), notice, footer] {
            chrome.addArrangedSubview(view)
            view.widthAnchor.constraint(equalTo: chrome.widthAnchor).isActive = true
        }
        root.addSubview(chrome)
        NSLayoutConstraint.activate([
            chrome.topAnchor.constraint(equalTo: root.topAnchor),
            chrome.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            chrome.widthAnchor.constraint(equalToConstant: Self.width),
        ])
    }

    private func buildContent() {
        for (stack, spacing) in [(content, 14), (choices, 3), (pending, 10)] as [(NSStackView, CGFloat)] {
            stack.orientation = .vertical
            stack.alignment = .leading
            stack.spacing = spacing
        }
        addFullWidth(editorBox())
        choices.setAccessibilityElement(true)
        choices.setAccessibilityRole(.radioGroup)
        choices.setAccessibilityLabel("Review outcome")
        addFullWidth(choices)

        pendingToggle.imagePosition = .imageLeading
        pendingCount.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        pendingCount.setAccessibilityElement(false)
        let pill = ViewerSurface(fill: ViewerColors.border.withAlphaComponent(0.6), radius: 9)
        pendingCount.translatesAutoresizingMaskIntoConstraints = false
        pill.addSubview(pendingCount)
        let hug = pill.widthAnchor.constraint(equalToConstant: 18)
        hug.priority = .defaultLow
        NSLayoutConstraint.activate([
            pill.heightAnchor.constraint(equalToConstant: 18),
            pill.widthAnchor.constraint(greaterThanOrEqualToConstant: 18),
            hug,
            pendingCount.centerYAnchor.constraint(equalTo: pill.centerYAnchor),
            pendingCount.centerXAnchor.constraint(equalTo: pill.centerXAnchor),
            pill.widthAnchor.constraint(greaterThanOrEqualTo: pendingCount.widthAnchor, constant: 10),
        ])
        for view in [pendingToggle, pill] { pendingHeader.addArrangedSubview(view) }
        content.addArrangedSubview(pendingHeader)
        addFullWidth(pending)

        let document = ReviewContentView()
        document.translatesAutoresizingMaskIntoConstraints = false
        content.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(content)
        scroll.documentView = document
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = false
        NSLayoutConstraint.activate([
            document.widthAnchor.constraint(equalTo: scroll.contentView.widthAnchor),
            document.topAnchor.constraint(equalTo: scroll.contentView.topAnchor),
            document.leadingAnchor.constraint(equalTo: scroll.contentView.leadingAnchor),
            content.topAnchor.constraint(equalTo: document.topAnchor, constant: 16),
            content.bottomAnchor.constraint(equalTo: document.bottomAnchor, constant: -16),
            content.leadingAnchor.constraint(equalTo: document.leadingAnchor, constant: Self.margin),
            content.widthAnchor.constraint(equalToConstant: Self.width - 2 * Self.margin),
        ])
    }

    private func editorBox() -> NSView {
        editor.placeholder = "Leave a comment"
        editor.isRichText = false
        editor.allowsUndo = true
        editor.isAutomaticQuoteSubstitutionEnabled = false
        editor.isAutomaticDashSubstitutionEnabled = false
        editor.isVerticallyResizable = true
        editor.autoresizingMask = [.width]
        editor.textContainer?.widthTracksTextView = true
        editor.font = .systemFont(ofSize: 13)
        editor.textContainerInset = NSSize(width: 6, height: 9)
        editor.drawsBackground = false
        editor.delegate = self
        editor.setAccessibilityLabel("Leave a comment")
        let input = NSScrollView()
        input.drawsBackground = false
        input.hasVerticalScroller = true
        input.autohidesScrollers = true
        input.documentView = editor
        input.translatesAutoresizingMaskIntoConstraints = false
        let box = ReviewEditorBox(editor: editor)
        box.addSubview(input)
        NSLayoutConstraint.activate([
            box.heightAnchor.constraint(equalToConstant: Self.editorHeight),
            input.topAnchor.constraint(equalTo: box.topAnchor, constant: 2),
            input.bottomAnchor.constraint(equalTo: box.bottomAnchor, constant: -2),
            input.leadingAnchor.constraint(equalTo: box.leadingAnchor, constant: 2),
            input.trailingAnchor.constraint(equalTo: box.trailingAnchor, constant: -2),
        ])
        return box
    }

    private func addFullWidth(_ view: NSView) {
        content.addArrangedSubview(view)
        view.widthAnchor.constraint(equalTo: content.widthAnchor).isActive = true
    }

    private func spacer() -> NSView {
        let view = NSView()
        view.setContentHuggingPriority(.init(1), for: .horizontal)
        return view
    }

    // MARK: State

    func apply(_ model: ViewerSheetModel) {
        guard model != applied, let review = model.review else { return }
        let previous = applied
        applied = model
        if editor.string != model.body && (editor !== panel.firstResponder || editor.string == previous?.body) {
            editor.string = model.body
            editor.needsDisplay = true
        }
        editor.isEditable = model.editable
        applyChoices(review, editable: model.editable)
        if review.pending != previous?.review?.pending { applyPending(review.pending) }
        discard.isHidden = !review.canDiscard
        submit.title = model.working ? "Submitting…" : model.submit
        submit.isEnabled = model.canSubmit
        cancel.title = model.editable ? "Cancel" : "Close"
        cancel.setAccessibilityLabel(cancel.title)
        message.stringValue = model.message ?? ""
        message.textColor = model.message == nil ? .labelColor : ViewerColors.warning
        check.isHidden = !model.check
        refresh.isHidden = !model.stale
        useRevision.isHidden = !model.useRevision || !model.editable
        notice.isHidden = model.message == nil && check.isHidden && refresh.isHidden && useRevision.isHidden
        resize()
    }

    private func applyChoices(_ review: ViewerSheetModel.Review, editable: Bool) {
        if radios.count != review.choices.count {
            for (index, choice) in review.choices.enumerated() {
                let radio = NSButton(radioButtonWithTitle: choice.title, target: self, action: #selector(chooseOutcome(_:)))
                radio.font = .systemFont(ofSize: 13, weight: .semibold)
                radio.tag = index
                let detail = NSTextField(wrappingLabelWithString: "")
                detail.font = .systemFont(ofSize: 12)
                detail.textColor = ViewerColors.secondary
                detail.preferredMaxLayoutWidth = Self.width - 2 * Self.margin - 22
                detail.setAccessibilityElement(false)
                let indented = NSStackView(views: [detail])
                indented.edgeInsets = NSEdgeInsets(top: 0, left: 22, bottom: 0, right: 0)
                choices.addArrangedSubview(radio)
                choices.addArrangedSubview(indented)
                choices.setCustomSpacing(10, after: indented)
                radios.append(radio)
                details.append(detail)
            }
        }
        for (index, choice) in review.choices.enumerated() {
            radios[index].state = choice.event == review.event ? .on : .off
            radios[index].isEnabled = editable && choice.enabled
            radios[index].setAccessibilityHelp(choice.detail)
            details[index].stringValue = choice.detail
        }
    }

    private func applyPending(_ items: [ViewerPendingComment]) {
        if let responder = panel.firstResponder as? NSView, responder.isDescendant(of: pending) {
            panel.makeFirstResponder(editor)
        }
        for view in pending.arrangedSubviews { view.removeFromSuperview() }
        for item in items {
            let id = item.comment.id
            let view = ViewerPendingCommentView(
                item: item, expanded: !collapsed.contains(id),
                toggled: { [weak self] expanded in
                    guard let self else { return }
                    if expanded { collapsed.remove(id) } else { collapsed.insert(id) }
                    resize()
                },
                delete: { [weak self] in self?.emit(["kind": "remove-annotation", "id": id]) }
            )
            pending.addArrangedSubview(view)
            view.widthAnchor.constraint(equalTo: pending.widthAnchor).isActive = true
            view.wrap(width: Self.width - 2 * Self.margin)
        }
        pendingCount.stringValue = "\(items.count)"
        pendingToggle.setAccessibilityLabel("Pending comments, \(items.count)")
        pendingHeader.isHidden = items.isEmpty
        pending.isHidden = items.isEmpty || !showsPending
    }

    /// Fits the content up to the height of the viewer window, then scrolls.
    private func resize() {
        content.layoutSubtreeIfNeeded()
        let wanted = ceil(content.fittingSize.height) + 32
        let limit = max(260, (parent?.frame.height ?? 720) - 260)
        scrollHeight.constant = min(wanted, limit)
        scrollHeight.isActive = true
        chrome.layoutSubtreeIfNeeded()
        panel.setContentSize(NSSize(width: Self.width, height: ceil(chrome.fittingSize.height)))
    }

    private lazy var scrollHeight = scroll.heightAnchor.constraint(equalToConstant: 0)

    func close(restoreFocus: Bool) {
        if let sheet = panel.attachedSheet { panel.endSheet(sheet, returnCode: .cancel) }
        if parent?.attachedSheet === panel { parent?.endSheet(panel) }
        panel.orderOut(nil)
        if restoreFocus, let previousFocus { parent?.makeFirstResponder(previousFocus) }
    }

    // MARK: Actions

    func textDidChange(_ notification: Notification) {
        editor.needsDisplay = true
        emit(["kind": "edit", "body": editor.string])
    }

    @objc private func togglePending() {
        showsPending.toggle()
        pendingToggle.setExpanded(showsPending)
        pending.isHidden = !showsPending
        resize()
    }

    @objc private func chooseOutcome(_ sender: NSButton) {
        guard let review = applied?.review, review.choices.indices.contains(sender.tag) else { return }
        emit(["kind": "event", "event": review.choices[sender.tag].event])
    }

    @objc private func askToDiscard() {
        let count = applied?.review?.pending.count ?? 0
        let comments = count == 0 ? "Your review comment" : count == 1 ? "Your review and 1 pending comment"
            : "Your review and \(count) pending comments"
        ViewerCommentActions.confirm(
            title: "Discard this review?",
            detail: "\(comments) will be deleted. Nothing has been sent to GitHub, and you can’t undo this.",
            action: "Discard review", in: panel
        ) { [weak self] in self?.emit(["kind": "discard"]) }
    }

    @objc private func dismiss() { emit(["kind": "dismiss"]) }
    @objc private func submitReview() { emit(["kind": "submit"]) }
    @objc private func checkReceipt() { emit(["kind": "check"]) }
    @objc private func refreshRevision() { emit(["kind": "refresh"]) }
    @objc private func adoptRevision() { emit(["kind": "use-revision"]) }

#if FRONTEND_RENDER_FIXTURE
    var fixtureReport: String {
        let outcomes = radios.map { "\($0.title)=\($0.state == .on)/\($0.isEnabled)" }.joined(separator: ",")
        return "viewer review sheet number=\(panel.windowNumber) focused=\(panel.firstResponder === editor) "
            + "label=\(editor.accessibilityLabel() ?? "") submit=\(submit.isEnabled) check=\(!check.isHidden) "
            + "discard=\(!discard.isHidden) pending=\(pendingCount.stringValue) outcomes=\(outcomes)"
    }

    func fixtureDiscard() { askToDiscard() }
#endif
}

private final class ReviewContentView: NSView {
    override var isFlipped: Bool { true }
}

/// The editor's border turns blue while the editor has focus.
@MainActor
private final class ReviewEditorBox: NSView {
    private weak var editor: ReviewTextView?

    init(editor: ReviewTextView) {
        self.editor = editor
        super.init(frame: .zero)
        editor.focusChanged = { [weak self] in self?.needsDisplay = true }
    }

    required init?(coder: NSCoder) { nil }

    override func draw(_ dirtyRect: NSRect) {
        let focused = editor.map { $0.window?.firstResponder === $0 } == true
        let box = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: 6, yRadius: 6)
        box.lineWidth = focused ? 2 : 1
        ViewerColors.inset.setFill()
        box.fill()
        (focused ? ViewerColors.accent : ViewerColors.border).setStroke()
        box.stroke()
    }
}
