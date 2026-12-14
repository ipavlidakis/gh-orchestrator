import Foundation

enum XPCSessionControlError: LocalizedError, Equatable {
    case unavailable
    case timedOut
    case rejected
    case invalidCredential
    case expired

    var errorDescription: String? {
        switch self {
        case .unavailable: "The verified GitHub service connection is unavailable."
        case .timedOut: "The verified GitHub service did not respond in time to set up the session."
        case .rejected: "The verified GitHub service could not accept this session."
        case .invalidCredential: "The saved GitHub session is invalid."
        case .expired: "The GitHub session has expired. Sign in again to continue."
        }
    }
}
