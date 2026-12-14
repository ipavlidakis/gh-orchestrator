import GitHubCore

struct PullRequestViewerCheckPage: Sendable {
    let headRefOid: String?
    let checks: PRConnection<PRCheck>
    let actionsRevision: PullRequestActionsRevision?
}
