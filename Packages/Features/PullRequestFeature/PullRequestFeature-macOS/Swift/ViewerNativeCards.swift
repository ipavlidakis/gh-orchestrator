import AppKit

/// The comment cards of the native diff. GPUI places each host view in its scene.
@MainActor
final class ViewerNativeCards {
    private final class Host: ViewerSurface {
        var card: ViewerInlineReviewCard?

        /// The code around the card shows this colour, also at the round corners.
        init() { super.init(fill: ViewerColors.codeSpace) }
        required init?(coder: NSCoder) { nil }
        override var isFlipped: Bool { true }

        override func layout() {
            super.layout()
            card?.frame = bounds
        }

        override var acceptsFirstResponder: Bool { card?.keyboardButtons.isEmpty == false }

        /// GPUI gives the focus to the whole card. Its first control takes it, or its last one with Shift.
        override func becomeFirstResponder() -> Bool {
            let backwards = NSApp.currentEvent.map { $0.type == .keyDown && $0.modifierFlags.contains(.shift) } ?? false
            // AppKit is still setting this view as the first responder.
            DispatchQueue.main.async { [weak self] in
                guard let self, window?.firstResponder === self, let buttons = card?.keyboardButtons else { return }
                window?.makeFirstResponder(backwards ? buttons.last : buttons.first)
            }
            return true
        }

        /// Tab goes through the controls of the card. GPUI gets the keys that the card does not use.
        override func keyDown(with event: NSEvent) {
            let buttons = card?.keyboardButtons ?? []
            guard event.modifierFlags.isDisjoint(with: [.command, .control, .option]),
                  let index = buttons.firstIndex(where: { $0 === window?.firstResponder }) else {
                return super.keyDown(with: event)
            }
            switch event.keyCode {
            case 48:
                let next = index + (event.modifierFlags.contains(.shift) ? -1 : 1)
                guard buttons.indices.contains(next) else { return super.keyDown(with: event) }
                window?.makeFirstResponder(buttons[next])
            case 36, 76:
                if !event.isARepeat { buttons[index].performClick(nil) }
            default: super.keyDown(with: event)
            }
        }
    }

    private static var viewers: [UInt64: ViewerNativeCards] = [:]
    private let viewer: UInt64
    private var generation: UInt64 = 0
    private var reviews: [String: ViewerInlineReview] = [:]
    private var hosts: [String: Host] = [:]
    /// Presentation only. A card that scrolls away and back keeps its state.
    private var collapsed: Set<String> = []

    private init(viewer: UInt64) { self.viewer = viewer }

    static func of(_ viewer: UInt64) -> ViewerNativeCards {
        if let cards = viewers[viewer] { return cards }
        let cards = ViewerNativeCards(viewer: viewer)
        viewers[viewer] = cards
        return cards
    }

    static func retire(_ viewer: UInt64) { viewers.removeValue(forKey: viewer) }

    func update(_ data: Data, generation: UInt64) {
        self.generation = generation
        let rows = (try? JSONDecoder().decode([ViewerInlineReview].self, from: data)) ?? []
        reviews = Dictionary(rows.map { ($0.id, $0) }) { $1 }
        collapsed = collapsed.filter { reviews[$0] != nil }
    }

    /// The view of a card with its current contents, and the height for a width.
    func view(_ id: String, fileLevel: Bool, width: CGFloat) -> (NSView, CGFloat)? {
        guard let review = reviews[id] else { return nil }
        let host = hosts[id] ?? Host()
        hosts[id] = host
        let expanded = !collapsed.contains(id)
        if host.card?.review != review || host.card?.fileLevel != fileLevel || host.card?.expanded != expanded {
            replace(review, in: host, fileLevel: fileLevel, expanded: expanded)
        }
        let height = host.card?.measure(width: width) ?? 0
        host.needsLayout = true
        return (host, height)
    }

    /// Draws a card into BGRA pixels, so that GPUI can move it together with the code.
    func draw(_ id: String, size: NSSize, width: Int, height: Int, into data: UnsafeMutableRawPointer) -> Bool {
        guard let host = hosts[id], let target = CGContext(
            data: data, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
        ) else { return false }
        // A card that GPUI has not placed yet has no size.
        if host.frame.size != size { host.setFrameSize(size) }
        host.layoutSubtreeIfNeeded()
        target.translateBy(x: 0, y: CGFloat(height))
        target.scaleBy(x: CGFloat(width) / size.width, y: -CGFloat(height) / size.height)
        Self.draw(host, of: host, into: target)
        return true
    }

    /// Draws each view by itself and then puts it on the views below, as the screen does.
    /// Text that is drawn directly on an opaque colour is heavier, and would change when the document rests.
    private static func draw(_ view: NSView, of host: Host, into target: CGContext) {
        guard !view.isHidden, let layer = view.layer else { return }
        let frame = view.convert(view.bounds, to: host)
        target.saveGState()
        defer { target.restoreGState() }
        if view.subviews.isEmpty {
            target.translateBy(x: frame.minX, y: view.isFlipped ? frame.minY : frame.maxY)
            target.scaleBy(x: 1, y: view.isFlipped ? 1 : -1)
            target.beginTransparencyLayer(auxiliaryInfo: nil)
            layer.displayIfNeeded()
            layer.render(in: target)
            target.endTransparencyLayer()
            return
        }
        let shape = { CGPath(roundedRect: $0, cornerWidth: layer.cornerRadius, cornerHeight: layer.cornerRadius, transform: nil) }
        if let fill = layer.backgroundColor {
            target.addPath(shape(frame))
            target.setFillColor(fill)
            target.fillPath()
        }
        target.saveGState()
        if layer.masksToBounds {
            target.addPath(shape(frame))
            target.clip()
        }
        for child in view.subviews { draw(child, of: host, into: target) }
        target.restoreGState()
        if layer.borderWidth > 0, let border = layer.borderColor {
            target.addPath(shape(frame.insetBy(dx: layer.borderWidth / 2, dy: layer.borderWidth / 2)))
            target.setStrokeColor(border)
            target.setLineWidth(layer.borderWidth)
            target.strokePath()
        }
    }

