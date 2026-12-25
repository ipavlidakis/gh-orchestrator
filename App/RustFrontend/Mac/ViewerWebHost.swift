import AppKit
import CryptoKit
import WebKit

typealias ViewerCallback = @convention(c) (UInt64, Int32, UInt64, UnsafePointer<CChar>) -> Void

/// AppKit owns the native mounting surface. Each document belongs to a single
/// Rust window and revision and receives only presentation data.
@MainActor
private final class ViewerMount {
    static var mounts: [UInt64: ViewerMount] = [:]
    let id: UInt64
    weak var root: NSView?
    let callback: ViewerCallback
    var documents: [Int32: ViewerDocument] = [:]
    var visible: Int32 = -1
    var fileFooter: ViewerFileFooter?
    var reviewSheet: ViewerReviewSheet?
    var footerEpoch: UInt64 = 0
    var footerSearchRevision: UInt64 = 0
    var observers: [any NSObjectProtocol] = []
    var keyboardMonitor: Any?

    init(id: UInt64, root: NSView, callback: ViewerCallback) {
        self.id = id
        self.root = root
        self.callback = callback
        guard let window = root.window else { return }
        window.titleVisibility = .hidden
        let center = NotificationCenter.default
        for name in [
            NSWindow.willCloseNotification, NSWindow.didMiniaturizeNotification,
            NSWindow.didDeminiaturizeNotification, NSWindow.didChangeOcclusionStateNotification
        ] {
            observers.append(center.addObserver(forName: name, object: window, queue: .main) { [weak self] notification in
                let closing = notification.name == NSWindow.willCloseNotification
                MainActor.assumeIsolated {
                    guard let self else { return }
                    if closing {
                        Self.mounts.removeValue(forKey: self.id)?.retire()
                    } else {
                        self.emit(["kind": "visibility"], section: -1, generation: 0)
                    }
                }
            })
        }
        keyboardMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, let window = self.root?.window, event.window === window,
                  event.modifierFlags.intersection([.command, .control, .option]).isEmpty else { return event }
            if self.fileFooter?.handleKey(event, firstResponder: window.firstResponder) == true {
                return nil
            }
            guard let document = self.documents[self.visible], let responder = window.firstResponder as? NSView,
                  responder.isDescendant(of: document.container) else { return event }
            if event.keyCode == 48, document.advanceFocus(from: responder, backwards: event.modifierFlags.contains(.shift)) {
                return nil
            }
            if [UInt16(36), 49, 76].contains(event.keyCode), !event.modifierFlags.contains(.shift),
               let button = responder as? NSButton, document.ownsReviewButton(button) {
                if !event.isARepeat { button.performClick(nil) }
                return nil
            }
            return event
        }
    }

    func retire() {
        if let keyboardMonitor { NSEvent.removeMonitor(keyboardMonitor) }
        keyboardMonitor = nil
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
        observers.removeAll()
        for document in documents.values { document.retire() }
        documents.removeAll()
        reviewSheet?.close(restoreFocus: false)
        reviewSheet = nil
        hideFileFooter()
        fileFooter?.removeFromSuperview()
    }

    func document(section: Int32, generation: UInt64, baseURL: URL?) -> ViewerDocument? {
        guard let root else { return nil }
        if let document = documents[section], document.generation == generation { return document }
        documents.removeValue(forKey: section)?.retire()
        let document = ViewerDocument(mount: self, section: section, generation: generation, baseURL: baseURL)
        documents[section] = document
        root.addSubview(document.container, positioned: .above, relativeTo: nil)
        document.container.isHidden = section != visible
        document.load()
        return document
    }

    func layout(section: Int32, x: Double, y: Double, width: Double, height: Double) {
        guard let root else { return }
        if visible != section {
            let previous = documents[visible]
            if let previous, let responder = root.window?.firstResponder as? NSView,
               responder.isDescendant(of: previous.container) {
                root.window?.makeFirstResponder(root)
            }
            visible = section
            for (key, document) in documents { document.container.isHidden = key != section }
        }
        let origin = root.isFlipped ? y : root.bounds.height - y - height
        let frame = NSRect(x: x, y: origin, width: width, height: height)
        if let document = documents[section], document.container.frame != frame {
            document.container.frame = frame
            document.web.frame = document.container.bounds
        }
    }

    func layoutFileFooter(x: Double, y: Double, width: Double, height: Double, controls: ViewerFileFooter.Controls) {
        guard let root else { return }
        let footer: ViewerFileFooter
        if let fileFooter {
            footer = fileFooter
        } else {
            footer = ViewerFileFooter { [weak self] body in
                guard let self else { return }
                emit(body, section: -2, generation: footerEpoch)
            }
            fileFooter = footer
            root.addSubview(footer, positioned: .above, relativeTo: nil)
        }
        let origin = root.isFlipped ? y : root.bounds.height - y - height
        let frame = NSRect(x: x, y: origin, width: width, height: height)
        if footer.frame != frame { footer.frame = frame }
        if footer.apply(controls) { footerSearchRevision &+= 1 }
        footer.isHidden = false
    }

    func hideFileFooter() {
        guard let fileFooter, !fileFooter.isHidden else { return }
        if let root, fileFooter.owns(root.window?.firstResponder) {
            root.window?.makeFirstResponder(root)
        }
        fileFooter.isHidden = true
        footerEpoch &+= 1
    }

    func applyReviewSheet(_ model: ViewerReviewSheet.Model?) {
        if reviewSheet?.generation != model?.generation {
            reviewSheet?.close(restoreFocus: true)
            reviewSheet = nil
        }
        guard let model, let parent = root?.window else { return }
        if let reviewSheet {
            reviewSheet.apply(model)
        } else {
            reviewSheet = ViewerReviewSheet(model: model, parent: parent) { [weak self] body in
                self?.emit(body, section: -3, generation: model.generation)
            }
        }
    }

    func emit(_ body: [String: Any], section: Int32, generation: UInt64) {
        guard let data = try? JSONSerialization.data(withJSONObject: body),
              let json = String(data: data, encoding: .utf8) else { return }
        let searchRevision = body["kind"] as? String == "file-search" ? footerSearchRevision : nil
        // GPUI may be updating its element tree when AppKit generates a notification.
        DispatchQueue.main.async { [weak self] in
            guard let self, Self.mounts[id] === self else { return }
            if section >= 0 {
                guard visible == section, documents[section]?.generation == generation else { return }
            } else if section == -2 {
                guard fileFooter?.isHidden == false, generation == footerEpoch,
                      searchRevision == nil || searchRevision == footerSearchRevision else { return }
            }
            json.withCString { self.callback(self.id, section, generation, $0) }
        }
    }
}

