#if RUST_BACKEND_FIXTURE_APP
import Foundation

/// Runs the signing specimens through the real bundled helper before normal app startup.
@main
enum RustBackendFixtureApp {
    @MainActor
    static func main() async {
        let capability: BackendXPCCapability
        switch CommandLine.arguments.last {
        case "--expect-rust-fixture-peer-denial": capability = .rustFixture
        case "--expect-rust-oauth-fixture-peer-denial": capability = .rustOAuthFixture
        case "--expect-rust-dashboard-fixture-peer-denial": capability = .rustDashboardFixture
        case "--expect-rust-settings-fixture-peer-denial": capability = .rustSettingsFixture
        default:
            GHOrchestratorApp.main()
            return
        }
        guard let identity = XPCPeerIdentity() else { exit(2) }
        let client = BackendXPCClient(requiredCapabilities: [capability]) { _, onLoss in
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
