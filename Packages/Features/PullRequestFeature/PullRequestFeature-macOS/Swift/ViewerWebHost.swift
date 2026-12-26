import AppKit
import CryptoKit
import WebKit

typealias ViewerCallback = @convention(c) (UInt64, Int32, UInt64, UnsafePointer<CChar>) -> Void

/// AppKit owns the native mounting surface. Each document belongs to a single
/// Rust window and revision and receives only presentation data.
@MainActor
final class ViewerMount {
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
    var toolbarGlass: [Int: NSView] = [:]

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
            guard let self, let window = self.root?.window, event.window === window else { return event }
            let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
            if modifiers == .command, event.charactersIgnoringModifiers == "w",
               window.isKeyWindow, window.attachedSheet == nil, NSApp.modalWindow == nil {
                if !event.isARepeat {
                    DispatchQueue.main.async { [weak window] in
                        guard let window, window.isKeyWindow,
                              window.attachedSheet == nil, NSApp.modalWindow == nil else { return }
                        window.performClose(nil)
                    }
                }
                return nil
            }
            guard modifiers.intersection([.command, .control, .option]).isEmpty else { return event }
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
        toolbarGlass.values.forEach { $0.removeFromSuperview() }
        toolbarGlass.removeAll()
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
            let leadingGlass = mount.toolbarGlass[0].map { NSStringFromRect($0.frame) } ?? "none"
            let trailingGlass = mount.toolbarGlass[1].map { NSStringFromRect($0.frame) } ?? "none"
            let appearance = window.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua])?.rawValue ?? "unknown"
            let lights = window.standardWindowButton(.closeButton).map { NSStringFromRect($0.frame) } ?? "none"
            let glass = "viewer toolbar glass leading=\(leadingGlass) trailing=\(trailingGlass) appearance=\(appearance) close=\(lights) key=\(window.isKeyWindow) active=\(NSApp.isActive)\n"
            try? FileHandle.standardError.write(contentsOf: Data(glass.utf8))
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