    func drop(_ id: String) { hosts.removeValue(forKey: id) }

    private func replace(_ review: ViewerInlineReview, in host: Host, fileLevel: Bool, expanded: Bool) {
        let focused = host.card?.keyboardButtons.first { $0 === host.window?.firstResponder }?.identifier
        host.card?.removeFromSuperview()
        let card = ViewerInlineReviewCard(
            review: review, fileLevel: fileLevel, expanded: expanded,
            act: { [weak self] in self?.perform($0, on: review.id) },
            // GPUI does not see a scroll above a native view, so its own view gets the event.
            scroll: { [viewer] in ViewerMount.mounts[viewer]?.scrollDiff($0, card: review.id) }
        )
        host.addSubview(card)
        host.card = card
        if let button = card.keyboardButtons.first(where: { $0.identifier == focused }), focused != nil {
            host.window?.makeFirstResponder(button)
        }
    }

    private func perform(_ action: ViewerInlineReviewCard.Action, on id: String) {
        guard let review = reviews[id] else { return }
        switch action {
        case .toggle:
            if collapsed.remove(id) == nil { collapsed.insert(id) }
            emit(["kind": "card-resized", "id": id])
        case .open(let raw):
            if let url = ViewerDocument.safeURL(raw) { emit(["kind": "browser", "url": url]) }
        case .loadMore: thread(review, "file-replies")
        case .reply: thread(review, "reply")
        case .resolve: thread(review, "resolve")
        case .delete(let comment):
            guard review.comments.contains(where: { $0.id == comment && $0.canDelete }) else { return }
            emit(["kind": review.isPending ? "remove-inline-annotation" : "delete-comment", "id": comment])
        }
    }

    private func thread(_ review: ViewerInlineReview, _ kind: String) {
        if let id = review.threadId { emit(["kind": kind, "id": id]) }
    }

    private func emit(_ body: [String: Any]) {
        ViewerMount.mounts[viewer]?.emitNative(body, generation: generation)
    }

#if FRONTEND_RENDER_FIXTURE
    /// The fixture commands of the web document that also apply to native cards.
    func fixture(_ command: String, _ value: String) {
        switch command {
        case "collapse": perform(.toggle, on: value)
        case "reply": perform(.reply, on: value)
        case "resolve": perform(.resolve, on: value)
        case "menu", "delete":
            hosts.values.lazy.compactMap { $0.card?.fixtureComment(value) }.first?.fixtureOpen(menu: command == "menu")
        default: return
        }
    }

    var fixtureAccessibility: [String] {
        hosts.values.compactMap { $0.window == nil ? nil : $0.card }.map { "viewer AX inline \($0.fixtureAccessibility)" }
    }
#endif
}

extension ViewerMount {
    /// The native diff has no web document, so Rust alone checks the generation.
    func emitNative(_ body: [String: Any], generation: UInt64) {
        guard let data = try? JSONSerialization.data(withJSONObject: body),
              let json = String(data: data, encoding: .utf8) else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, Self.mounts[id] === self else { return }
            json.withCString { self.callback(self.id, 1, generation, $0) }
        }
    }

    func scrollDiff(_ event: NSEvent, card: String) {
        let unit: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 20
        emitNative(["kind": "card-scroll", "id": card,
                    "x": event.scrollingDeltaX * unit, "y": event.scrollingDeltaY * unit],
                   generation: 0)
    }
}

@_cdecl("gh_viewer_cards")
func ghViewerCards(_ id: UInt64, _ generation: UInt64, _ json: UnsafePointer<CChar>) {
    MainActor.assumeIsolated {
        ViewerNativeCards.of(id).update(Data(String(cString: json).utf8), generation: generation)
    }
}

@_cdecl("gh_viewer_card")
func ghViewerCard(_ viewer: UInt64, _ id: UnsafePointer<CChar>, _ fileLevel: Bool, _ width: Double,
                  _ height: UnsafeMutablePointer<Double>) -> UnsafeMutableRawPointer? {
    MainActor.assumeIsolated {
        guard let (view, measured) = ViewerNativeCards.of(viewer).view(
            String(cString: id), fileLevel: fileLevel, width: width
        ) else { return nil }
        height.pointee = measured
        return Unmanaged.passUnretained(view).toOpaque()
    }
}

@_cdecl("gh_viewer_draw_card")
func ghViewerDrawCard(_ viewer: UInt64, _ id: UnsafePointer<CChar>, _ width: Double, _ height: Double,
                      _ columns: Int, _ rows: Int, _ data: UnsafeMutableRawPointer) -> Bool {
    MainActor.assumeIsolated {
        ViewerNativeCards.of(viewer).draw(String(cString: id), size: NSSize(width: width, height: height),
                                          width: columns, height: rows, into: data)
    }
}

@_cdecl("gh_viewer_drop_card")
func ghViewerDropCard(_ viewer: UInt64, _ id: UnsafePointer<CChar>) {
    MainActor.assumeIsolated { ViewerNativeCards.of(viewer).drop(String(cString: id)) }
}
