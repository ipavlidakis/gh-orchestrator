import Foundation

/// App-local ABI messages. The native host alone turns these into sealed, signed v2 requests.
enum RustFrontendBackendRequest: Codable, Sendable {
    case status
    case configure(BackendXPCConfigurationChange)
    case refresh(BackendXPCDashboardCategory, afterMutation: Bool)
    case synchronize(wait: Bool)
    case dashboardChecks(reference: UUID, limit: Int)
    case read(BackendXPCRead)
    case write(BackendXPCWrite, command: UUID)
    /// Reads `gh` again and makes its account the session.
    case connectGitHubCLI

    var command: UUID? {
        if case .write(_, let id) = self { return id }
        return nil
    }

    var changesSession: Bool {
        if case .connectGitHubCLI = self { return true }
        return false
    }
}

enum RustFrontendBackendReply: Codable, Sendable {
    case ready(version: UInt16, capabilities: [BackendXPCCapability], account: String?)
    case acknowledged
    case feed(BackendXPCSubscriptionClient.State, dashboardReferences: [RustFrontendDashboardReference])
    case read(BackendXPCReadResult)
    case written(BackendXPCWriteResult)
    case authorized(account: String?)
}

struct RustFrontendDashboardReference: Codable, Equatable, Sendable {
    let address: BackendXPCAddress
    let handle: UUID
}

struct RustFrontendBackendSuccess: Codable, Sendable {
    let authority: UUID?
    let reply: RustFrontendBackendReply
}

/// Failure payloads carry typed data only. Transport and Security error descriptions can include
/// private data and never cross this interface.
enum RustFrontendBackendFailure: Error, Codable, Equatable, Sendable {
    case backend(BackendXPCFailure)
    case helperUnavailable
    case incompatibleHelper
    case connectionRejected
    case transport
    case sessionExpired
    case invalidSavedSession
    case sessionUnavailable
    case sessionSetupTimedOut
    case sessionRejected
    case gitHubCLI(GitHubCLI.Failure)

    init(_ error: any Error) {
        switch error {
        case let failure as Self: self = failure
        case is BackendXPCClient.MissingRequiredCapabilities: self = .incompatibleHelper
        case is BackendXPCMachConnection.SigningRejected: self = .connectionRejected
        case let failure as GitHubCLI.Failure: self = .gitHubCLI(failure)
        case let failure as BackendXPCFailure: self = .backend(failure)
        case is CancellationError: self = .backend(.cancelled)
        case XPCSessionControlError.expired: self = .sessionExpired
        case XPCSessionControlError.invalidCredential: self = .invalidSavedSession
        case XPCSessionControlError.unavailable: self = .sessionUnavailable
        case XPCSessionControlError.timedOut: self = .sessionSetupTimedOut
        case XPCSessionControlError.rejected: self = .sessionRejected
        default: self = .transport
        }
    }
}
