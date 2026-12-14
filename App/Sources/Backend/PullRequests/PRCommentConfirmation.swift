import Foundation
import GitHubCore

/// A comment that GitHub may have saved without returning its node ID.
struct PRCommentConfirmation: Sendable {
    let body: String
    let started: Date
    let knownIDs: Set<String>

    func match(in comments: [PRComment]) -> PRComment? {
        // GitHub timestamps have second precision.
        let earliest = started.addingTimeInterval(-1)
        let matches = comments.filter {
            !knownIDs.contains($0.id) && $0.viewerDidAuthor == true && $0.createdAt >= earliest &&
            $0.body.utf8.elementsEqual(body.utf8)
        }
        return matches.count == 1 ? matches.first : nil
    }
}