@MainActor
private final class ViewerDocument: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
    struct FileHeader {
        let path: String
        let label: String

        init?(_ value: [String: Any]) {
            guard let path = value["path"] as? String,
                  let additions = value["additions"] as? Int,
                  let deletions = value["deletions"] as? Int else { return nil }
            let viewed = value["viewerViewedState"] as? String == "VIEWED" ? "  ·  Viewed" : ""
            self.path = path
            self.label = "\(path)  +\(additions)  −\(deletions)\(viewed)"
        }
    }

    weak var mount: ViewerMount?
    let section: Int32
    let generation: UInt64
    let container = NSView()
    private(set) var web: WKWebView!
    private var navigation: WKNavigation?
    private let baseURL: URL?
    private var admittedDocumentNavigation = false
    private var active = true
    private var ready = false
    private var appliedTheme: Bool?
    private var navigationRevision: UInt64?
    private var payload: [String: Any]?
    private var fileHeaders: [String: FileHeader] = [:]
    private var headerButtons: [String: NSButton] = [:]
    private var viewedButtons: [String: NSButton] = [:]
    private var lineButton: NSButton?
    private var selectedLines: ViewerLineSelection?
    private var lineTarget: ViewerLineSelection?
    private var allowsLineComments = false
    private var collapsed: Set<String> = []
    private var textPatches: Set<String> = []
    private var preparedDiffs: Set<String> = []
    private var inlineReviews: [String: ViewerInlineReview] = [:]
    private var inlineCards: [String: ViewerInlineReviewCard] = [:]
    private var inlineHeights: [String: CGFloat] = [:]
    private var visibleFile: String?
    private var visibleReviewSlots: [[String: Any]] = []

    var channel: String { section == 0 ? "prViewer" : "prDiff" }

    init(mount: ViewerMount, section: Int32, generation: UInt64, baseURL: URL?) {
        self.mount = mount
        self.section = section
        self.generation = generation
        self.baseURL = baseURL
        super.init()
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.userContentController.add(self, name: channel)
        let script = Self.focusBridge.replacingOccurrences(of: "__CHANNEL__", with: channel)
        configuration.userContentController.addUserScript(WKUserScript(
            source: script, injectionTime: .atDocumentEnd, forMainFrameOnly: true
        ))
        web = WKWebView(frame: .zero, configuration: configuration)
        web.setValue(false, forKey: "drawsBackground")
        web.underPageBackgroundColor = .clear
        web.navigationDelegate = self
        web.setAccessibilityLabel(section == 0 ? "Pull request summary and activity" : "Pull request file diffs")
        web.autoresizingMask = [.width, .height]
        container.wantsLayer = true
        container.layer?.masksToBounds = true
        container.addSubview(web)
    }

    func load() {
        let resource = section == 0 ? "PRConversation" : "PRDiff"
        guard let url = Bundle.main.url(forResource: resource, withExtension: "html"),
              var html = try? String(contentsOf: url, encoding: .utf8) else { fail(); return }
        html = html.replacingOccurrences(of: "__NONCE__", with: UUID().uuidString)
        if section == 1 {
            guard let url = Bundle.main.url(forResource: resource, withExtension: "js"),
                  let script = try? String(contentsOf: url, encoding: .utf8) else { fail(); return }
            html = html.replacingOccurrences(of: "__SCRIPT__", with: script)
        }
        // Documents never use the authenticated GitHub transport. Block remote
        // media and images so supplied HTML cannot make requests of its own.
        html = html.replacingOccurrences(of: "img-src https: data:; media-src https:", with: "img-src data:; media-src 'none'")
        navigation = web.loadHTMLString(html, baseURL: baseURL)
    }

    func retire() {
        active = false
        ready = false
        payload = nil
        web.stopLoading()
        web.navigationDelegate = nil
        web.configuration.userContentController.removeScriptMessageHandler(forName: channel)
        container.removeFromSuperview()
    }

    func update(_ body: [String: Any]) {
        var next = body
        if section == 1, let pending = payload, body["reset"] as? Bool != true {
            next["reset"] = pending["reset"]
            for key in ["files", "patches"] {
                next[key] = (pending[key] as? [[String: Any]] ?? []) + (body[key] as? [[String: Any]] ?? [])
            }
        }
        payload = next
        if ready { flush() }
    }

    private func flush() {
        guard active, ready, let payload else { return }
        self.payload = nil
        if section == 0 {
            let dark = payload["dark"] as? Bool ?? false
            if appliedTheme != dark {
                appliedTheme = dark
                call("window.prConversation.setTheme(colors, dark)", args: ["dark": dark, "colors": Self.colors(dark: dark)])
            }
            var arguments: [String: Any] = ["rows": payload["rows"] ?? []]
            if let navigation = payload["navigation"] as? UInt64, navigation != navigationRevision {
                navigationRevision = navigation
                arguments["focus"] = payload["focus"] ?? NSNull()
            } else {
                arguments["focus"] = NSNull()
            }
            call("window.prConversation.setRows(rows); if (focus !== null) window.prConversation.focus(focus)", args: arguments)
        } else {
            flushFiles(payload)
        }
    }

    private func flushFiles(_ payload: [String: Any]) {
        allowsLineComments = payload["canComment"] as? Bool == true
        if !allowsLineComments { updateLineButton(nil) }
        let known = Set(fileHeaders.keys)
        let reset = payload["reset"] as? Bool == true
        if reset {
            fileHeaders.removeAll()
            textPatches.removeAll()
        }
        for value in payload["files"] as? [[String: Any]] ?? [] {
            if let header = FileHeader(value) { fileHeaders[header.path] = header }
        }
        for patch in payload["patches"] as? [[String: Any]] ?? [] {
            guard let filename = patch["filename"] as? String else { continue }
            if patch["patch"] is String { textPatches.insert(filename) }
            else { textPatches.remove(filename) }
        }
        if let values = payload["threadCards"], let data = try? JSONSerialization.data(withJSONObject: values),
           let reviews = try? JSONDecoder().decode([ViewerInlineReview].self, from: data) {
            inlineReviews = [:]
            for review in reviews { inlineReviews[review.id] = review }
            inlineHeights = inlineHeights.filter { inlineReviews[$0.key] != nil }
            updateInlineReviews(visibleReviewSlots)
        }
        let state = payload["state"] as? [String: Any] ?? [:]
        collapsed = Set(state["collapsed"] as? [String] ?? [])
        let paths = Set(payload["paths"] as? [String] ?? [])
        let expanded = textPatches.intersection(paths).subtracting(collapsed)
        let nextDiffs = reset ? expanded : preparedDiffs.intersection(paths).union(expanded)
        // Pierre's prepared layout belongs to one item type. Release it before
        // a catalog placeholder at the same path becomes a text diff.
        let transitioned = !known.intersection(paths).isDisjoint(with: nextDiffs.symmetricDifference(preparedDiffs))
        preparedDiffs = nextDiffs
        let navigation = state["navigationRevision"] as? UInt64
        let navigate = navigation != navigationRevision
        navigationRevision = navigation
        var arguments = payload
        arguments["transitioned"] = transitioned
        arguments["navigate"] = navigate
        call("""
            const viewport = document.getElementById('diffs');
            const saved = viewport.scrollTop;
            if (transitioned) window.prDiff.configure([], {...state, focus:false, threadID:null}, options);
            window.prDiff.setFiles(files, patches, reset);
            window.prDiff.setThreads(threads);
            window.prDiff.setThreadHeight('viewer-permalink', 1);
            window.prDiff.configure(paths, navigate ? state : {...state, focus:false, threadID:null}, options);
            if (transitioned && !navigate) viewport.scrollTop = saved;
            """, args: arguments)
    }

    private var reviewControls: [NSButton] {
        let buttons = inlineCards.values.sorted { $0.frame.maxY > $1.frame.maxY }.flatMap(\.keyboardButtons)
        let viewed = viewedButtons.values.sorted { $0.frame.maxY > $1.frame.maxY }
        return buttons + viewed + [lineButton].compactMap { $0 }.filter { !$0.isHidden }
    }

    func ownsReviewButton(_ button: NSButton) -> Bool {
        active && ready && !container.isHidden && reviewControls.contains { $0 === button }
    }

    func focus(backwards: Bool) -> Bool {
        guard active, ready, !container.isHidden, let window = web.window else { return false }
        if backwards, let last = reviewControls.last {
            return window.makeFirstResponder(last)
        }
        return focusWeb(backwards: backwards)
    }

    private func focusWeb(backwards: Bool) -> Bool {
        guard web.window?.makeFirstResponder(web) == true else { return false }
        call("window.ghoFocusDocument(backwards)", args: ["backwards": backwards])
        return true
    }

    func advanceFocus(from responder: NSView, backwards: Bool) -> Bool {
        guard active, ready, !container.isHidden else { return false }
        if section == 1, let window = container.window {
            let controls = reviewControls
            if let index = controls.firstIndex(where: { $0 === responder }) {
                let next = index + (backwards ? -1 : 1)
                if controls.indices.contains(next) {
                    return window.makeFirstResponder(controls[next])
                }
                if backwards { return focusWeb(backwards: true) }
                emit(["kind": "focus-forward"])
                return true
            }
            if !backwards, let first = controls.first, responder.isDescendant(of: web) {
                return window.makeFirstResponder(first)
            }
        }
        call("window.ghoAdvanceFocus(backwards)", args: ["backwards": backwards])
        return true
    }

    private func call(_ script: String, args: [String: Any]) {
        web.callAsyncJavaScript(script, arguments: args, in: nil, in: .page) { [weak self] result in
            if case .failure(let error) = result {
#if FRONTEND_RENDER_FIXTURE
                Self.reportFailure(error)
#endif
                self?.fail()
            }
        }
    }

