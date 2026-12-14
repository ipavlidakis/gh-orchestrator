import Foundation

/// A formal review of one displayed pull request revision.
public struct PRReviewSubmission: Codable, Equatable, Sendable {
    /// The client caps line annotations at one page of GitHub review threads.
    public static let annotationLimit = 100

    public let revision: PRDiffRevision
    public let event: PRReviewEvent
    public let body: String
    public let annotations: [PRReviewAnnotation]

    /// Use the displayed base and head and select all annotation lines from that same diff.
    public init(revision: PRDiffRevision, event: PRReviewEvent, body: String, annotations: [PRReviewAnnotation]) {
        self.revision = revision
        self.event = event
        self.body = body
        self.annotations = annotations
    }

    /// Whether this review contains the text required by its outcome and valid annotation bodies.
    public var hasRequiredContent: Bool {
        guard annotations.count <= Self.annotationLimit, annotations.allSatisfy({ !$0.body.isBlankReviewText }) else { return false }
        switch event {
        case .comment: return !body.isBlankReviewText || !annotations.isEmpty
        case .approve: return true
        case .requestChanges: return !body.isBlankReviewText
        }
    }
}

extension String {
    fileprivate var isBlankReviewText: Bool { trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
}
