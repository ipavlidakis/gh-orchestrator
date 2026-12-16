import Foundation
import GitHubCoreModels
import Observation

@MainActor
@Observable
final class PRReviewDraft {
    struct PostedReview {
        let revision: PRDiffRevision
        let url: URL?
    }

    var isPresented = false
    var revision: PRDiffRevision?
    var event = PRReviewEvent.comment
    var body = ""
    var annotations: [PRReviewAnnotation] = []
    var uncertain: PullRequestReviewPending?
    var requiresRefresh = false
    var error: String?
    var postedReview: PostedReview?

    var request: PRReviewSubmission? {
        revision.map { PRReviewSubmission(revision: $0, event: event, body: body, annotations: annotations) }
    }

    func setAnnotation(_ selection: PRDiffLineSelection, body: String) {
        let annotation = PRReviewAnnotation(selection: selection, body: body)
        if let index = annotations.firstIndex(where: { $0.selection == selection }) {
            annotations[index] = annotation
        } else {
            annotations.append(annotation)
        }
    }

    func clear() {
        isPresented = false
        revision = nil
        event = .comment
        body = ""
        annotations = []
        uncertain = nil
        requiresRefresh = false
        error = nil
    }
}
