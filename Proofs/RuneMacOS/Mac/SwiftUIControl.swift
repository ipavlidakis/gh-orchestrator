import AppKit
import SwiftUI

@MainActor
private final class FixtureDocument {
    let handle: UnsafeMutableRawPointer

    init?(_ kind: Int, revision: UInt64) {
        guard let handle = proof_make_document(Int32(kind), revision, controlAction) else { return nil }
        self.handle = handle
    }

    var view: NSView {
        Unmanaged<NSView>.fromOpaque(proof_document_view(handle)).takeUnretainedValue()
    }

    deinit {
        proof_release_document(handle)
    }
}

private struct DocumentView: NSViewRepresentable {
    let document: FixtureDocument

    func makeNSView(context: Context) -> NSView { document.view }
    func updateNSView(_ view: NSView, context: Context) {}
}

private final class ControlPanel: NSPanel {
    override var canBecomeKey: Bool { true }
}

@MainActor
private final class Control: NSObject, ObservableObject, NSWindowDelegate {
    static let shared = Control()
    private var dashboard: NSPanel?
    private var settings: NSWindow?
    private var viewer: NSWindow?
    @Published var dock = false {
        didSet { proof_sync_dock(dock) }
    }
    @Published var more = false
    @Published var files = false
    @Published var draft = ""
    @Published var composing = false
    @Published var selection = ""
    @Published var rejected = false
    @Published var accepted = false
    @Published var error = false
    @Published private var installed: [Bool: FixtureDocument] = [:]
    private var revision: UInt64 = 0

    var document: FixtureDocument? { installed[files] }

    func run() {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        switch ProcessInfo.processInfo.environment["GHO_PROOF_APPEARANCE"] {
        case "dark": app.appearance = NSAppearance(named: .darkAqua)
        case "light": app.appearance = NSAppearance(named: .aqua)
        default: break
        }
        proof_install_status_item(controlAction)
        prepareDashboard()
        app.run()
        proof_remove_status_item()
    }

    private func prepareDashboard() {
        let window = ControlPanel(contentRect: NSRect(x: 0, y: 0, width: 440, height: 152),
                             styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        window.title = "Toolkit dashboard"
        window.isFloatingPanel = true
        window.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary]
        window.hidesOnDeactivate = false
        window.becomesKeyOnlyIfNeeded = false
        window.isOpaque = false
        window.backgroundColor = .clear
        window.hasShadow = true
        window.contentView = NSHostingView(rootView: ControlDashboard(model: self))
        dashboard = window
        proof_watch_window(Unmanaged.passUnretained(window.contentView!).toOpaque(), Int32(ProofDashboard))
        proof_log("dashboard-prewarmed")
    }

    private func makeWindow<Content: View>(_ title: String, _ size: NSSize, _ content: Content, role: Int) -> NSWindow {
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable],
                              backing: .buffered, defer: false)
        window.title = title
        window.isReleasedWhenClosed = false
        window.delegate = self
        let host = NSHostingView(rootView: content)
        window.contentView = host
        window.setContentSize(size)
        window.center()
        proof_watch_window(Unmanaged.passUnretained(host).toOpaque(), Int32(role))
        return window
    }

    func showSettings() {
        hideDashboard()
        proof_log("settings-requested")
        if settings == nil {
            settings = makeWindow("Toolkit Settings", NSSize(width: 820, height: 620),
                                  ControlSettings(model: self), role: ProofPreferences)
        }
        settings?.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    func openViewer(showFiles: Bool) {
        hideDashboard()
        proof_log("viewer-requested")
        if viewer == nil {
            viewer = makeWindow("Toolkit pull request", NSSize(width: 960, height: 640),
                                ControlViewer(model: self), role: ProofViewer)
        }
        if installed.isEmpty {
            revision += 1
        }
        viewer?.makeKeyAndOrderFront(nil)
        NSApp.activate()
        select(showFiles)
    }

    func select(_ files: Bool) {
        if files { proof_log("files-requested") }
        self.files = files
        if installed[files] == nil {
            installed[files] = FixtureDocument(files ? ProofFiles : ProofConversation, revision: revision)
        }
    }

    func replace() {
        installed.values.forEach { proof_hold_document_callback($0.handle) }
        installed.removeAll()
        revision += 1
        selection = ""
        error = false
        select(files)
    }

    func closeViewer() { viewer?.close() }

    func windowWillClose(_ notification: Notification) {
        if notification.object as? NSWindow === viewer {
            revision += 1
            installed.removeAll()
            selection = ""
            draft = ""
            rejected = false
            accepted = false
            error = false
            proof_log("viewer-closed")
        }
    }

    private func showDashboard() {
        guard let dashboard else { return }
        let anchor = proof_dashboard_anchor(440, 152)
        guard anchor.valid, let primary = NSScreen.screens.first else { return }
        let point = NSPoint(x: NSMinX(primary.frame) + anchor.x, y: NSMaxY(primary.frame) - anchor.y)
        dashboard.setFrameTopLeftPoint(point)
        dashboard.makeKeyAndOrderFront(nil)
    }

    private func hideDashboard() {
        if dashboard?.isVisible == true {
            dashboard?.orderOut(nil)
            proof_log("dashboard-dismissed")
        }
        more = false
    }

    private func capture() {
        guard let directory = ProcessInfo.processInfo.environment["GHO_PROOF_SHOTS"] else { return }
        let targets = [(dashboard as NSWindow?, "control-dashboard.png"),
                       (settings, "control-settings.png"), (viewer, "control-viewer.png")]
        for (window, name) in targets {
            guard let window, window.isVisible, let view = window.contentView,
                  let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { continue }
            view.cacheDisplay(in: view.bounds, to: bitmap)
            if let png = bitmap.representation(using: .png, properties: [:]) {
                let destination = URL(fileURLWithPath: directory).appendingPathComponent(name)
                try? png.write(to: destination, options: .atomic)
            }
        }
        if let document, viewer?.isVisible == true { proof_capture_document(document.handle) }
    }

    func action(_ action: Int32, source: Int32, revision: UInt64, values: [Int32]) {
        switch Int(action) {
        case ProofStatus:
            if dashboard?.isVisible == true { hideDashboard() } else { showDashboard() }
        case ProofSettings: showSettings()
        case ProofDismiss: hideDashboard()
        case ProofDriveOpen: showDashboard()
        case ProofDriveFiles: openViewer(showFiles: true)
        case ProofDriveConversation: openViewer(showFiles: false)
        case ProofDriveCapture: capture()
        case ProofDriveReplace: replace()
        case ProofDriveReview: composing = true
        case ProofDriveClose: closeViewer()
        case ProofDriveQuit: NSApp.terminate(nil)
        default:
            guard revision == self.revision else { return }
            switch Int(action) {
            case ProofReply: composing = true
            case ProofSelection:
                let side = values[2] == 1 ? "old" : "new"
                selection = "\(side) lines \(values[0])–\(values[1])"
            case ProofClearSelection: selection = ""
            case ProofUsefulDiff: proof_log("useful-diff")
            case ProofDocumentError:
                error = true
                proof_log("document-error")
            default: break
            }
        }
    }
}