#if FRONTEND_RENDER_FIXTURE
    private static func reportFailure(_ error: any Error) {
        try? FileHandle.standardError.write(contentsOf: Data("viewer render error \(error)\n".utf8))
    }
#endif

    private func fail() {
        guard active else { return }
        ready = false
        emit(["kind": "renderer-error"])
    }

    private func emit(_ value: [String: Any]) {
        guard active else { return }
        mount?.emit(value, section: section, generation: generation)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard active, navigation === self.navigation else { return }
        ready = true
        flush()
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: any Error) { fail() }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error) { fail() }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { fail() }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
        if action.navigationType == .linkActivated, let url = action.request.url?.absoluteString,
           let url = Self.safeURL(url) {
            emit(["kind": "link", "url": url])
        }
        let initialDocument = !admittedDocumentNavigation && action.navigationType == .other
            && action.targetFrame?.isMainFrame == true
            && (action.request.url == baseURL || action.request.url?.absoluteString == "about:blank")
        if initialDocument { admittedDocumentNavigation = true }
        decisionHandler(active && initialDocument ? .allow : .cancel)
    }

    func userContentController(_ handler: WKUserContentController, didReceive message: WKScriptMessage) {
        guard active, ready, message.webView === web, message.frameInfo.isMainFrame,
              let value = message.body as? [String: Any], let kind = value["kind"] as? String else { return }
        switch (section, kind) {
        case (_, "focus-back"), (_, "focus-forward"): emit(["kind": kind])
        case (0, "link"), (0, "browser"):
            if let raw = value["url"] as? String, let url = Self.safeURL(raw) { emit(["kind": kind, "url": url]) }
        case (0, "replies"), (0, "diff-thread"), (0, "reply"), (0, "resolve"):
            if let id = value["id"] as? String { emit(["kind": kind, "id": id]) }
        case (1, "chrome"):
            updateHeaders(value["headers"] as? [[String: Any]] ?? [])
            visibleReviewSlots = value["threads"] as? [[String: Any]] ?? []
            updateInlineReviews(visibleReviewSlots)
            let path = value["visiblePath"] as? String
            if visibleFile != path {
                visibleFile = path
                if let path { emit(["kind": "visible-file", "path": path]) }
            }
            updateLineButton(value["comment"] as? [String: Any])
        case (1, "selection"):
            selectedLines = ViewerLineSelection(range: value)
        case (1, "clear-selection"):
            selectedLines = nil
        case (1, "error"):
#if FRONTEND_RENDER_FIXTURE
            let reason = value["message"] as? String ?? "unknown"
            try? FileHandle.standardError.write(contentsOf: Data("viewer diff runtime error \(reason)\n".utf8))
#endif
            fail()
        default: break
        }
    }

    private func updateInlineReviews(_ slots: [[String: Any]]) {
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

    private func updateHeaders(_ headers: [[String: Any]]) {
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

    private func updateLineButton(_ item: [String: Any]?) {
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

    private static func safeURL(_ raw: String) -> String? {
        guard let parts = URLComponents(string: raw), let scheme = parts.scheme?.lowercased(),
              ["http", "https"].contains(scheme), parts.host?.isEmpty == false,
              parts.user == nil, parts.password == nil, parts.url != nil else { return nil }
        return raw
    }

    private static func colors(dark: Bool) -> [String: String] {
        var result: [String: String] = [:]
        NSAppearance(named: dark ? .darkAqua : .aqua)?.performAsCurrentDrawingAppearance {
            let palette: [String: NSColor] = [
                "background": .clear, "card": .clear, "rail": .labelColor.withAlphaComponent(0.05),
                "branch": .systemBlue.withAlphaComponent(0.12), "status-neutral": .secondaryLabelColor,
                "status-success": .systemGreen, "status-danger": .systemRed,
                "text": .labelColor, "secondary": .secondaryLabelColor, "border": .separatorColor,
                "code": .quaternaryLabelColor, "link": .linkColor, "blue": .systemBlue,
                "green": .systemGreen, "purple": .systemPurple, "orange": .systemOrange, "red": .systemRed
            ]
            for (name, value) in palette {
                if let rgb = value.usingColorSpace(.sRGB) {
                    result[name] = "rgba(\(rgb.redComponent * 255),\(rgb.greenComponent * 255),\(rgb.blueComponent * 255),\(rgb.alphaComponent))"
                }
            }
        }
        return result
    }

#if FRONTEND_RENDER_FIXTURE
    var fixtureAccessibility: [String] {
        let cardReports = inlineCards.values.map { "viewer AX inline \($0.fixtureAccessibility)" }
        let focused = container.window?.firstResponder as? NSButton
        let control = focused.map { "viewer AX focused control=\($0.accessibilityLabel() ?? $0.title)" }
        return cardReports + [control].compactMap { $0 }
    }
#endif

    private static let focusBridge = """
        (() => {
          const elements = () => [...document.querySelectorAll('a[href],button,summary,[tabindex]')]
            .filter(node => node.tabIndex >= 0 && !node.disabled && node.getClientRects().length);
          window.ghoFocusDocument = backwards => {
            const nodes = elements();
            const target = backwards ? nodes.at(-1) : nodes[0];
            (target || document.querySelector('main') || document.body).focus({preventScroll:true});
          };
          const main = document.querySelector('main');
          if (main) main.tabIndex = -1;
          window.ghoAdvanceFocus = backwards => {
            const nodes = elements(), current = nodes.indexOf(document.activeElement);
            const next = current + (backwards ? -1 : 1);
            if (next >= 0 && next < nodes.length) {
              nodes[next].focus();
            } else {
              window.webkit.messageHandlers.__CHANNEL__.postMessage({kind:backwards ? 'focus-back' : 'focus-forward'});
            }
          };
        })();
        """
}

@_cdecl("gh_viewer_install")
func ghViewerInstall(_ root: UnsafeMutableRawPointer, _ id: UInt64, _ callback: ViewerCallback) {
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        ViewerMount.mounts[id]?.retire()
        ViewerMount.mounts[id] = ViewerMount(id: id, root: view, callback: callback)
    }
}

@_cdecl("gh_viewer_retire")
func ghViewerRetire(_ root: UnsafeMutableRawPointer, _ id: UInt64) {
    MainActor.assumeIsolated { ViewerMount.mounts.removeValue(forKey: id)?.retire() }
}

@_cdecl("gh_viewer_retire_file_document")
func ghViewerRetireFileDocument(_ id: UInt64, _ generation: UInt64) {
    MainActor.assumeIsolated {
        guard let mount = ViewerMount.mounts[id],
              mount.documents[1]?.generation == generation else { return }
        guard let document = mount.documents.removeValue(forKey: 1) else { return }
        if let root = mount.root, let responder = root.window?.firstResponder as? NSView,
           responder.isDescendant(of: document.container) {
            root.window?.makeFirstResponder(root)
        }
        document.retire()
    }
}

@_cdecl("gh_viewer_layout")
func ghViewerLayout(_ root: UnsafeMutableRawPointer, _ id: UInt64, _ section: Int32, _ x: Double, _ y: Double, _ width: Double, _ height: Double) {
    MainActor.assumeIsolated { ViewerMount.mounts[id]?.layout(section: section, x: x, y: y, width: width, height: height) }
}

@_cdecl("gh_viewer_document")
func ghViewerDocument(_ root: UnsafeMutableRawPointer, _ id: UInt64, _ section: Int32, _ generation: UInt64, _ json: UnsafePointer<CChar>) {
    MainActor.assumeIsolated {
        let data = Data(String(cString: json).utf8)
        guard let payload = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        let baseURL = (payload["baseURL"] as? String).flatMap(URL.init(string:))
        ViewerMount.mounts[id]?.document(section: section, generation: generation, baseURL: baseURL)?.update(payload)
    }
}

@_cdecl("gh_viewer_focus")
func ghViewerFocus(_ root: UnsafeMutableRawPointer, _ id: UInt64, _ section: Int32, _ backwards: Bool) -> Bool {
    MainActor.assumeIsolated { ViewerMount.mounts[id]?.documents[section]?.focus(backwards: backwards) == true }
}

@_cdecl("gh_viewer_layout_footer")
func ghViewerLayoutFooter(_ id: UInt64, _ x: Double, _ y: Double, _ width: Double, _ height: Double, _ json: UnsafePointer<CChar>) {
    MainActor.assumeIsolated {
        let data = Data(String(cString: json).utf8)
        guard let controls = try? JSONDecoder().decode(ViewerFileFooter.Controls.self, from: data) else { return }
        ViewerMount.mounts[id]?.layoutFileFooter(x: x, y: y, width: width, height: height, controls: controls)
    }
}

@_cdecl("gh_viewer_hide_footer")
func ghViewerHideFooter(_ id: UInt64) {
    MainActor.assumeIsolated { ViewerMount.mounts[id]?.hideFileFooter() }
}

@_cdecl("gh_viewer_focus_footer")
func ghViewerFocusFooter(_ id: UInt64, _ backwards: Bool) {
    MainActor.assumeIsolated { ViewerMount.mounts[id]?.fileFooter?.focus(backwards: backwards) }
}

@_cdecl("gh_viewer_focus_native")
func ghViewerFocusNative(_ root: UnsafeMutableRawPointer) {
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        view.window?.makeFirstResponder(view)
    }
}

