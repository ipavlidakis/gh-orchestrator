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
                        guard let self, inlineReviews[id] == review else { return }
                        emit(["kind": "file-replies", "id": review.threadId])
                    },
                    act: { [weak self] action in
                        guard let self, inlineReviews[id] == review else { return }
                        emit(["kind": action, "id": review.threadId])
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
            let button = headerButtons[path] ?? NSButton()
            if headerButtons[path] == nil {
                button.target = self
                button.action = #selector(toggleFile(_:))
                button.bezelStyle = .rounded
                button.alignment = .left
                button.font = .monospacedSystemFont(ofSize: 12, weight: .medium)
                button.lineBreakMode = .byTruncatingMiddle
                button.identifier = NSUserInterfaceItemIdentifier(path)
                button.toolTip = path
                container.addSubview(button, positioned: .above, relativeTo: web)
                headerButtons[path] = button
            }
            let isCollapsed = collapsed.contains(path)
            button.title = (isCollapsed ? "  ›  " : "  ⌄  ") + file.label
            button.setAccessibilityLabel(file.label)
            button.setAccessibilityValue(isCollapsed ? "Collapsed" : "Expanded")
            let frame = NSRect(x: x, y: container.bounds.height - y - 41, width: width, height: 38)
            button.frame = frame
            let viewed = viewedButtons[path] ?? NSButton()
            if viewedButtons[path] == nil {
                viewed.bezelStyle = .rounded
                viewed.target = self
                viewed.action = #selector(viewedOnGitHub(_:))
                viewed.identifier = NSUserInterfaceItemIdentifier(path)
                viewed.image = NSImage(systemSymbolName: "eye", accessibilityDescription: "Change viewed status on GitHub")
                viewed.toolTip = "Change viewed status on GitHub"
                viewed.setAccessibilityLabel("Change viewed status for \(path) on GitHub")
                container.addSubview(viewed, positioned: .above, relativeTo: button)
                viewedButtons[path] = viewed
            }
            button.frame.size.width = max(0, width - 32)
            viewed.frame = NSRect(x: frame.maxX - 30, y: frame.midY - 12, width: 26, height: 24)
        }
        for path in Set(headerButtons.keys).subtracting(visible) {
            headerButtons.removeValue(forKey: path)?.removeFromSuperview()
            viewedButtons.removeValue(forKey: path)?.removeFromSuperview()
        }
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

    @objc private func viewedOnGitHub(_ sender: NSButton) {
        if let path = sender.identifier?.rawValue, fileHeaders[path] != nil {
            emit(["kind": "viewed-on-github", "path": path])
        }
    }

    @objc private func toggleFile(_ sender: NSButton) {
        if let path = sender.identifier?.rawValue, fileHeaders[path] != nil { emit(["kind": "toggle-file", "path": path]) }
    }

#if FRONTEND_RENDER_FIXTURE
    var fixtureAccessibility: [String] {
        let cardReports = inlineCards.values.map { "viewer AX inline \($0.fixtureAccessibility)" }
        let focused = container.window?.firstResponder as? NSButton
        let control = focused.map { "viewer AX focused control=\($0.accessibilityLabel() ?? $0.title)" }
        return cardReports + [control].compactMap { $0 }
    }
#endif
}
