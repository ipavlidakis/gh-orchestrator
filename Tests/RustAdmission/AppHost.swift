import AppKit

/// Hosts the signed tests without starting the menu bar, updater or real Keychain client.
@main
enum RustAdmissionAppHost {
    @MainActor
    static func main() {
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.run()
    }
}
