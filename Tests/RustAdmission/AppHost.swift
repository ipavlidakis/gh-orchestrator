import AppKit
import GHOrchestratorCore

/// Hosts the signed tests without starting the menu bar, updater or real Keychain client.
@main
enum RustAdmissionAppHost {
    @MainActor
    static func main() async {
        if CommandLine.arguments.count == 2, let expected = Denial(rawValue: CommandLine.arguments[1]) {
            await verifyDenial(expected)
            return
        }
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.run()
    }

    private enum Denial: String {
        case missing = "--expect-helper-absent"
        case capability = "--expect-helper-without-rust"
        case signing = "--expect-signing-denial"

        func accepts(_ result: RustFrontendBackendFailure) -> Bool {
            switch self {
            case .missing: result == .helperUnavailable
            case .capability: result == .incompatibleHelper
            case .signing: result == .connectionRejected || result == .backend(.disconnected)
            }
        }
    }

    @MainActor
    private static func verifyDenial(_ expected: Denial) async {
        let host = RustFrontendBackendHost.forLaunch(credentials: .init(store: RefuseCredential()), configuration: nil)
        do {
            _ = try await host.connection.requestContext()
            print("Unexpected authenticated context")
            exit(EXIT_FAILURE)
        } catch {
            let failure = RustFrontendBackendFailure(error)
            await host.connection.disconnect()
            print("Signed admission fixture: \(expected.rawValue) → \(failure)")
            exit(expected.accepts(failure) ? EXIT_SUCCESS : EXIT_FAILURE)
        }
    }

    private struct RefuseCredential: GitHubCredentialStore {
        func loadSession() throws -> GitHubSession? { throw UnexpectedCredentialAccess() }
        func saveSession(_ session: GitHubSession) throws { throw UnexpectedCredentialAccess() }
        func deleteSession() throws { throw UnexpectedCredentialAccess() }
    }

    private struct UnexpectedCredentialAccess: Error {}
}