@_cdecl("gh_viewer_digest")
func ghViewerDigest(_ text: UnsafePointer<CChar>, _ output: UnsafeMutablePointer<UInt8>) {
    let digest = SHA256.hash(data: Data(String(cString: text).utf8))
    for (index, byte) in digest.enumerated() { output[index] = byte }
}

@_cdecl("gh_viewer_relative_time")
func ghViewerRelativeTime(_ seconds: Double, _ output: UnsafeMutablePointer<UInt8>, _ capacity: Int) {
    guard seconds.isFinite, capacity > 0 else { return }
    let formatter = RelativeDateTimeFormatter()
    formatter.unitsStyle = .short
    let formatted = formatter.localizedString(for: Date(timeIntervalSinceReferenceDate: seconds), relativeTo: Date())
    let bytes = Array(formatted.utf8)
    guard bytes.count < capacity else { return }
    for (index, byte) in bytes.enumerated() { output[index] = byte }
    output[bytes.count] = 0
}

@_cdecl("gh_viewer_thread_title")
func ghViewerThreadTitle(_ text: UnsafePointer<CChar>, _ output: UnsafeMutablePointer<UInt8>, _ capacity: Int) {
    let line = String(cString: text)
    let plain = (try? AttributedString(markdown: line)).map { String($0.characters) } ?? line
    let bytes = plain.utf8
    guard bytes.count < capacity else { return }
    for (index, byte) in bytes.enumerated() { output[index] = byte }
    output[bytes.count] = 0
}

