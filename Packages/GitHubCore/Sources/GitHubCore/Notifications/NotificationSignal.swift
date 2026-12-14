/// Independently readable data used to monitor a repository for new activity.
public enum NotificationSignal: Hashable, Sendable {
    case pullRequests
    case reviews
    case unresolvedComments
    case workflowRuns
    case workflowJobs
}
