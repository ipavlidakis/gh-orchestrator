import AppKit
import WebKit

/// The web page of the Conversation section.
@MainActor
final class ViewerDocument: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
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
    private var conversationComments: [String: ConversationComment] = [:]

    private static let channel = "prViewer"

    init(mount: ViewerMount, section: Int32, generation: UInt64, baseURL: URL?) {
        self.mount = mount
        self.section = section
        self.generation = generation
        self.baseURL = baseURL
        super.init()
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.userContentController.add(self, name: Self.channel)
        let script = Self.focusBridge.replacingOccurrences(of: "__CHANNEL__", with: Self.channel)
        configuration.userContentController.addUserScript(WKUserScript(
            source: script, injectionTime: .atDocumentEnd, forMainFrameOnly: true
        ))
        web = WKWebView(frame: .zero, configuration: configuration)
        web.setValue(false, forKey: "drawsBackground")
        web.underPageBackgroundColor = .clear
        web.navigationDelegate = self
        web.setAccessibilityLabel("Pull request summary and activity")
        web.autoresizingMask = [.width, .height]
        container.wantsLayer = true
        container.layer?.masksToBounds = true
        container.addSubview(web)
    }

    func load() {
        guard let url = Bundle.main.url(forResource: "PRConversation", withExtension: "html"),
              var html = try? String(contentsOf: url, encoding: .utf8) else { fail(); return }
        html = html.replacingOccurrences(of: "__NONCE__", with: UUID().uuidString)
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
        web.configuration.userContentController.removeScriptMessageHandler(forName: Self.channel)
        container.removeFromSuperview()
    }

    func update(_ body: [String: Any]) {
        var next = body
        // A status update has no rows. It must not drop rows that still wait.
        if body["rows"] == nil, let pending = payload { next = pending.merging(body) { $1 } }
        payload = next
        if ready { flush() }
    }

    private func flush() {
        guard active, ready, let payload else { return }
        self.payload = nil
        call("window.prConversation.setStatus(status)", args: ["status": payload["status"] ?? NSNull()])
        guard payload["rows"] != nil else { return }
        let dark = payload["dark"] as? Bool ?? false
        let background = payload["background"] as? Int ?? 0
        let theme = [dark ? 1 : 0, background]
        if appliedTheme != theme {
            appliedTheme = theme
            call("window.prConversation.setTheme(colors, dark)", args: ["dark": dark, "colors": Self.colors(dark: dark, card: ViewerColors.rgb(background))])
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

    func focus(backwards: Bool) -> Bool {
        guard active, ready, !container.isHidden, web.window?.makeFirstResponder(web) == true else { return false }
        call("window.ghoFocusDocument(backwards)", args: ["backwards": backwards])
        return true
    }

    func advanceFocus(backwards: Bool) -> Bool {
        guard active, ready, !container.isHidden else { return false }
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
        switch kind {
        case "focus-back", "focus-forward": emit(["kind": kind])
        case "link", "browser":
            if let raw = value["url"] as? String, let url = Self.safeURL(raw) { emit(["kind": kind, "url": url]) }
        case "replies", "diff-thread", "reply", "resolve":
            if let id = value["id"] as? String { emit(["kind": kind, "id": id]) }
        case "task":
            if let id = value["id"] as? String, let offset = value["offset"] as? String,
               let checked = value["checked"] as? String, let body = value["body"] as? String {
                emit(["kind": kind, "id": id, "offset": offset, "checked": checked, "body": body])
            }
        case "title":
            if let title = value["title"] as? String, let previous = value["previous"] as? String {
                emit(["kind": kind, "title": title, "previous": previous])
            }
        case "status-section", "status-method", "status-action":
            if let choice = value["value"] as? String { emit(["kind": kind, "value": choice]) }
        case "comment-menu":
            if let id = value["id"] as? String, let x = (value["x"] as? String).flatMap(Double.init),
               let y = (value["y"] as? String).flatMap(Double.init), x.isFinite, y.isFinite {
                showCommentMenu(id, at: NSPoint(x: x, y: y + 4))
            }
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
