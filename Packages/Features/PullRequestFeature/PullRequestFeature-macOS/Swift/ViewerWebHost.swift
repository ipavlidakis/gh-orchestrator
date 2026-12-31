import AppKit
import CryptoKit

typealias ViewerCallback = @convention(c) (UInt64, Int32, UInt64, UnsafePointer<CChar>) -> Void

@_cdecl("gh_viewer_announce")
func ghViewerAnnounce(_ message: UnsafePointer<CChar>) {
    let text = String(cString: message)
    #if FRONTEND_RENDER_FIXTURE
    try? FileHandle.standardError.write(contentsOf: Data("viewer announce \(text)\n".utf8))
    #endif
    MainActor.assumeIsolated {
        NSAccessibility.post(
            element: NSApp as Any, notification: .announcementRequested,
            userInfo: [.announcement: text, .priority: NSAccessibilityPriorityLevel.medium.rawValue]
        )
    }
}

/// The AppKit views of one viewer window: the file footer, the sheets and the toolbar glass.
@MainActor
final class ViewerMount {
    static var mounts: [UInt64: ViewerMount] = [:]
    let id: UInt64
    weak var root: NSView?
    let callback: ViewerCallback
    var fileFooter: ViewerFileFooter?
    var reviewSheet: (any ViewerSheet)?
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
        ViewerAccessibility.includeNativeViews(in: window)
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
            guard let self, let window = self.root?.window, let target = event.window,
                  target === window || target === window.attachedSheet else { return event }
            let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
            // Handled before the text fields see it, also in a sheet of this window.
            if modifiers == .command, event.charactersIgnoringModifiers == "r" {
                if !event.isARepeat { self.emit(["kind": "refresh"], section: -1, generation: 0) }
                return nil
            }
            if let text = target.firstResponder as? NSTextView, Self.edit(text, event, modifiers) { return nil }
            guard target === window else { return event }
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
            return event
        }
    }

    /// Edits native text before the diff takes the key for its own selection. The Edit menu has no Undo.
    private static func edit(_ text: NSTextView, _ event: NSEvent, _ modifiers: NSEvent.ModifierFlags) -> Bool {
        let key = event.charactersIgnoringModifiers?.lowercased()
        if key == "z", modifiers == .command || modifiers == [.command, .shift] {
            if modifiers == .command { text.undoManager?.undo() } else { text.undoManager?.redo() }
            return true
        }
        let actions = [
            "x": #selector(NSText.cut(_:)), "c": #selector(NSText.copy(_:)),
            "v": #selector(NSText.paste(_:)), "a": #selector(NSText.selectAll(_:))
        ]
        guard modifiers == .command, let key, let action = actions[key] else { return false }
        if text.validateUserInterfaceItem(NSMenuItem(title: "", action: action, keyEquivalent: "")) {
            NSApp.sendAction(action, to: text, from: nil)
        }
        return true
    }

    func retire() {
        if let keyboardMonitor { NSEvent.removeMonitor(keyboardMonitor) }
        keyboardMonitor = nil
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
        observers.removeAll()
        reviewSheet?.close(restoreFocus: false)
        reviewSheet = nil
        hideFileFooter()
        fileFooter?.removeFromSuperview()
        toolbarGlass.values.forEach { $0.removeFromSuperview() }
        toolbarGlass.removeAll()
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

    func applyReviewSheet(_ model: ViewerSheetModel?) {
        if reviewSheet?.generation != model?.generation {
            reviewSheet?.close(restoreFocus: true)
            reviewSheet = nil
        }
        guard let model, let parent = root?.window else { return }
        if let reviewSheet {
            reviewSheet.apply(model)
        } else {
            let emit: ([String: Any]) -> Void = { [weak self] body in
                self?.emit(body, section: -3, generation: model.generation)
            }
            reviewSheet = model.review == nil
                ? ViewerReviewSheet(model: model, parent: parent, emit: emit)
                : ViewerFinishReviewSheet(model: model, parent: parent, emit: emit)
        }
    }

    /// The delete question of a drawn page, as the alert of the system.
    /// A comment that waits for its review is named `pending-review:<id>`.
    func askToDelete(_ comment: String) {
        let prefix = "pending-review:"
        let pending = comment.hasPrefix(prefix)
        let body = pending
            ? ["kind": "remove-inline-annotation", "id": String(comment.dropFirst(prefix.count))]
            : ["kind": "delete-comment", "id": comment]
        ViewerCommentActions.confirmDeletion(pending: pending, in: root?.window) { [weak self] in
            self?.emit(body, section: -1, generation: 0)
        }
    }

    func emit(_ body: [String: Any], section: Int32, generation: UInt64) {
        guard let data = try? JSONSerialization.data(withJSONObject: body),
              let json = String(data: data, encoding: .utf8) else { return }
        let searchRevision = body["kind"] as? String == "file-search" ? footerSearchRevision : nil
        // GPUI may be updating its element tree when AppKit generates a notification.
        DispatchQueue.main.async { [weak self] in
            guard let self, Self.mounts[id] === self else { return }
            if section == -2 {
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

@_cdecl("gh_viewer_load_avatar")
func ghViewerLoadAvatar(_ id: UInt64, _ address: UnsafePointer<CChar>) {
    let address = String(cString: address)
    Task { @MainActor in
        guard let png = await ViewerAvatars.shared.png(at: address) else { return }
        ViewerMount.mounts[id]?.emit(
            ["kind": "avatar", "url": address, "data": png.base64EncodedString()], section: -1, generation: 0
        )
    }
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

@_cdecl("gh_viewer_review_sheet")
func ghViewerReviewSheet(_ id: UInt64, _ payload: UnsafePointer<CChar>) {
    MainActor.assumeIsolated {
        let data = Data(String(cString: payload).utf8)
        let model = try? JSONDecoder().decode(ViewerSheetModel?.self, from: data)
        ViewerMount.mounts[id]?.applyReviewSheet(model ?? nil)
    }
}

@_cdecl("gh_viewer_ask_delete")
func ghViewerAskDelete(_ id: UInt64, _ comment: UnsafePointer<CChar>) {
    let comment = String(cString: comment)
    MainActor.assumeIsolated { ViewerMount.mounts[id]?.askToDelete(comment) }
}
