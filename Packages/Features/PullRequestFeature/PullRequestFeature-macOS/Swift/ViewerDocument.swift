import AppKit
import WebKit

@MainActor
final class ViewerDocument: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
    struct FileHeader {
        let path: String
        let additions: Int
        let deletions: Int
        let viewed: Bool

        init?(_ value: [String: Any]) {
            guard let path = value["path"] as? String,
                  let additions = value["additions"] as? Int,
                  let deletions = value["deletions"] as? Int else { return nil }
            self.path = path
            self.additions = additions
            self.deletions = deletions
            self.viewed = value["viewerViewedState"] as? String == "VIEWED"
        }
    }

    private struct ConversationComment {
        let url: String?
        let canDelete: Bool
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
    private var appliedTheme: [Int]?
    private var requestedAvatars: Set<String> = []
    private var navigationRevision: UInt64?
    private var payload: [String: Any]?
    var fileHeaders: [String: FileHeader] = [:]
    var fileHeaderViews: [String: ViewerFileHeaderView] = [:]
    var contentColor = NSColor.windowBackgroundColor
    var lineButton: NSButton?
    var selectedLines: ViewerLineSelection?
    var lineTarget: ViewerLineSelection?
    var allowsLineComments = false
    var allowsFileViewed = false
    var viewedStatuses: [String: [String: Any]] = [:]
    var collapsed: Set<String> = []
    var textPatches: Set<String> = []
    private var preparedDiffs: Set<String> = []
    var inlineReviews: [String: ViewerInlineReview] = [:]
    var inlineCards: [String: ViewerInlineReviewCard] = [:]
    var inlineHeights: [String: CGFloat] = [:]
    /// Presentation only. A card that scrolls away and back keeps its state.
    var collapsedCards: Set<String> = []
    private var conversationComments: [String: ConversationComment] = [:]
    private var visibleFile: String?
    private var visibleReviewSlots: [[String: Any]] = []
    private var visibleHeaderSlots: [[String: Any]] = []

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
#if FRONTEND_RENDER_FIXTURE
        // Measures the page from its first frame.
        if section == 1, let path = ProcessInfo.processInfo.environment["GHO_FRONTEND_PAGE_PROBE"],
           let probe = try? String(contentsOfFile: path, encoding: .utf8) {
            configuration.userContentController.addUserScript(WKUserScript(
                source: probe, injectionTime: .atDocumentStart, forMainFrameOnly: true
            ))
        }
#endif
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
        // A status update has no rows. It must not drop rows that still wait.
        if section == 0, body["rows"] == nil, let pending = payload { next = pending.merging(body) { $1 } }
        payload = next
        if ready { flush() }
    }

    private func flush() {
        guard active, ready, let payload else { return }
        self.payload = nil
        if section == 0 {
            call("window.prConversation.setStatus(status)", args: ["status": payload["status"] ?? NSNull()])
            guard payload["rows"] != nil else { return }
            let dark = payload["dark"] as? Bool ?? false
            let background = payload["background"] as? Int ?? 0
            let theme = [dark ? 1 : 0, background]
            if appliedTheme != theme {
                appliedTheme = theme
                contentColor = ViewerColors.rgb(background)
                call("window.prConversation.setTheme(colors, dark)", args: ["dark": dark, "colors": Self.colors(dark: dark, card: contentColor)])
            }
            conversationComments.removeAll()
            for row in payload["rows"] as? [[String: Any]] ?? [] {
                guard let id = row["id"] as? String else { continue }
                conversationComments[id] = ConversationComment(
                    url: row["url"] as? String, canDelete: row["canDelete"] as? Bool == true
                )
            }
            var arguments: [String: Any] = [
                "rows": payload["rows"] ?? [], "hidden": payload["hidden"] ?? [], "filter": payload["filter"] ?? NSNull()
            ]
            if let navigation = payload["navigation"] as? UInt64, navigation != navigationRevision {
                navigationRevision = navigation
                arguments["focus"] = payload["focus"] ?? NSNull()
            } else {
                arguments["focus"] = NSNull()
            }
            call("window.prConversation.setRows(rows, hidden, filter); if (focus !== null) window.prConversation.focus(focus)", args: arguments)
            loadAvatars(payload["rows"] as? [[String: Any]] ?? [])
        } else {
            flushFiles(payload)
        }
    }

    /// The document cannot reach the network, so the host loads its avatars.
    private func loadAvatars(_ rows: [[String: Any]]) {
        for row in rows {
            guard let address = (row["author"] as? [String: Any])?["avatarUrl"] as? String,
                  requestedAvatars.insert(address).inserted else { continue }
            Task { [weak self] in
                guard let png = await ViewerAvatars.shared.png(at: address), let self, active, ready else { return }
                call("window.prConversation.setAvatar(address, image)", args: [
                    "address": address, "image": "data:image/png;base64," + png.base64EncodedString()
                ])
            }
        }
    }

    private func flushFiles(_ payload: [String: Any]) {
        allowsLineComments = payload["canComment"] as? Bool == true
        allowsFileViewed = payload["canSetViewed"] as? Bool == true
        viewedStatuses = payload["viewedStatuses"] as? [String: [String: Any]] ?? [:]
        if let value = (payload["options"] as? [String: Any])?["background"] as? Int {
            contentColor = ViewerColors.rgb(value)
        }
        if !allowsLineComments { updateLineButton(nil) }
        let known = Set(fileHeaders.keys)
        let reset = payload["reset"] as? Bool == true
        if reset {
            selectedLines = nil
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
            collapsedCards = collapsedCards.filter { inlineReviews[$0] != nil }
            updateInlineReviews(visibleReviewSlots)
        }
        let state = payload["state"] as? [String: Any] ?? [:]
        collapsed = Set(state["collapsed"] as? [String] ?? [])
        updateHeaders(visibleHeaderSlots)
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

    func refreshInlineReviews() { updateInlineReviews(visibleReviewSlots) }

    private var reviewControls: [NSButton] {
        let buttons = inlineCards.values.sorted { $0.frame.maxY > $1.frame.maxY }.flatMap(\.keyboardButtons)
        let headers = fileHeaderViews.values.sorted { $0.frame.maxY > $1.frame.maxY }.flatMap(\.keyboardButtons)
        return (buttons + headers + [lineButton].compactMap { $0 }).filter { $0.isEnabled && !$0.isHidden }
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

    func focusWeb(backwards: Bool) -> Bool {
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

    func call(_ script: String, args: [String: Any]) {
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

    func emit(_ value: [String: Any]) {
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
        case (0, "task"):
            if let id = value["id"] as? String, let offset = value["offset"] as? String,
               let checked = value["checked"] as? String, let body = value["body"] as? String {
                emit(["kind": kind, "id": id, "offset": offset, "checked": checked, "body": body])
            }
        case (0, "title"):
            if let title = value["title"] as? String, let previous = value["previous"] as? String {
                emit(["kind": kind, "title": title, "previous": previous])
            }
        case (0, "status-section"), (0, "status-method"), (0, "status-action"):
            if let choice = value["value"] as? String { emit(["kind": kind, "value": choice]) }
        case (0, "comment-menu"):
            if let id = value["id"] as? String, let x = (value["x"] as? String).flatMap(Double.init),
               let y = (value["y"] as? String).flatMap(Double.init), x.isFinite, y.isFinite {
                showCommentMenu(id, at: NSPoint(x: x, y: y + 4))
            }
        case (1, "chrome"):
            visibleHeaderSlots = value["headers"] as? [[String: Any]] ?? []
            updateHeaders(visibleHeaderSlots)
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

    private var menuComment: String?

    private func showCommentMenu(_ id: String, at point: NSPoint) {
        guard let comment = conversationComments[id], comment.canDelete else { return }
        menuComment = id
        let menu = ViewerCommentActions.menu(
            url: comment.url, canDelete: true, target: self,
            copy: #selector(copyCommentLink), delete: #selector(askToDeleteComment)
        )
        let location = web.isFlipped ? point : NSPoint(x: point.x, y: web.bounds.height - point.y)
        menu.popUp(positioning: nil, at: location, in: web)
    }

    @objc private func copyCommentLink() {
        if let url = menuComment.flatMap({ conversationComments[$0]?.url }) { ViewerCommentActions.copy(url) }
    }

    @objc private func askToDeleteComment() {
        guard let id = menuComment else { return }
        ViewerCommentActions.confirmDeletion(pending: false, in: container.window) { [weak self] in
            self?.emit(["kind": "delete-comment", "id": id])
        }
    }

    static func safeURL(_ raw: String) -> String? {
        guard let parts = URLComponents(string: raw), let scheme = parts.scheme?.lowercased(),
              ["http", "https"].contains(scheme), parts.host?.isEmpty == false,
              parts.user == nil, parts.password == nil, parts.url != nil else { return nil }
        return raw
    }

    private static func colors(dark: Bool, card: NSColor) -> [String: String] {
        var result: [String: String] = [:]
        NSAppearance(named: dark ? .darkAqua : .aqua)?.performAsCurrentDrawingAppearance {
            let palette: [String: NSColor] = [
                "background": .clear, "card": card, "rail": .labelColor.withAlphaComponent(0.05),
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


    private static let focusBridge = """
        (() => {
          const elements = () => [...document.querySelectorAll('a[href],button,select,summary,[tabindex]')]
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
