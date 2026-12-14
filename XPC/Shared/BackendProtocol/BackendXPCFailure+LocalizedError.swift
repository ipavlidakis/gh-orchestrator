import Foundation

extension BackendXPCFailure: LocalizedError {
    var errorDescription: String? {
        switch self {
        case .incompatibleVersion:
            "The GitHub service version is incompatible. Quit and reopen GHOrchestrator."
        case .disconnected:
            "The GitHub service disconnected. Try again."
        case .signedOut:
            "Sign in to GitHub again to continue."
        case .denied:
            "GitHub denied this request. Check your account permissions."
        case .missingHead:
            "GitHub did not provide the pull request head. Refresh and try again."
        case .expiredReference, .staleReference, .staleGeneration:
            "The displayed GitHub data changed. Refresh and try again."
        case .cancelled:
            "The GitHub request was canceled."
        case .throttled(let throttle):
            if let date = throttle.retryAt {
                "GitHub rate limited this request. Try again after \(date.formatted(date: .omitted, time: .shortened))."
            } else {
                "GitHub rate limited this request. Try again later."
            }
        case .responseTooLarge:
            "The GitHub result is too large to display."
        case .capacityExceeded, .alreadySubmitted:
            "The GitHub service is busy. Try again."
        case .uncertain:
            "GitHub may have received this action. Refresh to check the outcome before trying again."
        case .invalidMessage, .unavailable, .viewer:
            "The GitHub service could not complete this request."
        case .dashboard(let failure):
            failure.errorDescription
        case .settings(let failure):
            failure.errorDescription
        case .actions(let failure):
            failure.errorDescription
        }
    }
}
