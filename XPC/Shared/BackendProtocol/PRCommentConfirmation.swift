import Foundation

/// The initiating draft and the comments already visible when its write started.
struct PRCommentConfirmation: Codable, Equatable, Sendable {
    let body: String
    let started: Date
    let knownIDs: Set<String>
}
