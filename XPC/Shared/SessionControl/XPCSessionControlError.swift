import Foundation

enum XPCSessionControlError: LocalizedError, Equatable {
    case unavailable
    case rejected
    case invalidCredential
    case expired

    var errorDescription: String? {
        switch self {
        case .unavailable: "The verified GitHub service connection is unavailable."
        case .rejected: "The verified GitHub service could not accept this session."
        case .invalidCredential: "The saved GitHub session is invalid."
        case .expired: "The GitHub session has expired. Sign in again to continue."
        }
    }
}
