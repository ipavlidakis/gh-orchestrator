import AppKit

struct ViewerSheetModel: Decodable, Equatable {
    struct Review: Decodable, Equatable {
        struct Choice: Decodable, Equatable {
            let event: String
            let title: String
            let detail: String
            let enabled: Bool
        }

        let event: String
        let choices: [Choice]
        let pending: [ViewerPendingComment]
        let canDiscard: Bool
    }

    let generation: UInt64
    let title: String
    let context: String?
    let body: String
    let review: Review?
    let revision: String?
    let editor: Bool
    let editable: Bool
    let submit: String
    let canSubmit: Bool
    let add: Bool
    let check: Bool
    let working: Bool
    let stale: Bool
    let useRevision: Bool
    let message: String?
}

@MainActor
protocol ViewerSheet: AnyObject {
    var generation: UInt64 { get }
    func apply(_ model: ViewerSheetModel)
    func close(restoreFocus: Bool)
#if FRONTEND_RENDER_FIXTURE
    var fixtureReport: String { get }
#endif
}

/// Renders the Rust reply and line composers and forwards edits and button actions.
@MainActor
final class ViewerReviewSheet: NSObject, NSTextViewDelegate, ViewerSheet {
    let generation: UInt64
    private let panel = NSPanel(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: false)
    private weak var parent: NSWindow?
    private weak var previousFocus: NSResponder?
    private let emit: ([String: Any]) -> Void
    private let stack = NSStackView()
    private let caption = NSTextField(labelWithString: "")
    private let revision = NSTextField(labelWithString: "")
    private let message = NSTextField(wrappingLabelWithString: "")
    private let editor = ReviewTextView()
    private lazy var submit = ViewerBoxButton("", style: .primary, target: self, action: #selector(submitDraft))
    private lazy var add = ViewerBoxButton("Add to review", target: self, action: #selector(addAnnotation))
    private lazy var check = ViewerBoxButton("Check on GitHub", target: self, action: #selector(checkReceipt))
    private lazy var cancel = ViewerBoxButton("Cancel", target: self, action: #selector(dismiss))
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
        let material = NSVisualEffectView()
        material.material = .sheet
        material.blendingMode = .behindWindow
        panel.contentView = material
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 12
        stack.translatesAutoresizingMaskIntoConstraints = false
        material.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: material.leadingAnchor, constant: 20),
            stack.trailingAnchor.constraint(equalTo: material.trailingAnchor, constant: -20),
            stack.topAnchor.constraint(equalTo: material.topAnchor, constant: 14),
            stack.bottomAnchor.constraint(equalTo: material.bottomAnchor, constant: -18),
            stack.widthAnchor.constraint(equalToConstant: 540),
        ])

        let title = NSTextField(labelWithString: model.title)
        title.font = .systemFont(ofSize: 14, weight: .semibold)
        cancel.keyEquivalent = "\u{1b}"
        submit.keyEquivalent = "\r"
        // Return adds a line while a comment editor has focus.
        submit.keyEquivalentModifierMask = model.editor ? [.command] : []
        submit.hint = model.editor ? "⌘⏎" : "⏎"
        let header = NSView()
        for control in [cancel, title, submit] {
            control.translatesAutoresizingMaskIntoConstraints = false
            header.addSubview(control)
            control.centerYAnchor.constraint(equalTo: header.centerYAnchor).isActive = true
        }
        NSLayoutConstraint.activate([
            cancel.leadingAnchor.constraint(equalTo: header.leadingAnchor),
            title.centerXAnchor.constraint(equalTo: header.centerXAnchor),
            submit.trailingAnchor.constraint(equalTo: header.trailingAnchor),
            header.heightAnchor.constraint(equalToConstant: 30),
        ])
        addFullWidth(header)
        caption.lineBreakMode = .byTruncatingMiddle
        caption.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        caption.textColor = .secondaryLabelColor
        addFullWidth(caption)
        revision.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        revision.textColor = .secondaryLabelColor
        stack.addArrangedSubview(revision)

        if model.editor {
            editor.placeholder = "Write a comment"
            let input = editorScroll(editor, height: 168, label: "Comment")
            addFullWidth(input)
            panel.initialFirstResponder = editor
            let hint = NSTextField(labelWithString: "Markdown supported")
            hint.textColor = .secondaryLabelColor
            hint.font = .systemFont(ofSize: 11)
            stack.addArrangedSubview(hint)
        }

        let actions = NSStackView(views: [add, check])
        stack.addArrangedSubview(actions)
        message.font = .systemFont(ofSize: 12)
        message.textColor = .secondaryLabelColor
        message.preferredMaxLayoutWidth = 540
        addFullWidth(message)
        apply(model)
        parent.beginSheet(panel)
        if model.editor { panel.makeFirstResponder(editor) }
    }

#if FRONTEND_RENDER_FIXTURE
    var fixtureReport: String {
        let focused = panel.firstResponder === editor
        let editorLabel = editor.accessibilityLabel() ?? ""
        return "viewer review sheet number=\(panel.windowNumber) focused=\(focused) label=\(editorLabel) submit=\(submit.isEnabled) check=\(!check.isHidden)"
    }
#endif