#if FRONTEND_RENDER_FIXTURE
@_cdecl("gh_viewer_fixture_click")
func ghViewerFixtureClick(_ root: UnsafeMutableRawPointer, _ x: Double, _ y: Double) {
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        guard let window = view.window, window.isKeyWindow,
              x >= 0, y >= 0, x < view.bounds.width, y < view.bounds.height else { return }
        let location = view.convert(NSPoint(x: x, y: view.isFlipped ? y : view.bounds.height - y), to: nil)
        for type in [NSEvent.EventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
            if let event = NSEvent.mouseEvent(
                with: type, location: location, modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, eventNumber: 0, clickCount: 1, pressure: 1
            ) {
                NSApp.postEvent(event, atStart: false)
            }
        }
    }
}

@_cdecl("gh_viewer_fixture_scroll_end")
func ghViewerFixtureScrollEnd(_ id: UInt64) {
    MainActor.assumeIsolated {
        guard let mount = ViewerMount.mounts[id], mount.visible == 1,
              let web = mount.documents[1]?.web else { return }
        web.evaluateJavaScript("(() => { const viewport = document.getElementById('diffs'); viewport.scrollTop = viewport.scrollHeight; })()")
    }
}

@_cdecl("gh_viewer_fixture_arm_footer_menu")
func ghViewerFixtureArmFooterMenu(_ id: UInt64) {
    MainActor.assumeIsolated { ViewerMount.mounts[id]?.fileFooter?.closeFixtureMenu = true }
}

