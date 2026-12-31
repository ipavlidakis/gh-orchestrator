import AppKit
import WebKit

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

// Presses, drags and releases with real events. `clicks` of 2 makes a double click.
@_cdecl("gh_viewer_fixture_drag")
func ghViewerFixtureDrag(_ root: UnsafeMutableRawPointer, _ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double,
                         _ clicks: UInt32) {
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        guard let window = view.window, window.isKeyWindow else { return }
        // No clicks means a secondary click. A posted right button has no button number, so hold Control.
        let flags: NSEvent.ModifierFlags = clicks == 0 ? .control : []
        func post(_ type: NSEvent.EventType, _ x: Double, _ y: Double, _ count: Int) {
            let location = view.convert(NSPoint(x: x, y: view.isFlipped ? y : view.bounds.height - y), to: nil)
            if let event = NSEvent.mouseEvent(
                with: type, location: location, modifierFlags: flags,
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, eventNumber: 0, clickCount: count, pressure: 1
            ) { NSApp.postEvent(event, atStart: false) }
        }
        post(.mouseMoved, x1, y1, 0)
        for count in 1..<max(1, Int(clicks)) {
            post(.leftMouseDown, x1, y1, count)
            post(.leftMouseUp, x1, y1, count)
        }
        post(.leftMouseDown, x1, y1, max(1, Int(clicks)))
        if x1 != x2 || y1 != y2 {
            for step in 1...8 {
                let part = Double(step) / 8
                post(.leftMouseDragged, x1 + (x2 - x1) * part, y1 + (y2 - y1) * part, Int(clicks))
            }
        }
        post(.leftMouseUp, x2, y2, max(1, Int(clicks)))
    }
}

@_cdecl("gh_viewer_fixture_copy")
func ghViewerFixtureCopy(_ root: UnsafeMutableRawPointer) {
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        guard let window = view.window, window.isKeyWindow,
              let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: .command,
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                characters: "c", charactersIgnoringModifiers: "c", isARepeat: false, keyCode: 8
              ) else { return }
        NSApp.postEvent(event, atStart: false)
    }
}

@_cdecl("gh_viewer_fixture_accessibility")
func ghViewerFixtureAccessibility(_ root: UnsafeMutableRawPointer) {
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        if let window = view.window { fixtureDescribe(window, depth: 0) }
    }
}

// Presses the first link the way assistive technology does.
@_cdecl("gh_viewer_fixture_press_link")
func ghViewerFixturePressLink(_ root: UnsafeMutableRawPointer) {
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        func link(_ element: Any, depth: Int) -> NSAccessibilityProtocol? {
            guard depth < 40, let node = element as? NSAccessibilityProtocol else { return nil }
            if node.accessibilityRole() == .link { return node }
            return (node.accessibilityChildren() ?? []).lazy.compactMap { link($0, depth: depth + 1) }.first
        }
        guard let window = view.window, let found = link(window, depth: 0) else { return }
        let pressed = found.accessibilityPerformPress()
        try? FileHandle.standardError.write(contentsOf: Data("viewer ax press=\(pressed)\n".utf8))
    }
}

@MainActor
private func fixtureRow(_ element: Any, depth: Int) -> String {
    guard let node = element as? NSAccessibilityProtocol else { return "unknown" }
    let value = node.accessibilityValue().map { " value=\($0)" } ?? ""
    let row = "\(depth) \(node.accessibilityRole()?.rawValue ?? "none") label=\(node.accessibilityLabel() ?? "")"
        + " title=\(node.accessibilityTitle() ?? "")\(value) help=\(node.accessibilityHelp() ?? "")"
        + " enabled=\(node.isAccessibilityEnabled()) frame=\(NSStringFromRect(node.accessibilityFrame()))"
    return row.replacingOccurrences(of: "\n", with: " ")
}

@MainActor
private func fixtureDescribe(_ element: Any, depth: Int) {
    guard depth < 40, let node = element as? NSAccessibilityProtocol else { return }
    try? FileHandle.standardError.write(contentsOf: Data("viewer ax \(fixtureRow(element, depth: depth))\n".utf8))
    for child in node.accessibilityChildren() ?? [] { fixtureDescribe(child, depth: depth + 1) }
}

