import Foundation

/// A safe, user-facing failure from Actions check diagnostics.
public enum ActionsCheckError: String, Codable, LocalizedError, Equatable, Sendable {
    case unsupportedCheck
    case logUnavailable
    case logExpired
    case logAccessDenied
    case logRedirectRejected
    case logRequestFailed
    case runChanged
    case retryLimitReached
    case retryNotPermitted
    case retryInProgress
    case retryUnconfirmed

    public var errorDescription: String? {
        switch self {
        case .unsupportedCheck: "GitHub could not identify an Actions job or workflow for this check."
        case .logUnavailable: "This job’s log is unavailable. It may have expired or the job may not have started."
        case .logExpired: "The temporary log link expired or was rejected. Load the log again for a new link."
        case .logAccessDenied: "GitHub denied access to this job’s log. Check your account’s Actions access."
        case .logRedirectRejected: "The log is hosted at an unsupported address. Open the job on GitHub."
        case .logRequestFailed: "The log request failed. Try again or open the job on GitHub."
        case .runChanged: "The workflow attempt or status changed. Reopen these details to see the current run."
        case .retryLimitReached: "This workflow reached GitHub’s retry limit."
        case .retryNotPermitted: "Retrying failed jobs requires repository write access and permission to rerun Actions."
        case .retryInProgress: "A retry request is already in progress for this workflow."
        case .retryUnconfirmed: "GitHub did not confirm the retry. Check the workflow on GitHub before trying again."
        }
    }
}
