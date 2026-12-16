#if RUST_BACKEND_FIXTURE_APP
import AppKit
import Foundation

/// Runs the signing specimens through the real bundled helper before normal app startup.
@main
enum RustBackendFixtureApp {
    @MainActor
    static func main() async {
        if ProcessInfo.processInfo.environment["GH_RUST_FRONTEND_HOSTED_FIXTURE"] == "1" {
            // XCTest supplies its own signed XPC composition and fixture stores. Start
            // AppKit for the hosted test bundle without constructing the product controller.
            let application = NSApplication.shared
            application.setActivationPolicy(.prohibited)
            application.run()
            return
        }
        if CommandLine.arguments.dropFirst().first == "--oauth-keychain-fixture" {
            do {
                try await RustOAuthAppAcceptance.run(Array(CommandLine.arguments.dropFirst(2)))
                exit(EXIT_SUCCESS)
            } catch ProofFailure.ownerBusy {
                print("REJECT owner busy before Keychain access")
                exit(73)
            } catch ProofFailure.operation(let operation, let status) {
                print("FAIL \(operation) OSStatus=\(status)")
                exit(EXIT_FAILURE)
            } catch ProofFailure.unexpectedResult(let scenario) {
                print("FAIL \(scenario)")
                exit(EXIT_FAILURE)
            } catch {
                print("FAIL signed OAuth app fixture")
                exit(EXIT_FAILURE)
            }
        }
        let capabilities: Set<BackendXPCCapability>
        switch CommandLine.arguments.last {
        case "--expect-rust-fixture-peer-denial": capabilities = [.rustFixture]
        case "--expect-rust-oauth-fixture-peer-denial": capabilities = [.rustOAuthFixture]
        case "--expect-rust-dashboard-fixture-peer-denial": capabilities = [.rustDashboardFixture]
        case "--expect-rust-settings-fixture-peer-denial": capabilities = [.rustSettingsFixture]
        case "--expect-rust-viewer-files-fixture-peer-denial": capabilities = [.rustViewerFilesFixture]
        case "--expect-rust-dashboard-actions-fixture-peer-denial": capabilities = [.rustDashboardActionsFixture]
        case "--expect-rust-viewer-actions-fixture-peer-denial": capabilities = [.rustViewerActionsFixture]
        case "--expect-rust-viewer-conversation-fixture-peer-denial": capabilities = [.rustViewerConversationFixture]
        case "--expect-rust-viewer-fresh-reads-fixture-peer-denial":
            capabilities = [.rustViewerConversationFixture, .rustViewerFreshReadsFixture, .pullRequests]
        case "--expect-rust-viewer-writes-fixture-peer-denial":
            capabilities = [.rustViewerConversationFixture, .rustViewerFreshReadsFixture, .rustViewerWritesFixture, .pullRequests]
#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
        case "--expect-rust-actions-writes-fixture-peer-denial":
            capabilities = [.rustDashboardActionsFixture, .rustActionsWritesFixture, .actions]
#endif
        case "--expect-rust-scheduler-fixture-peer-denial": capabilities = [.rustSchedulerFixture]
        default:
            GHOrchestratorApp.main()
            return
        }
        guard let identity = XPCPeerIdentity() else { exit(2) }
        let client = BackendXPCClient(requiredCapabilities: capabilities) { _, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: identity.identifier),
                requirement: identity.requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self),
                onLoss: onLoss
            )
        }
        do {
            _ = try await client.ready()
            await client.shutdown()
            print("Unexpected signing specimen negotiation")
            exit(1)
        } catch BackendXPCFailure.unavailable {
            // A valid hello with missing capability is a different control.
            await client.shutdown()
            print("Signing specimen connected without the Rust fixture capability")
            exit(1)
        } catch {
            await client.shutdown()
            print("Signing specimen rejected before provisioning")
        }
    }
}
#endif