@_cdecl("gh_viewer_fixture_footer")
func ghViewerFixtureFooter(_ id: UInt64, _ isQuery: Bool, _ value: UnsafePointer<CChar>?) {
    MainActor.assumeIsolated {
        guard let footer = ViewerMount.mounts[id]?.fileFooter, !footer.isHidden else { return }
        let text = value.map { String(cString: $0) }
        if isQuery {
            if let text { footer.fixtureType(text) } else { footer.fixtureClear() }
        } else {
            footer.fixtureExtension(text)
        }
    }
}

@_cdecl("gh_viewer_fixture_report")
func ghViewerFixtureReport(_ root: UnsafeMutableRawPointer) {
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        guard let window = view.window else { return }
        let title = window.title
        let content = view.bounds
        let scale = window.backingScaleFactor
        let responder = window.firstResponder.map { String(describing: type(of: $0)) } ?? "none"
        let report = "viewer native title=\(title) number=\(window.windowNumber) content=\(Int(content.width))x\(Int(content.height)) scale=\(scale) responder=\(responder)\n"
        try? FileHandle.standardError.write(contentsOf: Data(report.utf8))
        if let mount = ViewerMount.mounts.values.first(where: { $0.root === view }) {
            if let sheet = mount.reviewSheet {
                try? FileHandle.standardError.write(contentsOf: Data((sheet.fixtureReport + "\n").utf8))
            }
            if let footer = mount.fileFooter, !footer.isHidden {
                try? FileHandle.standardError.write(contentsOf: Data((footer.fixtureReport + "\n").utf8))
            }
            guard let document = mount.documents[mount.visible], let web = document.web else { return }
            for line in document.fixtureAccessibility {
                try? FileHandle.standardError.write(contentsOf: Data((line + "\n").utf8))
            }
            let role = web.accessibilityRole()?.rawValue ?? "none"
            let children = web.accessibilityChildren()?.count ?? 0
            let accessibility = "viewer AX WebKit role=\(role) children=\(children)\n"
            try? FileHandle.standardError.write(contentsOf: Data(accessibility.utf8))
            web.evaluateJavaScript("document.activeElement?.tagName + ':' + (document.activeElement?.id || document.activeElement?.getAttribute('aria-label') || '').slice(0, 60)") { answer, _ in
                let focus = "viewer DOM focus=\(answer as? String ?? "none")\n"
                try? FileHandle.standardError.write(contentsOf: Data(focus.utf8))
            }
        }
    }
}

@_cdecl("gh_viewer_fixture_space")
func ghViewerFixtureSpace(_ root: UnsafeMutableRawPointer) {
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        guard let window = view.window, window.isKeyWindow else { return }
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            if let event = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: [],
                                           timestamp: ProcessInfo.processInfo.systemUptime,
                                           windowNumber: window.windowNumber, context: nil,
                                           characters: " ", charactersIgnoringModifiers: " ", isARepeat: false, keyCode: 49) {
                NSApp.postEvent(event, atStart: false)
            }
        }
    }
}

@_cdecl("gh_viewer_fixture_close")
func ghViewerFixtureClose(_ root: UnsafeMutableRawPointer) {
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        DispatchQueue.main.async { [weak window = view.window] in window?.performClose(nil) }
    }
}
#endif

@_cdecl("gh_viewer_review_sheet")
func ghViewerReviewSheet(_ id: UInt64, _ payload: UnsafePointer<CChar>) {
    MainActor.assumeIsolated {
        let data = Data(String(cString: payload).utf8)
        let model = try? JSONDecoder().decode(ViewerReviewSheet.Model?.self, from: data)
        ViewerMount.mounts[id]?.applyReviewSheet(model ?? nil)
    }
}
