import GitHubCoreModels

struct BackendXPCViewerCheckPage: Codable, Equatable, Sendable {
    let headRefOid: String?
    let checks: PRConnection<PRCheck>
    let actionsReference: BackendXPCReference?
}
