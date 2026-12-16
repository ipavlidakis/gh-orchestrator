import GitHubCoreModels

protocol ActionsCheckProviding<Revision>: Sendable {
    associatedtype Revision: Sendable
    func loadActionsCheckDetails(for revision: Revision, target: ActionsCheckTarget) async throws -> ActionsCheckDetails
    func loadActionsJobLog(for details: ActionsCheckDetails) async throws -> ActionsJobLog
    func rerunFailedActionsJobs(for details: ActionsCheckDetails) async throws
}
