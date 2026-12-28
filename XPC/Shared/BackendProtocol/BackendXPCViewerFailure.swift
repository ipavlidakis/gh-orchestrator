import Foundation
import GitHubCoreModels

enum BackendXPCViewerFailure: Codable, Equatable, Sendable {
    case diffRevisionChanged
    case actionRejected(PRActionRejection)
    case reviewRejected(PRReviewRejection)
    /// `requestID` is GitHub's reference for the response, limited to a short hexadecimal token.
    case fileViewedGraphQL(
        stage: FileViewedStage, reason: FileViewedReason, code: FileViewedCode? = nil, requestID: String? = nil
    )
    case gitHub(BackendXPCViewerGitHubFailure, viewedStage: FileViewedStage? = nil)

    /// The token lacks a scope that only this operation needs. The rest of the pull request stays usable.
    case scopeMissing(Scope)

    enum Scope: String, Codable, Sendable {
        case project, readOrg
    }

    enum FileViewedStage: String, Codable, Sendable {
        case preflight, mutation
    }

    enum FileViewedReason: String, Codable, Sendable {
        case accessDenied, targetUnavailable, rejected, oauthAppRestricted, samlRequired, ipNotAllowed

        /// A reason from another version is a denial this version cannot explain.
        init(from decoder: any Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .accessDenied
        }
    }

    /// GitHub's GraphQL error code.
    enum FileViewedCode: String, Codable, Sendable {
        case unknown, forbidden, unauthorized, insufficientScopes, notFound, unprocessable

        init(from decoder: any Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
        }
    }

    /// The helper started a Viewed POST but could not confirm its outcome.
    enum FileViewedPost: Codable, Equatable, Sendable {
        case transport
        case httpStatus(Int)
        case responseTooLarge
        case noReceipt
    }
}

/// Carries only bounded, typed GitHub failure information across the viewer wire.
enum BackendXPCViewerGitHubFailure: Codable, Equatable, LocalizedError, Sendable {
    case missingSession
    case transportUnavailable
    case httpStatus(Int)
    case graphQLRejected
    case invalidResponse
    case throttled(BackendXPCThrottle)

    init(_ error: GitHubAPIClientError) {
        switch error {
        case .missingSession:
            self = .missingSession
        case .transportFailed:
            self = .transportUnavailable
        case .requestFailed(let status, _):
            self = (100...599).contains(status) ? .httpStatus(status) : .invalidResponse
        case .graphQLRequestFailed:
            self = .graphQLRejected
        case .invalidResponse:
            self = .invalidResponse
        case .rateLimited(let limit):
            let bucket: BackendXPCThrottle.Bucket
            if limit.kind == .secondary {
                bucket = .secondary
            } else if limit.resource == "graphql" || limit.statusCode == 200 {
                bucket = .graphQL
            } else {
                bucket = .rest
            }
            self = .throttled(BackendXPCThrottle(bucket: bucket, retryAt: limit.retryAt))
        }
    }

    var errorDescription: String? {
        switch self {
        case .missingSession:
            "Sign in to GitHub and reopen this pull request."
        case .transportUnavailable:
            "Check your network connection and try again."
        case .httpStatus(let status) where status == 401 || status == 403 || status == 404:
            "Check your GitHub session and access to this pull request."
        case .httpStatus:
            "Refresh this pull request before trying again."
        case .graphQLRejected:
            "Refresh this pull request and check your permissions."
        case .invalidResponse:
            "Refresh this pull request and try again."
        case .throttled(let throttle):
            if let retryAt = throttle.retryAt {
                "GitHub is limiting requests. Try again after \(retryAt.formatted(date: .omitted, time: .shortened))."
            } else {
                "GitHub is limiting requests. Wait before trying again."
            }
        }
    }
}