/// Drives review controls: `menu <comment>`, `delete <comment>`,
/// `key tab|back-tab|space|return|down`, `accessibility`, `page <script>`, `command-r`, `backstage`, `discard` and `sheet-key submit|tab|escape`.
@_cdecl("gh_viewer_fixture_review")
func ghViewerFixtureReview(_ id: UInt64, _ command: UnsafePointer<CChar>) {
    MainActor.assumeIsolated {
        guard let mount = ViewerMount.mounts[id] else { return }
        // Sends the real key event, so the window's key handling runs, also in a section without a page.
        if String(cString: command) == "command-r", let window = mount.root?.window {
            if let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: .command,
                timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: (window.attachedSheet ?? window).windowNumber, context: nil,
                characters: "r", charactersIgnoringModifiers: "r", isARepeat: false, keyCode: 15
            ) { NSApp.postEvent(event, atStart: false) }
            return
        }
        let parts = String(cString: command).split(separator: " ", maxSplits: 1).map(String.init)
        let value = parts.count == 2 ? parts[1] : ""
        if mount.visible == -1 { ViewerNativeCards.of(id).fixture(parts[0], value) }
        let document = mount.documents[mount.visible]
        switch parts[0] {
        case "discard": (mount.reviewSheet as? ViewerFinishReviewSheet)?.fixtureDiscard()
        case "sheet-key":
            guard let sheet = mount.root?.window?.attachedSheet else { return }
            let submits = value == "submit"
            let characters = submits ? "\r" : value == "tab" ? "\t" : "\u{1b}"
            if let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: submits ? .command : [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: sheet.windowNumber, context: nil,
                characters: characters, charactersIgnoringModifiers: characters, isARepeat: false,
                keyCode: submits ? 36 : value == "tab" ? 48 : 53
            ) { NSApp.postEvent(event, atStart: false) }
        // Gives a real key event to the first responder of the window.
        case "key":
            guard let window = mount.root?.window,
                  let key = ["tab": ("\t", 48), "back-tab": ("\u{19}", 48), "space": (" ", 49), "return": ("\r", 36),
                             "down": ("\u{F701}", 125)][value]
            else { return }
            if let event = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: value == "back-tab" ? .shift : [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                characters: key.0, charactersIgnoringModifiers: key.0, isARepeat: false, keyCode: UInt16(key.1)
            ) {
                // GPUI runs this command inside an update, and takes no unused key until the update ends.
                DispatchQueue.main.async { window.sendEvent(event) }
            }
        // Prints what assistive technology reads in the window.
        case "accessibility":
            guard let window = mount.root?.window else { return }
            fixtureDescribe(window, depth: 0)
            let focused = window.accessibilityFocusedUIElement.map { fixtureRow($0, depth: 0) } ?? "none"
            try? FileHandle.standardError.write(contentsOf: Data("viewer axfocus \(focused)\n".utf8))
        // Leaves only the window's edge on the screen. Captures stay possible while another app is active,
        // also with Stage Manager. A window that is fully covered or off the screen stops drawing.
        case "backstage":
            guard let window = mount.root?.window, let screen = window.screen ?? NSScreen.main else { return }
            window.collectionBehavior.insert(.canJoinAllApplications)
            window.setFrameOrigin(NSPoint(x: screen.visibleFrame.maxX - 12, y: screen.visibleFrame.minY))
            window.orderFrontRegardless()
        case "page":
            document?.web?.evaluateJavaScript(value) { answer, error in
                let text = "viewer page=\(answer ?? error?.localizedDescription ?? "none")\n"
                try? FileHandle.standardError.write(contentsOf: Data(text.utf8))
            }
        default: return
        }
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
        let responder = window.firstResponder.map {
            "\(type(of: $0)):\(($0 as? NSButton)?.accessibilityLabel() ?? "")"
        } ?? "none"
        let report = "viewer native title=\(title) number=\(window.windowNumber) content=\(Int(content.width))x\(Int(content.height)) scale=\(scale) responder=\(responder)\n"
        let tabs = "viewer tabs number=\(window.windowNumber) count=\(window.tabGroup?.windows.count ?? 1) selected=\(window.tabGroup?.selectedWindow.map { $0 === window } ?? true) bar=\(window.tabGroup?.isTabBarVisible ?? false) covered=\(Int(content.height - window.contentLayoutRect.height))\n"
        try? FileHandle.standardError.write(contentsOf: Data(tabs.utf8))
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
            for line in ViewerNativeCards.of(mount.id).fixtureAccessibility {
                try? FileHandle.standardError.write(contentsOf: Data((line + "\n").utf8))
            }
            guard let document = mount.documents[mount.visible], let web = document.web else { return }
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
