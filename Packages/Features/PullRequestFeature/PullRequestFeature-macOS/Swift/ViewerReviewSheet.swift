import AppKit

/// Renders the Rust composer's fields and forwards edits and button actions.
@MainActor
final class ViewerReviewSheet: NSObject, NSTextViewDelegate {
    struct Model: Decodable, Equatable {
        struct Annotation: Decodable, Equatable {
            let id: String
            let context: String
            let body: String
        }

        let generation: UInt64
        let title: String
        let context: String?
        let body: String
        let formal: Bool
        let revision: String?
        let editor: Bool
        let editable: Bool
        let events: [Bool]
        let event: String
        let annotations: [Annotation]
        let submit: String
        let canSubmit: Bool
        let add: Bool
        let check: Bool
        let working: Bool
        let stale: Bool
        let useRevision: Bool
        let message: String?
    }

    private static let events = ["COMMENT", "APPROVE", "REQUEST_CHANGES"]
    let generation: UInt64
    private let panel = NSPanel(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: false)
    private weak var parent: NSWindow?
    private weak var previousFocus: NSResponder?
    private let emit: ([String: Any]) -> Void
    private let stack = NSStackView()
    private let caption = NSTextField(labelWithString: "")
    private let revision = NSTextField(labelWithString: "")
    private let message = NSTextField(wrappingLabelWithString: "")
    private let outcome = NSSegmentedControl(labels: ["Comment", "Approve", "Request changes"], trackingMode: .selectOne, target: nil, action: nil)
    private let editor = ReviewTextView()
    private let annotations = NSStackView()
    private let annotationScroll = NSScrollView()
    private var annotationEditors: [NSTextView] = []
    private var annotationIDs: [String] = []
    private var removeButtons: [NSButton] = []
    private let submit = NSButton()
    private let add = NSButton()
    private let check = NSButton()
    private let refresh = NSButton()
    private let useRevision = NSButton()
    private let cancel = NSButton()
    private var applied: Model?

