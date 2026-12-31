import AppKit

/// Look Up, Share and Speech of the text that the drawn Conversation selects.
@MainActor
private enum ViewerTextServices {
    /// The voice of "Spoken Content", as the Speech menu of a text view uses.
    static let voice = NSSpeechSynthesizer()
    static var picker: NSSharingServicePicker?

    /// A place from the top left corner of a view, in its own coordinates.
    static func place(_ x: Double, _ y: Double, in view: NSView) -> NSPoint {
        NSPoint(x: x, y: view.isFlipped ? y : view.bounds.height - y)
    }
}

@_cdecl("gh_viewer_look_up")
func ghViewerLookUp(_ root: UnsafeMutableRawPointer, _ text: UnsafePointer<CChar>, _ x: Double, _ y: Double) {
    let text = String(cString: text)
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        let point = ViewerTextServices.place(x, y, in: view)
        // The caller is inside a GPUI update, which the panel must not interrupt.
        DispatchQueue.main.async {
            view.showDefinition(for: NSAttributedString(string: text), at: point)
        }
    }
}

@_cdecl("gh_viewer_share")
func ghViewerShare(_ root: UnsafeMutableRawPointer, _ text: UnsafePointer<CChar>, _ x: Double, _ y: Double) {
    let text = String(cString: text)
    MainActor.assumeIsolated {
        let view = Unmanaged<NSView>.fromOpaque(root).takeUnretainedValue()
        let point = ViewerTextServices.place(x, y, in: view)
        DispatchQueue.main.async {
            let picker = NSSharingServicePicker(items: [text])
            ViewerTextServices.picker = picker
            picker.show(relativeTo: NSRect(origin: point, size: NSSize(width: 1, height: 1)), of: view, preferredEdge: .minY)
        }
    }
}

@_cdecl("gh_viewer_speak")
func ghViewerSpeak(_ text: UnsafePointer<CChar>) {
    let text = String(cString: text)
    MainActor.assumeIsolated { _ = ViewerTextServices.voice.startSpeaking(text) }
}

@_cdecl("gh_viewer_stop_speaking")
func ghViewerStopSpeaking() {
    MainActor.assumeIsolated { ViewerTextServices.voice.stopSpeaking() }
}

@_cdecl("gh_viewer_speaking")
func ghViewerSpeaking() -> Bool {
    MainActor.assumeIsolated { ViewerTextServices.voice.isSpeaking }
}