    func close(restoreFocus: Bool) {
        if parent?.attachedSheet === panel { parent?.endSheet(panel) }
        panel.orderOut(nil)
        if restoreFocus, let previousFocus { parent?.makeFirstResponder(previousFocus) }
    }

    func apply(_ model: ViewerSheetModel) {
        guard model != applied else { return }
        let previous = applied
        applied = model
        caption.stringValue = model.context ?? ""
        caption.isHidden = model.context == nil
        revision.stringValue = model.revision ?? ""
        revision.isHidden = model.revision == nil
        if editor.string != model.body && (editor !== panel.firstResponder || editor.string == previous?.body) {
            editor.string = model.body
        }
        editor.isEditable = model.editable
        submit.title = model.working ? "Working…" : model.submit
        submit.setAccessibilityLabel(submit.title)
        submit.isHidden = model.submit.isEmpty
        submit.isEnabled = model.canSubmit
        add.isHidden = model.title != "Leave comment" || !model.editable
        add.isEnabled = model.add
        check.isHidden = !model.check
        cancel.title = model.editable ? "Cancel" : "Close"
        cancel.setAccessibilityLabel(cancel.title)
        message.stringValue = model.message ?? ""
        message.isHidden = model.message == nil
        panel.contentView?.layoutSubtreeIfNeeded()
        panel.setContentSize(NSSize(width: 580, height: stack.fittingSize.height + 32))
    }

    private func addFullWidth(_ view: NSView) {
        stack.addArrangedSubview(view)
        view.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
    }

    private func editorScroll(_ text: NSTextView, height: CGFloat, label: String) -> NSScrollView {
        text.isRichText = false
        text.isAutomaticQuoteSubstitutionEnabled = false
        text.isAutomaticDashSubstitutionEnabled = false
        text.isVerticallyResizable = true
        text.font = .systemFont(ofSize: 13)
        text.textContainerInset = NSSize(width: 6, height: 8)
        text.textContainer?.widthTracksTextView = true
        text.autoresizingMask = [.width]
        text.delegate = self
        text.setAccessibilityLabel(label)
        let scroll = NSScrollView()
        scroll.borderType = .bezelBorder
        scroll.hasVerticalScroller = true
        scroll.documentView = text
        scroll.heightAnchor.constraint(equalToConstant: height).isActive = true
        return scroll
    }

    func textDidChange(_ notification: Notification) {
        guard let changed = notification.object as? NSTextView else { return }
        guard changed === editor else { return }
        editor.needsDisplay = true
        emit(["kind": "edit", "body": editor.string])
    }

    @objc private func dismiss() { emit(["kind": "dismiss"]) }
    @objc private func submitDraft() { emit(["kind": "submit"]) }
    @objc private func addAnnotation() { emit(["kind": "add-annotation"]) }
    @objc private func checkReceipt() { emit(["kind": "check"]) }
}

/// The two endpoint coordinates emitted by Pierre. Swift maps the renderer's
/// side names into the wire values and keeps the selected range on a line click.
struct ViewerLineSelection {
    let path: String
    let start: Int
    let end: Int
    let startSide: String
    let endSide: String

    init?(range: [String: Any]) {
        guard let path = range["path"] as? String, let first = range["start"] as? Int,
              let last = range["end"] as? Int, first > 0, last > 0 else { return nil }
        self.path = path
        startSide = range["side"] as? String == "deletions" ? "LEFT" : "RIGHT"
        endSide = (range["endSide"] as? String).map { $0 == "deletions" ? "LEFT" : "RIGHT" } ?? startSide
        start = startSide == endSide ? min(first, last) : first
        end = startSide == endSide ? max(first, last) : last
    }

    init?(hover: [String: Any]) {
        guard let path = hover["path"] as? String, let line = hover["line"] as? Int, line > 0,
              let side = hover["side"] as? String, side == "LEFT" || side == "RIGHT" else { return nil }
        self.path = path
        start = line
        end = line
        startSide = side
        endSide = side
    }

    func includes(_ line: Self) -> Bool {
        guard path == line.path else { return false }
        if startSide == endSide {
            return line.startSide == startSide && (start...end).contains(line.start)
        }
        return line.startSide == startSide ? line.start >= start : line.start <= end
    }

    var payload: [String: Any] {
        ["path": path, "start": start, "end": end, "startSide": startSide, "endSide": endSide]
    }
}

@MainActor
final class ReviewTextView: NSTextView {
    var placeholder = ""
    var focusChanged: (() -> Void)?

    // The window changes its first responder after these return.
    override func becomeFirstResponder() -> Bool {
        DispatchQueue.main.async { [weak self] in self?.focusChanged?() }
        return super.becomeFirstResponder()
    }

    override func resignFirstResponder() -> Bool {
        DispatchQueue.main.async { [weak self] in self?.focusChanged?() }
        return super.resignFirstResponder()
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        if string.isEmpty {
            (placeholder as NSString).draw(at: NSPoint(x: textContainerInset.width + 5, y: textContainerInset.height),
                                           withAttributes: [.font: font ?? NSFont.systemFont(ofSize: 13),
                                                            .foregroundColor: NSColor.placeholderTextColor])
        }
    }
}
