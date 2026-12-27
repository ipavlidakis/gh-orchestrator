import Foundation
import GitHubCoreModels

/// App-local ABI messages. The native host alone turns these into sealed, signed v2 requests.
enum RustFrontendBackendRequest: Codable, Sendable {
    case status
    case configure(BackendXPCConfigurationChange)
    case refresh(BackendXPCDashboardCategory, afterMutation: Bool)
    case synchronize(wait: Bool)
    case dashboardChecks(reference: UUID, limit: Int)
    case read(BackendXPCRead)
    case write(BackendXPCWrite, command: UUID)
    case authorize
    case signOut
    case checkGitHubCLI
    case connectGitHubCLI

    var command: UUID? {
        if case .write(_, let id) = self { return id }
        return nil
    }

    var changesSession: Bool {
        switch self {
        case .authorize, .signOut, .connectGitHubCLI: true
        default: false
        }
    }
}

/// Names the active credential. The value never identifies the credential itself.
enum RustFrontendCredentialSource: String, Codable, Sendable {
    case oauth, gitHubCLI
}

enum RustFrontendBackendReply: Codable, Sendable {
    case ready(
        version: UInt16, capabilities: [BackendXPCCapability], account: String?, source: RustFrontendCredentialSource
    )
    /// No failure means that a usable login exists.
    case gitHubCLI(failure: GitHubCLI.Failure?, selected: Bool)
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

struct RustFrontendDevicePrompt: Codable, Sendable {
    let code: String
    let verificationURL: URL
}

/// Failure payloads carry typed data only. Transport and Security error descriptions can include
/// private data and never cross this interface.
enum RustFrontendBackendFailure: Error, Codable, Equatable, Sendable {
    case backend(BackendXPCFailure)
    case helperUnavailable
    case incompatibleHelper
    case connectionRejected
    case transport
    case missingOAuthConfiguration
    case authorizationDenied
    case deviceCodeExpired
    case authorizationFailed
    case sessionExpired
    case invalidSavedSession
    case sessionUnavailable
    case sessionSetupTimedOut
    case sessionRejected
    case persistenceRecoveryFailed
    case gitHubCLI(GitHubCLI.Failure)

    init(_ error: any Error) {
        switch error {
        case let failure as Self: self = failure
        case is BackendXPCClient.MissingRequiredCapabilities: self = .incompatibleHelper
        case is BackendXPCMachConnection.SigningRejected: self = .connectionRejected
        case let failure as GitHubCLI.Failure: self = .gitHubCLI(failure)
        case let failure as BackendXPCFailure: self = .backend(failure)
        case is CancellationError: self = .backend(.cancelled)
        case GitHubDeviceAuthorizationError.accessDenied: self = .authorizationDenied
        case GitHubDeviceAuthorizationError.expiredToken: self = .deviceCodeExpired
        case is GitHubDeviceAuthorizationError: self = .authorizationFailed
        case XPCSessionControlError.expired: self = .sessionExpired
        case XPCSessionControlError.invalidCredential: self = .invalidSavedSession
        case XPCSessionControlError.unavailable: self = .sessionUnavailable
        case XPCSessionControlError.timedOut: self = .sessionSetupTimedOut
        case XPCSessionControlError.rejected: self = .sessionRejected
        case XPCSessionControlError.persistenceRecoveryFailed: self = .persistenceRecoveryFailed
        default: self = .transport
        }
    }
}
