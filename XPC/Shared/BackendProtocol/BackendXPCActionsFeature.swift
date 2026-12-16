import Foundation
import GitHubCoreModels

enum BackendXPCActionsOrigin: Codable, Equatable, Sendable {
    case dashboard(BackendXPCReference)
    case viewer(BackendXPCReference)

    var reference: BackendXPCReference {
        switch self {
        case .dashboard(let reference), .viewer(let reference): reference
        }
    }
}

/// A selection issued by the service with diagnostics for an already displayed PR head.
struct BackendXPCActionsSelection: Codable, Equatable, Sendable {
    let id: UUID
    let address: BackendXPCAddress
}

enum BackendXPCActionsRead: Codable, Equatable, Sendable {
    case details(BackendXPCActionsOrigin, target: ActionsCheckTarget)
    case jobLog(BackendXPCActionsSelection)
    case confirmRetry(BackendXPCActionsSelection, command: UUID)

    var reference: BackendXPCReference? {
        guard case .details(let origin, _) = self else { return nil }
        return origin.reference
    }

    func accepts(_ value: BackendXPCActionsReadResult) -> Bool {
        switch (self, value) {
        case (.details(let origin, _), .details(let selection, _)):
            selection.address == origin.reference.address
        case (.jobLog, .jobLog(let log)):
            log.text.utf8.count <= 3 * BackendXPCLogChunk.maximumBytes
        case (.confirmRetry, .retryConfirmed): true
        default: false
        }
    }
}

enum BackendXPCActionsReadResult: Codable, Equatable, Sendable {
    case details(BackendXPCActionsSelection, ActionsCheckDetails.Presentation)
    case jobLog(ActionsJobLog)
    case retryConfirmed(Bool)
}

enum BackendXPCActionsWrite: Codable, Equatable, Sendable {
    case rerunFailedJobs(BackendXPCActionsSelection, command: UUID)

    var reference: BackendXPCReference? { nil }

    var commandID: UUID {
        switch self {
        case .rerunFailedJobs(_, let command): command
        }
    }

    var invalidation: BackendXPCScope {
        switch self {
        case .rerunFailedJobs(let selection, _): .actions(selection.address)
        }
    }

    func accepts(_ value: BackendXPCActionsWriteResult) -> Bool {
        switch (self, value) {
        case (.rerunFailedJobs, .rerunAccepted): true
        }
    }
}

enum BackendXPCActionsWriteResult: Codable, Equatable, Sendable {
    case rerunAccepted
}

enum BackendXPCActionsFailure: LocalizedError, Codable, Equatable, Sendable {
    case diagnostics(ActionsCheckError)
    case requestStatus(Int)
    case unavailable

    var errorDescription: String? {
        switch self {
        case .diagnostics(let error): error.localizedDescription
        case .requestStatus(401): "GitHub rejected the Actions request. Sign in again."
        case .requestStatus(403): "GitHub denied the Actions request. Check your account permissions."
        case .requestStatus(let status): "GitHub could not load Actions details (HTTP \(status))."
        case .unavailable: "GitHub could not load Actions details. Try again or open the job on GitHub."
        }
    }
}