private let controlAction: ProofAction = { action, source, revision, a, b, c, d in
    MainActor.assumeIsolated {
        Control.shared.action(action, source: source, revision: revision, values: [a, b, c, d])
    }
}

private struct ControlDashboard: View {
    @ObservedObject var model: Control

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Needs my review").font(.system(size: 13, weight: .semibold))
                Spacer()
                Button("More") { model.more.toggle() }
            }
            HStack {
                Button("Add a fixture line") { model.openViewer(showFiles: false) }
                Text("fixture/project #1 · Ready").font(.system(size: 11.5)).foregroundStyle(.secondary)
            }
            if model.more {
                HStack {
                    Button("Settings…") { model.showSettings() }
                    Button("Quit") { NSApp.terminate(nil) }
                }
            }
            Spacer(minLength: 0)
        }
        .padding(14)
        .frame(width: 440, height: 152)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
    }
}

private struct ControlSettings: View {
    @ObservedObject var model: Control

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("General").font(.system(size: 15, weight: .semibold))
            Toggle("Show Dock icon", isOn: $model.dock)
            Text("Closing the last window restores this setting.").foregroundStyle(.secondary)
            Spacer()
        }
        .padding(14)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

private struct ControlViewer: View {
    @ObservedObject var model: Control
    @FocusState private var draftFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Add a fixture line").font(.system(size: 14, weight: .semibold))
            HStack {
                Button("Conversation") { model.select(false) }
                Button("Files changed") { model.select(true) }
                Spacer()
                Button("Review") { model.composing = true }
            }
            .padding(.bottom, 9) // Match the Rune arm’s document viewport at 960 × 640.
            if let document = model.document {
                DocumentView(document: document).id(ObjectIdentifier(document))
            } else {
                Color.clear
            }
            HStack {
                if model.files && !model.selection.isEmpty {
                    Button("Review selected lines") { model.composing = true }
                }
                Text(model.error ? "Could not render the fixture document" :
                    model.accepted ? "Fixture review saved" : model.selection)
                Spacer()
                Button("Change revision") { model.replace() }
                Button("Close") { model.closeViewer() }
            }
        }
        .padding(14)
        .sheet(isPresented: $model.composing) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Submit review").font(.headline)
                TextEditor(text: $model.draft).accessibilityLabel("Review comment")
                    .focused($draftFocused)
                if model.rejected { Text("Fixture submission failed. Your draft is still here.") }
                HStack {
                    Button("Cancel") { model.composing = false }
                    Button("Submit review") {
                        if model.rejected {
                            model.accepted = true
                            model.rejected = false
                            model.draft = ""
                            model.composing = false
                        } else {
                            model.rejected = true
                            draftFocused = true
                        }
                    }.disabled(model.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .padding(14)
            .frame(width: 480, height: 260)
            .onAppear { draftFocused = true }
        }
    }
}

@main
struct SwiftUIControl {
    @MainActor static func main() { Control.shared.run() }
}
