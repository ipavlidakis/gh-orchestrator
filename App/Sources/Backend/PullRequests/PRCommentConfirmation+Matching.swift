import Foundation
import GitHubCoreModels

extension PRCommentConfirmation {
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
