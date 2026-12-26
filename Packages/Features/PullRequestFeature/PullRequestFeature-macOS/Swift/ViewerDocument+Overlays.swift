import AppKit
import WebKit

extension ViewerDocument {
    func updateInlineReviews(_ slots: [[String: Any]]) {
        var visible = Set<String>()
        for slot in slots.prefix(128) {
            guard let id = slot["id"] as? String, let path = slot["path"] as? String,
                  let review = inlineReviews[id], path == review.path,
                  let x = slot["x"] as? Double, x.isFinite,
                  let y = slot["y"] as? Double, y.isFinite,
                  let width = slot["width"] as? Double, width.isFinite, width > 0, width < 20_000,
                  let height = slot["height"] as? Double, height.isFinite, height > 0, height <= 100_000 else { continue }
            let rect = NSRect(x: x, y: container.bounds.height - y - height, width: width, height: height)
            guard rect.intersects(container.bounds) else { continue }
            visible.insert(id)
            let fileLevel = slot["fileLevel"] as? Bool == true
            let card: ViewerInlineReviewCard
            if let mounted = inlineCards[id], mounted.review == review, mounted.fileLevel == fileLevel {
                card = mounted
            } else {
                let previous = inlineCards.removeValue(forKey: id)
                let priorFocus = previous?.keyboardButtons.first(where: { $0 === container.window?.firstResponder })?.tag
                previous?.removeFromSuperview()
                card = ViewerInlineReviewCard(
                    review: review, fileLevel: fileLevel,
                    openURL: { [weak self] raw in
                        guard let self, inlineReviews[id] == review, let url = Self.safeURL(raw) else { return }
                        emit(["kind": "browser", "url": url])
                    },
                    loadMore: { [weak self] in
                        guard let self, inlineReviews[id] == review, let thread = review.threadId else { return }
                        emit(["kind": "file-replies", "id": thread])
                    },
                    act: { [weak self] action in
                        guard let self, inlineReviews[id] == review else { return }
                        if action == "remove-inline-annotation", let draft = review.draft, draft.canRemove {
                            emit(["kind": action, "id": draft.id])
                        } else if let thread = review.threadId {
                            emit(["kind": action, "id": thread])
                        }
                    },
                    scroll: { [weak self] event in self?.web.scrollWheel(with: event) }
                )
                container.addSubview(card, positioned: .above, relativeTo: web)
                inlineCards[id] = card
                if let priorFocus {
                    if let control = card.keyboardButtons.first(where: { $0.tag == priorFocus }) ?? card.keyboardButtons.first {
                        container.window?.makeFirstResponder(control)
                    } else {
                        _ = focusWeb(backwards: false)
                    }
                }
            }
            let cardWidth = min(rect.width, container.bounds.width / 2)
            guard cardWidth > 24 else { continue }
            let measured = card.measure(width: cardWidth)
            card.frame = NSRect(x: rect.minX, y: rect.maxY - measured, width: cardWidth, height: measured)
            if measured.isFinite, measured <= 100_000, inlineHeights[id] != measured {
                inlineHeights[id] = measured
                call("window.prDiff.setThreadHeight(id, height)", args: ["id": id, "height": measured])
            }
        }
        for id in Set(inlineCards.keys).subtracting(visible) {
            guard let card = inlineCards.removeValue(forKey: id) else { continue }
            if let responder = container.window?.firstResponder as? NSView, responder.isDescendant(of: card) {
                _ = focusWeb(backwards: false)
            }
            card.removeFromSuperview()
        }
    }

