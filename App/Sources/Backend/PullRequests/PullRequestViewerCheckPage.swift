import GitHubCoreModels

struct PullRequestViewerCheckPage: Sendable {
    let headRefOid: String?
    let checks: PRConnection<PRCheck>
    let actionsRevision: PullRequestActionsRevision?
}
