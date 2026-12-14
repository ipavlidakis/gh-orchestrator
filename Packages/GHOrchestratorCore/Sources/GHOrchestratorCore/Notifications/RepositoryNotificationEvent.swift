import Foundation

public struct RepositoryNotificationEvent: Codable, Equatable, Identifiable, Sendable {
    public let trigger: RepositoryNotificationTrigger
    public let repository: ObservedRepository
    public let pullRequestNumber: Int
    public let pullRequestTitle: String
    public let pullRequestURL: URL
    public let targetURL: URL
    public let authorLogin: String?
    public let commentBodyText: String?
    public let commentFilePath: String?
    public let commentAuthorLogin: String?
    public let workflowRunID: Int?
    public let workflowRunAttempt: Int?
    public let workflowName: String?
    public let workflowConclusion: String?
    public let workflowJobID: Int?
    public let workflowJobName: String?
    public let workflowJobConclusion: String?

    public var id: String {
        switch trigger {
        case .pullRequestCreated:
            return "\(repository.normalizedLookupKey)#\(pullRequestNumber):created"
        case .approval:
            return "\(repository.normalizedLookupKey)#\(pullRequestNumber):approval"
        case .changesRequested:
            return "\(repository.normalizedLookupKey)#\(pullRequestNumber):changes-requested"
        case .newUnresolvedReviewComment:
            return "\(repository.normalizedLookupKey)#\(pullRequestNumber):comment:\(targetURL.absoluteString)"
        case .workflowRunCompleted:
            return "\(repository.normalizedLookupKey)#\(pullRequestNumber):workflow:\(workflowRunID ?? 0):attempt:\(workflowRunAttempt ?? 0):completed:\(workflowConclusion ?? "none")"
        case .workflowJobCompleted:
            return "\(repository.normalizedLookupKey)#\(pullRequestNumber):workflow:\(workflowRunID ?? 0):attempt:\(workflowRunAttempt ?? 0):job:\(workflowJobID ?? 0):completed:\(workflowJobConclusion ?? "none")"
        }
    }

    public init(
        trigger: RepositoryNotificationTrigger,
        repository: ObservedRepository,
        pullRequestNumber: Int,
        pullRequestTitle: String,
        pullRequestURL: URL,
        targetURL: URL,
        authorLogin: String? = nil,
        commentBodyText: String? = nil,
        commentFilePath: String? = nil,
        commentAuthorLogin: String? = nil,
        workflowRunID: Int? = nil,
        workflowRunAttempt: Int? = nil,
        workflowName: String? = nil,
        workflowConclusion: String? = nil,
        workflowJobID: Int? = nil,
        workflowJobName: String? = nil,
        workflowJobConclusion: String? = nil
    ) {
        self.trigger = trigger
        self.repository = repository
        self.pullRequestNumber = pullRequestNumber
        self.pullRequestTitle = pullRequestTitle
        self.pullRequestURL = pullRequestURL
        self.targetURL = targetURL
        self.authorLogin = authorLogin
        self.commentBodyText = commentBodyText
        self.commentFilePath = commentFilePath
        self.commentAuthorLogin = commentAuthorLogin
        self.workflowRunID = workflowRunID
        self.workflowRunAttempt = workflowRunAttempt
        self.workflowName = workflowName
        self.workflowConclusion = workflowConclusion
        self.workflowJobID = workflowJobID
        self.workflowJobName = workflowJobName
        self.workflowJobConclusion = workflowJobConclusion
    }
}
