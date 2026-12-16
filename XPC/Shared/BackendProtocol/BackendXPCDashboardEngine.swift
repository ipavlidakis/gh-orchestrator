#if !RUST_ONLY_BACKEND
import Foundation

/// A launch-only choice for the dashboard read inside the bundled helper.
enum BackendXPCDashboardEngine: String, Codable, Sendable {
    case swift
    case rust

    static func forLaunch(environment: [String: String] = ProcessInfo.processInfo.environment) -> Self {
#if RUST_DASHBOARD_FIXTURE
        environment["GH_ORCHESTRATOR_DASHBOARD_ENGINE"].flatMap(Self.init(rawValue:)) ?? .swift
#else
        .swift
#endif
    }
}
#endif
