import GitHubCoreModels

struct BackendXPCViewerWrite: Codable, Equatable, Sendable {
    let address: BackendXPCAddress
    let operation: Operation

    enum Operation: Codable, Equatable, Sendable {
        case addComment(pullRequestID: String, body: String)
        case reply(threadID: String, body: String)
        case deleteComment(commentID: String)
        case setResolved(threadID: String, resolved: Bool)
        case setReaction(subjectID: String, content: PRReactionContent, added: Bool)
        case setDescriptionTask(offset: Int, checked: Bool, expectedBody: String)
        case updateText(title: String, body: String, expectedTitle: String, expectedBody: String)
        case requestReviewers(userIDs: [String])
        /// Adds and removes review requests. Requests that it does not name stay.
        case updateReviewers(addUserIDs: [String], addTeamIDs: [String], removeIDs: [String])
        /// `expected` is the displayed value. GitHub's current value must match it or the new one.
        case setAssignees(ids: [String], expected: [String])
        case setLabels(ids: [String], expected: [String])
        case setMilestone(id: String?, expected: String?)
        case addProjectItem(projectID: String)
        case removeProjectItem(projectID: String, itemID: String)
        case setProjectStatus(projectID: String, itemID: String, optionID: String?, expected: String?)
        case merge(PRMergeRequest)
        case setFileViewed(path: String, viewed: Bool, expected: PRDiffRevision)
        case addLineComment(selection: PRDiffLineSelection, body: String, expected: PRDiffRevision)
        case addFileComment(path: String, body: String, expected: PRDiffRevision)
        case submitReview(PRReviewSubmission)
        case updateLifecycle(action: PRLifecycleAction, expected: PRLifecycleStatus)
        case updateComment(PRCommentTarget, body: String, expected: PRCommentVersion)
    }

    var invalidation: BackendXPCScope { .pullRequest(address) }

    func accepts(_ value: BackendXPCViewerWriteResult) -> Bool {
        switch (operation, value) {
        case (.addComment, .comment), (.reply, .comment), (.deleteComment, .acknowledged),
             (.setResolved, .resolution), (.setReaction, .reaction), (.setDescriptionTask, .description),
             (.updateText, .text), (.requestReviewers, .reviewers), (.merge, .merge),
             (.updateReviewers, .reviewers), (.setAssignees, .metadata), (.setLabels, .metadata), (.setMilestone, .metadata),
             (.addProjectItem, .projectItem), (.removeProjectItem, .projectItem), (.setProjectStatus, .projectItem),
             (.setFileViewed, .acknowledged), (.addLineComment, .comment), (.addFileComment, .comment), (.submitReview, .review),
             (.updateLifecycle, .lifecycle), (.updateComment, .comment):
            true
        default:
            false
        }
    }
}

enum BackendXPCViewerWriteResult: Codable, Equatable, Sendable {
    case comment(PRComment)
    case acknowledged
    case resolution(PRThreadResolution)
    case reaction(PRReactionSubject)
    case description(PRDescriptionUpdate)
    case text(PRTextUpdate)
    case reviewers(PRReviewersUpdate)
    case metadata(PRMetadata)
    case projectItem(PRProjectUpdate)
    case merge(PRMergeUpdate)
    case review(PRActivity)
    case lifecycle(PRLifecycleStatus)
}
