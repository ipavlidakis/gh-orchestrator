import GitHubCoreModels

struct BackendXPCViewerCheckPage: Codable, Equatable, Sendable {
    let headRefOid: String?
    let checks: PRConnection<PRCheck>
    let rollupState: String?
    let actionsReference: BackendXPCReference?

    init(headRefOid: String?, checks: PRConnection<PRCheck>, actionsReference: BackendXPCReference?, rollupState: String? = nil) {
        self.headRefOid = headRefOid
        self.checks = checks
        self.actionsReference = actionsReference
        self.rollupState = rollupState
    }
}