    init(model: Model, parent: NSWindow, emit: @escaping ([String: Any]) -> Void) {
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
        button(cancel, "Cancel", #selector(dismiss))
        cancel.keyEquivalent = "\u{1b}"
        button(submit, model.submit, #selector(submitDraft))
        submit.keyEquivalent = "\r"
        submit.keyEquivalentModifierMask = [.command]
        submit.bezelColor = .controlAccentColor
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
            header.heightAnchor.constraint(equalToConstant: 28),
        ])
        addFullWidth(header)
        caption.lineBreakMode = .byTruncatingMiddle
        caption.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        caption.textColor = .secondaryLabelColor
        addFullWidth(caption)
        revision.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        revision.textColor = .secondaryLabelColor
        stack.addArrangedSubview(revision)

        if model.formal {
            outcome.target = self
            outcome.action = #selector(changeOutcome)
            outcome.setAccessibilityLabel("Review outcome")
            stack.addArrangedSubview(outcome)
        }
        if model.editor {
            editor.placeholder = model.formal ? "Write a review summary" : "Write a comment"
            let input = editorScroll(editor, height: 168, label: model.formal ? "Review summary" : "Comment")
            addFullWidth(input)
            panel.initialFirstResponder = editor
            let hint = NSTextField(labelWithString: "Markdown supported")
            hint.textColor = .secondaryLabelColor
            hint.font = .systemFont(ofSize: 11)
            stack.addArrangedSubview(hint)
        }
        if model.formal {
            annotations.orientation = .vertical
            annotations.alignment = .leading
            annotations.spacing = 8
            annotations.translatesAutoresizingMaskIntoConstraints = false
            let document = ReviewAnnotationsView()
            document.addSubview(annotations)
            document.translatesAutoresizingMaskIntoConstraints = false
            annotationScroll.documentView = document
            annotationScroll.hasVerticalScroller = true
            annotationScroll.drawsBackground = false
            NSLayoutConstraint.activate([
                document.widthAnchor.constraint(equalTo: annotationScroll.contentView.widthAnchor),
                annotations.leadingAnchor.constraint(equalTo: document.leadingAnchor),
                annotations.trailingAnchor.constraint(equalTo: document.trailingAnchor, constant: -10),
                annotations.topAnchor.constraint(equalTo: document.topAnchor),
                annotations.bottomAnchor.constraint(equalTo: document.bottomAnchor),
                annotationScroll.heightAnchor.constraint(equalToConstant: 145),
            ])
            addFullWidth(annotationScroll)
        }

        button(add, "Add to review", #selector(addAnnotation))
        button(check, "Check on GitHub", #selector(checkReceipt))
        button(refresh, "Refresh revision", #selector(refreshRevision))
        button(useRevision, "Use current revision", #selector(adoptRevision))
        let actions = NSStackView(views: [add, check, refresh, useRevision])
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
        return "viewer review sheet number=\(panel.windowNumber) focused=\(focused) label=\(editorLabel) submit=\(submit.isEnabled) check=\(!check.isHidden) annotations=\(annotationIDs.count)"
    }
#endif

    func close(restoreFocus: Bool) {
        if parent?.attachedSheet === panel { parent?.endSheet(panel) }
        panel.orderOut(nil)
        if restoreFocus, let previousFocus { parent?.makeFirstResponder(previousFocus) }
    }

    func apply(_ model: Model) {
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
        outcome.selectedSegment = Self.events.firstIndex(of: model.event) ?? 0
        for index in Self.events.indices {
            outcome.setEnabled(model.editable && model.events.indices.contains(index) && model.events[index], forSegment: index)
        }
        applyAnnotations(model, previous: previous)
        submit.title = model.working ? "Working…" : model.submit
        submit.isHidden = model.submit.isEmpty
        submit.isEnabled = model.canSubmit
        add.isHidden = model.title != "Leave comment" || !model.editable
        add.isEnabled = model.add
        check.isHidden = !model.check
        refresh.isHidden = !model.stale
        useRevision.isHidden = !model.useRevision || !model.editable
        cancel.title = model.editable ? "Cancel" : "Close"
        message.stringValue = model.message ?? ""
        message.isHidden = model.message == nil
        panel.contentView?.layoutSubtreeIfNeeded()
        panel.setContentSize(NSSize(width: 580, height: stack.fittingSize.height + 32))
    }

    private func applyAnnotations(_ model: Model, previous: Model?) {
        let ids = model.annotations.map(\.id)
        if ids != annotationIDs {
            if annotationEditors.contains(where: { $0 === panel.firstResponder }) { panel.makeFirstResponder(editor) }
            for row in annotations.arrangedSubviews { row.removeFromSuperview() }
            annotationEditors.removeAll()
            removeButtons.removeAll()
            annotationIDs = ids
            for annotation in model.annotations {
                let label = annotation.context
                let context = NSTextField(labelWithString: label)
                context.lineBreakMode = .byTruncatingMiddle
                context.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
                let remove = NSButton()
                button(remove, "Remove", #selector(removeAnnotation(_:)))
                remove.setAccessibilityLabel("Remove annotation at \(label)")
                remove.identifier = NSUserInterfaceItemIdentifier(annotation.id)
                let header = NSStackView(views: [context, remove])
                annotations.addArrangedSubview(header)
                header.widthAnchor.constraint(equalTo: annotations.widthAnchor).isActive = true
                let edit = NSTextView()
                let input = editorScroll(edit, height: 58, label: "Annotation at \(label)")
                annotations.addArrangedSubview(input)
                input.widthAnchor.constraint(equalTo: annotations.widthAnchor).isActive = true
                annotationEditors.append(edit)
                removeButtons.append(remove)
            }
        }
        annotationScroll.isHidden = ids.isEmpty
        for (index, annotation) in model.annotations.enumerated() {
            let editor = annotationEditors[index]
            let previousBody = previous.flatMap { $0.annotations.indices.contains(index) ? $0.annotations[index].body : nil }
            if editor.string != annotation.body && (editor !== panel.firstResponder || editor.string == previousBody) {
                editor.string = annotation.body
            }
            editor.isEditable = model.editable
            removeButtons[index].isEnabled = model.editable
        }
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

    private func button(_ button: NSButton, _ title: String, _ action: Selector) {
        button.title = title
        button.target = self
        button.action = action
        button.bezelStyle = .rounded
    }

    func textDidChange(_ notification: Notification) {
        guard let changed = notification.object as? NSTextView else { return }
        if changed === editor {
            editor.needsDisplay = true
            emit(["kind": "edit", "body": editor.string])
        } else if let index = annotationEditors.firstIndex(where: { $0 === changed }) {
            emit(["kind": "edit-annotation", "id": annotationIDs[index], "body": changed.string])
        }
    }

    @objc private func dismiss() { emit(["kind": "dismiss"]) }
    @objc private func submitDraft() { emit(["kind": "submit"]) }
    @objc private func addAnnotation() { emit(["kind": "add-annotation"]) }
    @objc private func checkReceipt() { emit(["kind": "check"]) }
    @objc private func refreshRevision() { emit(["kind": "refresh"]) }
    @objc private func adoptRevision() { emit(["kind": "use-revision"]) }
    @objc private func removeAnnotation(_ sender: NSButton) {
        if let id = sender.identifier?.rawValue { emit(["kind": "remove-annotation", "id": id]) }
    }
    @objc private func changeOutcome() {
        if Self.events.indices.contains(outcome.selectedSegment) {
            emit(["kind": "event", "event": Self.events[outcome.selectedSegment]])
        }
    }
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
private final class ReviewTextView: NSTextView {
    var placeholder = ""

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        if string.isEmpty {
            (placeholder as NSString).draw(at: NSPoint(x: textContainerInset.width + 5, y: textContainerInset.height),
                                           withAttributes: [.font: font ?? NSFont.systemFont(ofSize: 13),
                                                            .foregroundColor: NSColor.placeholderTextColor])
        }
    }
}

private final class ReviewAnnotationsView: NSView {
    override var isFlipped: Bool { true }
}