    func updateHeaders(_ headers: [[String: Any]]) {
        var visible = Set<String>()
        for item in headers.prefix(100) {
            guard let path = item["path"] as? String, let file = fileHeaders[path],
                  let x = item["x"] as? Double, x.isFinite,
                  let y = item["y"] as? Double, y.isFinite,
                  let width = item["width"] as? Double, width.isFinite, width > 0 else { continue }
            visible.insert(path)
            let button = headerButtons[path] ?? headerButton(path, action: #selector(toggleFile(_:)))
            let counts = headerCounts[path] ?? ViewerHeaderCounts(frame: .zero)
            let comment = commentButtons[path] ?? headerButton(path, action: #selector(commentOnFile(_:)))
            let viewed = viewedButtons[path] ?? headerButton(path, action: #selector(setFileViewed(_:)))
            if headerButtons[path] == nil {
                button.isBordered = false
                button.alignment = .left
                button.imagePosition = .imageLeft
                button.font = .systemFont(ofSize: 12)
                button.lineBreakMode = .byTruncatingMiddle
                button.toolTip = path
                button.setAccessibilityLabel(path)
                button.setAccessibilityRole(.disclosureTriangle)

                counts.setAccessibilityElement(false)
                container.addSubview(counts, positioned: .above, relativeTo: button)

                configureHeaderAction(comment, symbol: "text.bubble", label: "Comment on \(path)")
                configureHeaderAction(viewed, symbol: "eye", label: "Mark \(path) viewed")
                headerButtons[path] = button
                headerCounts[path] = counts
                commentButtons[path] = comment
                viewedButtons[path] = viewed
            }
            let isCollapsed = collapsed.contains(path)
            button.title = file.path
            button.image = headerActionImage(isCollapsed ? "chevron.right" : "chevron.down")
            button.contentTintColor = .labelColor
            button.setAccessibilityExpanded(!isCollapsed)
            button.setAccessibilityValue("\(file.additions) additions, \(file.deletions) deletions")
            counts.update(additions: file.additions, deletions: file.deletions)
            updateHeaderActions(path, file: file, comment: comment, viewed: viewed)

            let frame = NSRect(x: x, y: container.bounds.height - y - 41, width: width, height: 38)
            let actionSize = ViewerActionButton.actionDiameter
            let actionGap: CGFloat = 4
            let actionsStart = frame.maxX - (2 * actionSize + 2 * actionGap)
            button.frame = frame
            let countSize = counts.intrinsicContentSize
            let countTrailing = actionsStart - 8
            let countWidth = min(countSize.width, max(0, countTrailing - frame.minX - 28))
            (button.cell as? ViewerHeaderCell)?.trailingInset = frame.maxX - actionsStart + countWidth + 12
            counts.frame = NSRect(x: countTrailing - countWidth, y: frame.midY - countSize.height / 2,
                                  width: countWidth, height: countSize.height)
            comment.layoutAction(in: NSRect(x: actionsStart, y: frame.midY - actionSize / 2, width: actionSize, height: actionSize))
            viewed.layoutAction(in: NSRect(x: actionsStart + actionSize + actionGap, y: frame.midY - actionSize / 2,
                                          width: actionSize, height: actionSize))
        }
        for path in Set(headerButtons.keys).subtracting(visible) {
            for control in [headerButtons.removeValue(forKey: path),
                            commentButtons.removeValue(forKey: path), viewedButtons.removeValue(forKey: path)] {
                if let control, container.window?.firstResponder === control { _ = focusWeb(backwards: false) }
                control?.actionContainer.removeFromSuperview()
            }
            headerCounts.removeValue(forKey: path)?.removeFromSuperview()
        }
    }

    private func headerButton(_ path: String, action: Selector) -> ViewerActionButton {
        let button = ViewerActionButton()
        if action == #selector(toggleFile(_:)) { button.cell = ViewerHeaderCell(textCell: "") }
        button.target = self
        button.action = action
        button.identifier = NSUserInterfaceItemIdentifier(path)
        button.forwardScroll = { [weak self] event in self?.web.scrollWheel(with: event) }
        container.addSubview(button, positioned: .above, relativeTo: nil)
        return button
    }

    private func configureHeaderAction(_ button: ViewerActionButton, symbol: String, label: String) {
        button.updateActionSurface()
        NSWorkspace.shared.notificationCenter.addObserver(
            button, selector: #selector(ViewerActionButton.displayOptionsChanged(_:)),
            name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil
        )
        button.controlSize = .small
        button.contentTintColor = .labelColor
        button.imagePosition = .imageOnly
        button.image = headerActionImage(symbol)
        button.toolTip = label
        button.setAccessibilityLabel(label)
    }

    private func headerActionImage(_ name: String) -> NSImage? {
        NSImage(systemSymbolName: name, accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 12, weight: .medium))
    }

    private func updateHeaderActions(
        _ path: String, file: FileHeader, comment: ViewerActionButton, viewed: ViewerActionButton
    ) {
        let status = viewedStatuses[path]
        let isViewed = status?["viewed"] as? Bool ?? file.viewed
        let pending = status?["pending"] as? Bool == true
        let retry = status?["retry"] as? Bool == true
        let error = status?["error"] as? String
        let label = retry ? "Check viewed status for \(path)"
            : (isViewed ? "Mark \(path) unviewed" : "Mark \(path) viewed")
        viewed.image = headerActionImage(retry ? "exclamationmark.triangle" : (isViewed ? "eye.fill" : "eye"))
        viewed.contentTintColor = error == nil ? .labelColor : .systemOrange
        viewed.state = isViewed ? .on : .off
        viewed.setAccessibilityLabel(label)
        viewed.setAccessibilityHelp(error)
        viewed.setAccessibilityValue(pending ? "Checking with GitHub" : (isViewed ? "Viewed" : "Unviewed"))
        viewed.toolTip = error ?? label
        viewed.isEnabled = allowsFileViewed && !pending
        comment.isEnabled = allowsLineComments
    }

    @objc private func commentOnFile(_ sender: NSButton) {
        guard let path = sender.identifier?.rawValue, fileHeaders[path] != nil,
              allowsLineComments, sender.isEnabled else { return }
        emit(["kind": "file-comment", "path": path])
    }

    func updateLineButton(_ item: [String: Any]?) {
        guard allowsLineComments, let item, let target = ViewerLineSelection(hover: item),
              textPatches.contains(target.path), !collapsed.contains(target.path),
              let x = item["x"] as? Double, x.isFinite,
              let y = item["y"] as? Double, y.isFinite else {
            if let lineButton, container.window?.firstResponder === lineButton { _ = focusWeb(backwards: false) }
            lineButton?.isHidden = true
            lineTarget = nil
            return
        }
        let frame = NSRect(x: max(x, 0), y: container.bounds.height - y - 24, width: 24, height: 24)
        guard frame.intersects(container.bounds) else { updateLineButton(nil); return }
        let button = lineButton ?? NSButton()
        if lineButton == nil {
            button.title = "+"
            button.bezelStyle = .rounded
            button.target = self
            button.action = #selector(addLineComment)
            container.addSubview(button, positioned: .above, relativeTo: nil)
            lineButton = button
        }
        lineTarget = target
        let side = target.startSide == "LEFT" ? "old" : "new"
        button.setAccessibilityLabel("Add comment on \(side) line \(target.start)")
        button.toolTip = button.accessibilityLabel()
        button.frame = frame
        button.isHidden = false
    }

    @objc private func addLineComment() {
        guard let target = lineTarget, lineButton?.isHidden == false else { return }
        let selection = selectedLines.flatMap { $0.includes(target) ? $0 : nil } ?? target
        emit(["kind": "line-comment", "selection": selection.payload])
    }

    @objc private func setFileViewed(_ sender: NSButton) {
        if let path = sender.identifier?.rawValue, fileHeaders[path] != nil, sender.isEnabled {
            emit(["kind": "set-viewed", "path": path])
        }
    }

    @objc private func toggleFile(_ sender: NSButton) {
        if let path = sender.identifier?.rawValue, fileHeaders[path] != nil { emit(["kind": "toggle-file", "path": path]) }
    }

#if FRONTEND_RENDER_FIXTURE
    var fixtureAccessibility: [String] {
        let cardReports = inlineCards.values.map { "viewer AX inline \($0.fixtureAccessibility)" }
        let headerActions = viewedButtons.keys.sorted().compactMap { path -> String? in
            guard let comment = commentButtons[path], let viewed = viewedButtons[path] else { return nil }
            let label = comment.accessibilityLabel() ?? ""
            let viewedLabel = viewed.accessibilityLabel() ?? ""
            return "viewer AX file actions comment=\(label) enabled=\(comment.isEnabled) "
                + "viewed=\(viewedLabel) value=\(viewed.accessibilityValue() ?? "") "
                + "targets=\(NSStringFromSize(comment.frame.size))/\(NSStringFromSize(viewed.frame.size)) "
                + "glass=\(comment.actionContainer !== comment)/\(viewed.actionContainer !== viewed)"
        }
        let focused = container.window?.firstResponder as? NSButton
        let control = focused.map { "viewer AX focused control=\($0.accessibilityLabel() ?? $0.title)" }
        return cardReports + headerActions + [control].compactMap { $0 }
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

final class ViewerActionButton: NSButton {
    var forwardScroll: ((NSEvent) -> Void)?

    static let actionDiameter: CGFloat = 28
    private weak var glassContainer: NSView?
    var actionContainer: NSView { glassContainer ?? self }

    @objc func displayOptionsChanged(_ notification: Notification) { updateActionSurface() }

    func layoutAction(in frame: NSRect) {
        actionContainer.frame = frame
        if let superview, glassContainer != nil {
            glassContainer?.layoutSubtreeIfNeeded()
            self.frame = superview.bounds
        }
    }

    func updateActionSurface() {
#if compiler(>=6.2)
        var solid = NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
#if FRONTEND_RENDER_FIXTURE
        solid = solid || ProcessInfo.processInfo.environment["GHO_FRONTEND_FIXTURE_SOLID"] == "1"
#endif
        if #available(macOS 26.0, *), !solid {
            guard glassContainer == nil, let parent = superview else { return }
            let window = self.window
            let focused = window?.firstResponder === self
            let glass = NSGlassEffectView(frame: NSRect(
                origin: frame.origin, size: NSSize(width: Self.actionDiameter, height: Self.actionDiameter)
            ))
            glass.cornerRadius = Self.actionDiameter / 2
            glass.setAccessibilityElement(false)
            parent.addSubview(glass, positioned: .above, relativeTo: self)
            removeFromSuperview()
            isBordered = false
            glassContainer = glass
            let content = NSView(frame: glass.bounds)
            frame = content.bounds
            autoresizingMask = [.width, .height]
            content.addSubview(self)
            glass.contentView = content
            if focused { window?.makeFirstResponder(self) }
            return
        }
        if #available(macOS 26.0, *), let glass = glassContainer as? NSGlassEffectView,
           let parent = glass.superview {
            let window = self.window
            let focused = window?.firstResponder === self
            removeFromSuperview()
            glass.contentView = nil
            glassContainer = nil
            autoresizingMask = []
            frame = glass.frame
            parent.addSubview(self, positioned: .above, relativeTo: glass)
            glass.removeFromSuperview()
            if focused { window?.makeFirstResponder(self) }
        }
#endif
        isBordered = true
        bezelStyle = .circular
    }

    override func scrollWheel(with event: NSEvent) { forwardScroll?(event) }
}
