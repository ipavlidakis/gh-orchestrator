import Foundation

/// Backend ownership is selected once, before the app creates authenticated services.
enum BackendLaunchSelection: String {
    case inProcess = "in-process"
    case xpc
    case rustXPC = "rust-xpc"

    var usesRustRuntime: Bool { self == .rustXPC }

    private static let defaultBackend: Self = {
#if RUST_BACKEND_RELEASE
        .rustXPC
#else
        .inProcess
#endif
    }()

    static func forLaunch(
        defaults: UserDefaults = .standard, environment: [String: String] = ProcessInfo.processInfo.environment
    ) -> Self {
        environment["GH_ORCHESTRATOR_BACKEND"].flatMap(Self.init(rawValue:))
            ?? defaults.string(forKey: "GitHubBackend").flatMap(Self.init(rawValue:))
            ?? defaultBackend
    }
}
