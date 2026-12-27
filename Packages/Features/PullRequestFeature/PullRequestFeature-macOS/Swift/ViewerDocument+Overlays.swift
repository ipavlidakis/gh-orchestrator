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
            let expanded = !collapsedCards.contains(id)
            let card: ViewerInlineReviewCard
            if let mounted = inlineCards[id], mounted.review == review,
               mounted.fileLevel == fileLevel, mounted.expanded == expanded {
                card = mounted
            } else {
                card = replaceCard(review, fileLevel: fileLevel, expanded: expanded)
            }
            let cardWidth = min(rect.width, max(container.bounds.width / 2, 480))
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

    private func replaceCard(_ review: ViewerInlineReview, fileLevel: Bool, expanded: Bool) -> ViewerInlineReviewCard {
        let id = review.id
        let previous = inlineCards.removeValue(forKey: id)
        let priorFocus = previous?.keyboardButtons.first { $0 === container.window?.firstResponder }?.identifier
        previous?.removeFromSuperview()
        let card = ViewerInlineReviewCard(
            review: review, fileLevel: fileLevel, expanded: expanded,
            act: { [weak self] action in
                guard let self, let current = inlineReviews[id] else { return }
                perform(action, on: current)
            },
            scroll: { [weak self] event in self?.web.scrollWheel(with: event) }
        )
        container.addSubview(card, positioned: .above, relativeTo: web)
        inlineCards[id] = card
        if let priorFocus {
            let control = card.keyboardButtons.first { $0.identifier == priorFocus } ?? card.keyboardButtons.first
            if let control { container.window?.makeFirstResponder(control) } else { _ = focusWeb(backwards: false) }
        }
        return card
    }

    private func perform(_ action: ViewerInlineReviewCard.Action, on review: ViewerInlineReview) {
        switch action {
        case .toggle:
            if collapsedCards.remove(review.id) == nil { collapsedCards.insert(review.id) }
            refreshInlineReviews()
        case .open(let raw):
            if let url = Self.safeURL(raw) { emit(["kind": "browser", "url": url]) }
        case .loadMore:
            if let thread = review.threadId { emit(["kind": "file-replies", "id": thread]) }
        case .reply:
            if let thread = review.threadId { emit(["kind": "reply", "id": thread]) }
        case .resolve:
            if let thread = review.threadId { emit(["kind": "resolve", "id": thread]) }
        case .delete(let id):
            guard review.comments.contains(where: { $0.id == id && $0.canDelete }) else { return }
            emit(["kind": review.isPending ? "remove-inline-annotation" : "delete-comment", "id": id])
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
            let header: ViewerFileHeaderView
            if let mounted = fileHeaderViews[path] {
                header = mounted
            } else {
                header = ViewerFileHeaderView(
                    path: path,
                    toggle: { [weak self] in self?.emit(["kind": "toggle-file", "path": path]) },
                    setViewed: { [weak self] in self?.emit(["kind": "set-viewed", "path": path]) },
                    scroll: { [weak self] event in self?.web.scrollWheel(with: event) }
                )
                // Headers cover comment cards and the line button while pinned.
                container.addSubview(header, positioned: .above, relativeTo: nil)
                fileHeaderViews[path] = header
            }
            let status = viewedStatuses[path]
            header.fill = contentColor
            header.update(
                file: file, collapsed: collapsed.contains(path),
                viewed: status?["viewed"] as? Bool ?? file.viewed,
                pending: status?["pending"] as? Bool == true, retry: status?["retry"] as? Bool == true,
                error: status?["error"] as? String, allowsViewed: allowsFileViewed,
                pinned: item["pinned"] as? Bool == true
            )
            let height = ViewerFileHeaderView.height
            header.frame = NSRect(x: x, y: container.bounds.height - y - height, width: width, height: height)
        }
        for path in Set(fileHeaderViews.keys).subtracting(visible) {
            guard let header = fileHeaderViews.removeValue(forKey: path) else { continue }
            if let responder = container.window?.firstResponder as? NSView, responder.isDescendant(of: header) {
                _ = focusWeb(backwards: false)
            }
            header.removeFromSuperview()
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
            container.addSubview(button, positioned: .above, relativeTo: web)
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

#if FRONTEND_RENDER_FIXTURE
    func fixtureComment(_ id: String) -> ViewerCommentView? {
        inlineCards.values.lazy.compactMap { $0.fixtureComment(id) }.first
    }

    func fixtureToggle(_ card: String) {
        if let review = inlineReviews[card] { perform(.toggle, on: review) }
    }

    var fixtureAccessibility: [String] {
        let cardReports = inlineCards.values.map { "viewer AX inline \($0.fixtureAccessibility)" }
        let headers = fileHeaderViews.sorted { $0.key < $1.key }.map { "viewer AX file header \($0.value.fixtureReport)" }
        let focused = container.window?.firstResponder as? NSButton
        let control = focused.map { "viewer AX focused control=\($0.accessibilityLabel() ?? $0.title) id=\($0.identifier?.rawValue ?? "")" }
        return cardReports + headers + [control].compactMap { $0 }
    }
#endif
}
